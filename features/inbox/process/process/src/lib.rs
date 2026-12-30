//! Processing a capture.
//!
//! Every surface that processes (the inbox deck, process-now from a capture
//! surface, the CLI, an assistant over MCP) carries out the same few
//! [`Outcome`]s, and each is **one action over a capture** that [`plan`]s the
//! writes to the stores, as data. This crate is that rule, once, so no
//! surface can disagree with another about what snooze or done leaves
//! behind.
//!
//! What every outcome holds to:
//!
//! - **The words are kept.** No outcome touches the capture's words
//!   (`process.capture.verbatim`); a processed capture names what it became,
//!   and what was written beyond its first line goes along as the notes of
//!   the to-do or event it became.
//! - **One capture becomes one thing.** What it becomes is named after it
//!   ([`todo_id`], [`event_id`], [`project_id`]), so two devices that make
//!   the same capture a to-do while apart meet in one to-do. A plan first
//!   asks whether the capture still waits, so one already decided is refused
//!   before anything is written, however old the card it is decided from.
//! - **The capture's own change is the last write.** The to-do (or event, or
//!   project) is written first, so a failed write leaves the capture in the
//!   inbox, open ([`carry_out`] stops at the first failure,
//!   `process.outcome.order`). Deciding it again finishes the job: what the
//!   first try made is already there, and is not made twice.
//! - **Undo is data, and honest.** Only an outcome that made nothing
//!   elsewhere has an [`Plan::undo`] (Later, Done, Delete); undoing writes
//!   the capture back exactly. A to-do or project is work in another place:
//!   undoing it would mean deleting that.
//!
//! An unstored capture (process now: the card opens on words not yet
//! written) is written once, by its first decision, or filed open when the
//! card is closed undecided ([`close_undecided`]). Deleting one writes
//! nothing. Undo files it, open: the person wants the words back, and the
//! card they were on is gone.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec, vec::Vec};

use capture::{Became, Capture, CaptureAction, CaptureError, CaptureId, CaptureList, Response};
use event::{Event, EventAction, EventError, EventId};
use people::Person;
use project::{App, ProjectAction, ProjectError, ProjectId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Instant};
use timer::{EntryId, For, TimerAction, TimerError};
use todo::{Status as TodoStatus, Todo, TodoAction, TodoError, TodoId, Waiting};

/// What a person decided a capture is.
///
/// The to-do, event or project handed in may have any id: what is written has
/// the one named after the capture ([`todo_id`], [`event_id`],
/// [`project_id`]), and [`Plan::made`] says which that is.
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

impl Card {
    /// This card on the capture as the inbox has it `now` (`None`: it isn't
    /// there). A card can be hours old, and another device may have snoozed
    /// or reworded its capture since: plan on this, and Undo puts back what
    /// was there just before the decision, not what the card was opened on.
    ///
    /// # Errors
    ///
    /// [`CaptureError::NoSuchCapture`] when it was in the inbox and is gone.
    pub fn as_of_now(&self, now: Option<Capture>) -> Result<Card, ProcessError> {
        match now {
            Some(capture) => Ok(Card { capture, stored: true }),
            None if self.stored => Err(ProcessError::Capture(CaptureError::NoSuchCapture {
                id: self.capture.id.clone(),
            })),
            None => Ok(self.clone()),
        }
    }
}

/// What to do about a to-do that is being done now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "follow", rename_all = "snake_case")]
pub enum Follow {
    /// Stop the clock, if it is this to-do's; the to-do stays open (and, with
    /// no running entry on it, is no longer in progress).
    Pause { todo: TodoId, at: Instant },
    /// Complete the to-do, and stop the clock if it runs on it: another
    /// to-do's clock runs on, and with none running it is still completed.
    Done { todo: TodoId, at: Instant, on: Date },
}

/// One write to one store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "store", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant, reason = "short-lived values, built and written in one decision")]
pub enum Write {
    Capture { action: CaptureAction },
    Todo { action: TodoAction },
    Event { action: EventAction },
    Project { by: App, action: ProjectAction },
    Timer { action: TimerAction },
}

/// What an outcome does, as data: the writes in order (the capture's last),
/// the writes that take it back, if it can be taken back, and what the
/// capture became.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub writes: Vec<Write>,
    pub undo: Option<Vec<Write>>,
    /// The to-do, event or project the capture became, by the id it has.
    #[serde(default)]
    pub made: Option<Became>,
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
    /// The capture can't take this decision (it was already processed, or it
    /// is gone).
    #[error("{0}")]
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
#[error("{}{why}", where_that_leaves_it(.why))]
pub struct Failed {
    /// Which write (0 is the first).
    pub at: usize,
    pub why: WriteError,
}

