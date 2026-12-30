//! Processing a capture.
//!
//! Every surface that processes (the inbox deck, process-now from a capture
//! surface, the CLI, an assistant over MCP) carries out the same few
//! [`Outcome`]s, and each is **one action over a capture** that [`plan`]s the
//! writes to the stores, as data. This crate is that rule, once, so no
//! surface can disagree with another about what snooze or done leaves
//! behind.
//!
//! Three things every outcome holds to:
//!
//! - **The words are kept.** No outcome touches the capture's words
//!   (`process.capture.verbatim`); a processed capture names what it became.
//! - **The capture's own change is the last write.** The to-do (or event, or
//!   project) is written first, so a failed write leaves the capture in the
//!   inbox, open ([`carry_out`] stops at the first failure,
//!   `process.outcome.order`).
//! - **Undo is data, and honest.** Only an outcome that made nothing
//!   elsewhere has an [`Plan::undo`] (Later, Done, Delete); undoing writes
//!   the capture back exactly. A to-do or project is work in another place:
//!   undoing it would mean deleting that.
//!
//! An unstored capture (process now: the card opens on words not yet
//! written) is written once, by its first decision, or filed open when the
//! card is closed undecided ([`close_undecided`]). Deleting one writes
//! nothing.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec, vec::Vec};

use capture::{Became, Capture, CaptureAction, CaptureError, CaptureList, Response};
use event::{Event, EventAction, EventError};
use people::Person;
use project::{App, ProjectAction, ProjectError, ProjectId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Instant};
use timer::{EntryId, For, TimerAction, TimerError};
use todo::{Status as TodoStatus, Todo, TodoAction, TodoError, TodoId, Waiting};

/// What a person decided a capture is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Make a to-do (drafted by `capture-parser`, edited by the person).
    Task { todo: Todo },
    /// Waiting on someone: the same shape, status waiting, with who and when
    /// I asked.
    Waiting { todo: Todo, person: Person, asked_on: Date },
    /// Do it now: the to-do, and a running time entry on it (switching from
    /// what ran before).
    DoNow { todo: Todo, entry: EntryId, at: Instant },
    /// It's a project.
    Project { id: ProjectId, name: String, created: i64 },
    /// It's an event.
    Event { event: Event },
    /// Soon, Maybe, Someday: still open, snoozed by SM-2.
    Later { response: Response },
    /// Already handled: recorded, not deleted.
    Done,
    /// A suggestion kept: open, in the trusted queue.
    Keep,
    /// Removed (a suggestion dismissed, too).
    Delete,
}

/// The capture on the card, and whether it is written yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Card {
    pub capture: Capture,
    /// False for process now: the words aren't in the inbox until a decision
    /// (or closing) writes them.
    pub stored: bool,
}

/// What to do about a to-do that is being done now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "follow", rename_all = "snake_case")]
pub enum Follow {
    /// Stop the clock; the to-do stays open (and, with no running entry on
    /// it, is no longer in progress).
    Pause { todo: TodoId, at: Instant },
    /// Stop the clock and complete the to-do.
    Done { todo: TodoId, at: Instant, on: Date },
}

/// One write to one store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "store", rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "short-lived values, built and written in one decision")]
pub enum Write {
    Capture { action: CaptureAction },
    Todo { action: TodoAction },
    Event { action: EventAction },
    Project { by: App, action: ProjectAction },
    Timer { action: TimerAction },
}

/// What an outcome does, as data: the writes in order (the capture's last),
/// and the writes that take it back, if it can be taken back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub writes: Vec<Write>,
    pub undo: Option<Vec<Write>>,
}

impl Plan {
    /// Whether the card offers Undo (`process.undo`).
    pub fn undoable(&self) -> bool {
        self.undo.is_some()
    }
}

/// Why an outcome can't be planned.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum ProcessError {
    /// The capture can't take this decision (already processed, or not a
    /// suggestion to keep).
    #[error("the capture can't be decided that way: {0}")]
    Capture(CaptureError),
    #[error("a to-do made from a capture needs a title")]
    NoTitle,
    #[error("a to-do made from a capture starts open, not {status:?}")]
    NotOpen { status: TodoStatus },
}