/// What a person needs to know along with the reason: the capture still
/// waits, unless the reason is that it doesn't.
fn where_that_leaves_it(why: &WriteError) -> &'static str {
    match why {
        WriteError::Capture(CaptureError::NotWaiting { .. } | CaptureError::NoSuchCapture { .. }) => "",
        _ => "the capture stays in the inbox: ",
    }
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
/// A store that refuses because the thing is already so (the to-do is there
/// from a first try that stopped half way, the clock was already stopped, the
/// to-do already finished) is not a failure: the rest is written.
///
/// # Errors
///
/// [`Failed`], naming the write.
pub fn carry_out(writes: &[Write], sink: &mut impl Sink) -> Result<(), Failed> {
    for (at, write) in writes.iter().enumerate() {
        if let Err(why) = sink.write(write)
            && !is_already_so(&why)
        {
            return Err(Failed { at, why });
        }
    }
    Ok(())
}

/// Whether a store refused only because what was asked is already the case.
/// (What a capture becomes is named after it, so one that "already exists"
/// is this capture's own.)
fn is_already_so(why: &WriteError) -> bool {
    matches!(
        why,
        WriteError::Capture(CaptureError::Exists { .. })
            | WriteError::Todo(TodoError::Exists { .. } | TodoError::AlreadyFinished { .. })
            | WriteError::Event(EventError::Exists { .. })
            | WriteError::Project(ProjectError::Exists { .. })
            | WriteError::Timer(TimerError::Exists { .. } | TimerError::NotRunning | TimerError::OtherRunning { .. })
    )
}

/// The id of the to-do a capture becomes: always the same one, on every
/// device and at every try.
pub fn todo_id(capture: &CaptureId) -> TodoId {
    TodoId(format!("{capture}-todo"))
}

/// The id of the event a capture becomes, always the same one.
pub fn event_id(capture: &CaptureId) -> EventId {
    EventId(format!("{capture}-event"))
}

/// The id of the project a capture becomes, always the same one.
pub fn project_id(capture: &CaptureId) -> ProjectId {
    ProjectId(format!("{capture}-project"))
}

/// What `outcome` does to `card` on `today`.
///
/// # Errors
///
/// [`ProcessError`] when the capture can't take the decision.
pub fn plan(card: &Card, outcome: &Outcome, today: Date) -> Result<Plan, ProcessError> {
    let capture = &card.capture;
    if !card.stored && matches!(outcome, Outcome::Delete) {
        // Deleting words that were never written writes nothing.
        return Ok(Plan {
            undo: Some(put_back(capture)),
            ..Plan::default()
        });
    }
    let made = made_from(capture, outcome)?;
    let into = made.as_ref().map(|made| made.into.clone());
    let own = own_action(&capture.id, outcome, into.clone(), today);
    check_it_can_be_decided(card, &own).map_err(ProcessError::Capture)?;

    let mut writes = Vec::new();
    if card.stored {
        writes.push(on_capture(CaptureAction::StillWaiting { id: capture.id.clone() }));
    }
    writes.extend(made.into_iter().flat_map(|made| made.writes));
    if !card.stored {
        writes.push(on_capture(CaptureAction::Add { capture: capture.clone() }));
    }
    writes.push(on_capture(own));
    let undoable = matches!(outcome, Outcome::Later { .. } | Outcome::Done | Outcome::Delete);
    Ok(Plan {
        writes,
        undo: undoable.then(|| put_back(capture)),
        made: into,
    })
}

/// What a capture became in another store, and the writes that make it.
struct Made {
    into: Became,
    writes: Vec<Write>,
}

/// What `outcome` makes of `capture` elsewhere. `None` for a decision that
/// only the capture itself keeps.
fn made_from(capture: &Capture, outcome: &Outcome) -> Result<Option<Made>, ProcessError> {
    Ok(match outcome {
        Outcome::Task { todo } => Some(made_todo(todo_for(capture, todo)?)),
        Outcome::Waiting { todo, person, asked_on } => Some(made_todo(Todo {
            status: TodoStatus::Waiting,
            waiting: Some(Waiting {
                person: person.clone(),
                asked_on: *asked_on,
            }),
            ..todo_for(capture, todo)?
        })),
        Outcome::DoNow { todo, entry, at } => {
            let todo = todo_for(capture, todo)?;
            let start = TimerAction::Switch {
                id: entry.clone(),
                at: *at,
                description: todo.title.clone(),
                on: For::Todo(todo.id.0.clone()),
            };
            let mut made = made_todo(todo);
            made.writes.push(Write::Timer { action: start });
            Some(made)
        }
        Outcome::Project { id: _, name, created } => Some(made_project(capture, name, *created)),
        Outcome::Event { event } => Some(made_event(capture, event)),
        Outcome::Later { .. } | Outcome::Done | Outcome::Keep | Outcome::Delete => None,
    })
}

fn made_todo(todo: Todo) -> Made {
    Made {
        into: Became::Todo(todo.id.0.clone()),
        writes: vec![Write::Todo {
            // Add it, or, where an earlier try already made it, what is said
            // now: the capture still waits, so nothing else was made of it.
            action: TodoAction::Replace { todo },
        }],
    }
}

fn made_project(capture: &Capture, name: &str, created: i64) -> Made {
    let id = project_id(&capture.id);
    Made {
        into: Became::Project(id.0.clone()),
        writes: vec![Write::Project {
            by: App::Task,
            action: ProjectAction::Create {
                id,
                name: name.into(),
                kind: String::new(),
                created,
            },
        }],
    }
}

fn made_event(capture: &Capture, event: &Event) -> Made {
    let event = Event {
        id: event_id(&capture.id),
        notes: notes_for(capture, &event.notes),
        ..event.clone()
    };
    Made {
        into: Became::Event(event.id.0.clone()),
        writes: vec![Write::Event {
            action: EventAction::Add { event },
        }],
    }
}

/// The change `outcome` makes to the capture itself, which became `into`.
fn own_action(id: &CaptureId, outcome: &Outcome, into: Option<Became>, today: Date) -> CaptureAction {
    let id = id.clone();
    match outcome {
        Outcome::Later { response } => CaptureAction::Later {
            id,
            response: *response,
            today,
        },
        Outcome::Keep => CaptureAction::Keep { id },
        Outcome::Delete => CaptureAction::Delete { id },
        Outcome::Task { .. }
        | Outcome::Waiting { .. }
        | Outcome::DoNow { .. }
        | Outcome::Project { .. }
        | Outcome::Event { .. }
        | Outcome::Done => CaptureAction::Process { id, into },
    }
}

/// Whether the card's capture still waits and takes `own`, by the captures'
/// own rule.
fn check_it_can_be_decided(card: &Card, own: &CaptureAction) -> Result<(), CaptureError> {
    let capture = card.capture.clone();
    let id = capture.id.clone();
    let known = if card.stored {
        CaptureList::from_captures([capture])
    } else {
        CaptureList::new().apply(&CaptureAction::Add { capture })?
    };
    known.apply(&CaptureAction::StillWaiting { id })?.apply(own)?;
    Ok(())
}

fn on_capture(action: CaptureAction) -> Write {
    Write::Capture { action }
}

/// The writes that leave `capture` as it is here, whatever was decided since.
fn put_back(capture: &Capture) -> Vec<Write> {
    vec![on_capture(CaptureAction::Put { capture: capture.clone() })]
}

/// Closing the card without deciding: an unstored capture is filed open
/// (the "In your inbox" toast); a stored one is left alone.
pub fn close_undecided(card: &Card) -> Plan {
    if card.stored {
        return Plan::default();
    }
    Plan {
        writes: vec![on_capture(CaptureAction::Add {
            capture: card.capture.clone(),
        })],
        ..Plan::default()
    }
}

/// What to do about a to-do that is being done now. Only its own clock is
/// stopped: another one that runs by now is left running, and one that was
/// already stopped (here or on another device) is no reason not to finish the
/// to-do ([`carry_out`] goes on past both).
pub fn follow(follow: &Follow) -> Plan {
    let writes = match follow {
        Follow::Pause { todo, at } => vec![Write::Timer {
            action: TimerAction::Stop {
                at: *at,
                id: None,
                on: Some(For::Todo(todo.0.clone())),
            },
        }],
        Follow::Done { todo, at, on } => vec![
            Write::Timer {
                action: TimerAction::Finish {
                    on: For::Todo(todo.0.clone()),
                    at: *at,
                },
            },
            Write::Todo {
                action: TodoAction::Complete { id: todo.clone(), on: *on },
            },
        ],
    };
    Plan { writes, ..Plan::default() }
}

/// The to-do `capture` becomes, from the one the person filled in: titled and
/// open, with the capture's id for it. Its form shows the rest of the words as
/// notes, so none there is what the person wants.
fn todo_for(capture: &Capture, filled_in: &Todo) -> Result<Todo, ProcessError> {
    if filled_in.title.trim().is_empty() {
        return Err(ProcessError::NoTitle);
    }
    if filled_in.status != TodoStatus::Open {
        return Err(ProcessError::NotOpen { status: filled_in.status });
    }
    Ok(Todo {
        id: todo_id(&capture.id),
        ..filled_in.clone()
    })
}

/// The notes of the event `capture` becomes, whose form has no field for them:
/// the ones filled in, or, when nothing was, what the person wrote beyond the first line. It is not read for an
/// address or a date: it is theirs, as they wrote it.
fn notes_for(capture: &Capture, filled_in: &str) -> String {
    if filled_in.trim().is_empty() {
        capture.beyond_first_line().into()
    } else {
        filled_in.into()
    }
}

/// The capture that became `todo`, for the walk back from a to-do to its
/// words.
pub fn origin_of<'a>(captures: &'a CaptureList, todo: &TodoId) -> Option<&'a Capture> {
    captures.origin_of(&Became::Todo(todo.0.clone()))
}

#[cfg(test)]
mod tests;