/// A write that a store refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum WriteError {
    #[error(transparent)]
    Capture(#[from] CaptureError),
    #[error(transparent)]
    Todo(#[from] TodoError),
    #[error(transparent)]
    Event(#[from] EventError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Timer(#[from] TimerError),
    /// The store couldn't be reached.
    #[error("couldn't write: {0}")]
    Unavailable(String),
}

/// A write stopped the plan.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[error("write {at} was refused, so the capture stays in the inbox: {why}")]
pub struct Failed {
    /// Which write (0 is the first).
    pub at: usize,
    pub why: WriteError,
}

/// Where writes go: the five stores. An assembly implements it over the
/// services; a test over plain values.
// conformance:none. Sink is a funnel with no rule of its own: each write is
// the five contracts' own `execute`, which their conformance suites cover;
// `process-sink` is tested against their fakes.
pub trait Sink {
    fn write(&mut self, write: &Write) -> Result<(), WriteError>;
}

/// Send a plan's writes in order, stopping at the first one a store
/// refuses. Because the capture's own write is last, a failure leaves it as
/// it was.
///
/// # Errors
///
/// [`Failed`], naming the write.
pub fn carry_out(writes: &[Write], sink: &mut impl Sink) -> Result<(), Failed> {
    for (at, write) in writes.iter().enumerate() {
        sink.write(write).map_err(|why| Failed { at, why })?;
    }
    Ok(())
}

/// What `outcome` does to `card` on `today`.
///
/// # Errors
///
/// [`ProcessError`] when the capture can't take the decision.
pub fn plan(card: &Card, outcome: &Outcome, today: Date) -> Result<Plan, ProcessError> {
    let capture = &card.capture;
    let id = &capture.id;
    if !card.stored && matches!(outcome, Outcome::Delete) {
        // Deleting words that were never written writes nothing.
        return Ok(Plan::default());
    }
    // The capture's own write, and what it became.
    let (own, made): (CaptureAction, Vec<Write>) = match outcome {
        Outcome::Task { todo } => {
            let todo = checked(todo)?;
            let into = Became::Todo(todo.id.0.clone());
            (
                CaptureAction::Process {
                    id: id.clone(),
                    into: Some(into.clone()),
                },
                vec![Write::Todo {
                    action: TodoAction::Add { todo },
                }],
            )
        }
        Outcome::Waiting { todo, person, asked_on } => {
            let todo = Todo {
                status: TodoStatus::Waiting,
                waiting: Some(Waiting {
                    person: person.clone(),
                    asked_on: *asked_on,
                }),
                ..checked(todo)?
            };
            let into = Became::Todo(todo.id.0.clone());
            (
                CaptureAction::Process {
                    id: id.clone(),
                    into: Some(into.clone()),
                },
                vec![Write::Todo {
                    action: TodoAction::Add { todo },
                }],
            )
        }
        Outcome::DoNow { todo, entry, at } => {
            let todo = checked(todo)?;
            let into = Became::Todo(todo.id.0.clone());
            let on = For::Todo(todo.id.0.clone());
            let start = TimerAction::Switch {
                id: entry.clone(),
                at: *at,
                description: todo.title.clone(),
                on,
            };
            (
                CaptureAction::Process {
                    id: id.clone(),
                    into: Some(into.clone()),
                },
                vec![
                    Write::Todo {
                        action: TodoAction::Add { todo },
                    },
                    Write::Timer { action: start },
                ],
            )
        }
        Outcome::Project {
            id: project,
            name,
            created,
        } => {
            let into = Became::Project(project.0.clone());
            let create = ProjectAction::Create {
                id: project.clone(),
                name: name.clone(),
                kind: String::new(),
                created: *created,
            };
            (
                CaptureAction::Process {
                    id: id.clone(),
                    into: Some(into.clone()),
                },
                vec![Write::Project {
                    by: App::Task,
                    action: create,
                }],
            )
        }
        Outcome::Event { event } => {
            let into = Became::Event(event.id.0.clone());
            (
                CaptureAction::Process {
                    id: id.clone(),
                    into: Some(into.clone()),
                },
                vec![Write::Event {
                    action: EventAction::Add { event: event.clone() },
                }],
            )
        }
        Outcome::Later { response } => (
            CaptureAction::Later {
                id: id.clone(),
                response: *response,
                today,
            },
            Vec::new(),
        ),
        Outcome::Done => (
            CaptureAction::Process {
                id: id.clone(),
                into: None,
            },
            Vec::new(),
        ),
        Outcome::Keep => (CaptureAction::Keep { id: id.clone() }, Vec::new()),
        Outcome::Delete => (CaptureAction::Delete { id: id.clone() }, Vec::new()),
    };
    // Is the decision one the capture can take? Ask the capture's own rule.
    let mut known = CaptureList::from_captures([capture.clone()]);
    if !card.stored {
        known = CaptureList::new()
            .apply(&CaptureAction::Add { capture: capture.clone() })
            .map_err(ProcessError::Capture)?;
    }
    known.apply(&own).map_err(ProcessError::Capture)?;

    let mut writes = made;
    if !card.stored {
        writes.push(Write::Capture {
            action: CaptureAction::Add { capture: capture.clone() },
        });
    }
    writes.push(Write::Capture { action: own });
    let undo = match outcome {
        Outcome::Later { .. } | Outcome::Done | Outcome::Delete => Some(vec![Write::Capture {
            action: if card.stored {
                CaptureAction::Put { capture: capture.clone() }
            } else {
                CaptureAction::Delete { id: id.clone() }
            },
        }]),
        _ => None,
    };
    Ok(Plan { writes, undo })
}

/// Closing the card without deciding: an unstored capture is filed open
/// (the "In your inbox" toast); a stored one is left alone.
pub fn close_undecided(card: &Card) -> Plan {
    if card.stored {
        return Plan::default();
    }
    Plan {
        writes: vec![Write::Capture {
            action: CaptureAction::Add {
                capture: card.capture.clone(),
            },
        }],
        undo: None,
    }
}

/// What to do about a to-do that is being done now.
pub fn follow(follow: &Follow) -> Plan {
    let writes = match follow {
        Follow::Pause { at, .. } => vec![Write::Timer {
            action: TimerAction::Stop { at: *at },
        }],
        Follow::Done { todo, at, on } => vec![
            Write::Timer {
                action: TimerAction::Stop { at: *at },
            },
            Write::Todo {
                action: TodoAction::Complete { id: todo.clone(), on: *on },
            },
        ],
    };
    Plan { writes, undo: None }
}

/// A to-do that processing may make: titled, and open.
fn checked(todo: &Todo) -> Result<Todo, ProcessError> {
    if todo.title.trim().is_empty() {
        return Err(ProcessError::NoTitle);
    }
    if todo.status != TodoStatus::Open {
        return Err(ProcessError::NotOpen { status: todo.status });
    }
    Ok(todo.clone())
}

/// The capture that became `todo`, for the walk back from a to-do to its
/// words.
pub fn origin_of<'a>(captures: &'a CaptureList, todo: &TodoId) -> Option<&'a Capture> {
    captures.origin_of(&Became::Todo(todo.0.clone()))
}

#[cfg(test)]
mod tests;
