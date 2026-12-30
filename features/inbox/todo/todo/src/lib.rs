//! To-dos: what I need to do, and what I'm waiting on other people for.
//!
//! - [`Todo`]: the fields of PARITY 4.2 that are kept (title, notes, status,
//!   due, scheduled, priority, tags, contexts, project, parent, estimate,
//!   repeat and the dates it was completed for), and what is new: who it is
//!   [`Waiting`] on and when I asked, a time slot it is [`Placed`] in, and
//!   [`Link`]s to the things it is about. It **links instead of holding**.
//! - **In progress is not stored.** A to-do is in progress while a timer is
//!   running on it; `timer::in_progress` derives that (PARITY risk 1). The
//!   [`Status`] here is only what a person decides: open, waiting, done,
//!   cancelled.
//! - [`TodoList`] and [`TodoAction`]: everything a person does, and
//!   [`TodoList::apply`], the one rule for each. Two rules are the heart:
//!   completing a subtask completes its parent when it was the last, and
//!   completing a parent completes its open subtasks (and reopening a
//!   subtask reopens a done parent, never the other way round); and
//!   **completing a recurring to-do rolls it forward** to its next date
//!   instead of finishing it (see [`Anchor`]).
//! - [`TodoList::settled`]: those rules kept over what two devices did while
//!   they were apart, whose fields merge one by one. Every read of a store
//!   goes through it.
//! - [`Todos`]: the service over a store of them (a Loro document carried
//!   by Drive, or a fake), with a feed of changes.
//!
//! Old Task: `features/task/task-proto` (`model.rs`, `relations.rs`,
//! `due.rs`). Its recurring to-dos were stored (`recurrence`,
//! `recurrence_anchor`, `complete_instances`) but nothing ever advanced one;
//! the roll-forward here is new, and decided in [`Anchor`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};

pub use link::Link;
use people::{Creator, Person};
use project::ProjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Instant, Rule, Zoned};

mod list;
mod repeating;
mod settle;
pub use list::{Filter, TodoAction, TodoError, TodoList, arrange_families, click};

/// A to-do's id, unique across peers, kept for good.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TodoId(pub String);

impl core::fmt::Display for TodoId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// What a person decided about a to-do. (Being worked on *now* is not here:
/// it is a running timer.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Open,
    /// Waiting on someone ([`Todo::waiting`] says who).
    Waiting,
    Done,
    Cancelled,
}

impl Status {
    /// Finished one way or the other: the one answer every surface uses
    /// (`todo.status.terminal`).
    pub fn is_terminal(self) -> bool {
        matches!(self, Status::Done | Status::Cancelled)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Waiting => "waiting",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
        }
    }

    /// The status a word names, as a hand-edited vault wrote it (old Task's
    /// synonyms): the importer reads `doing` and `in-progress` as open,
    /// because working on it is a timer now, not a status.
    pub fn parse(word: &str) -> Option<Status> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "" | "open" | "todo" | "none" | "in-progress" | "in_progress" | "doing" => Status::Open,
            "waiting" | "blocked" => Status::Waiting,
            "done" | "complete" | "completed" | "shipped" => Status::Done,
            "cancelled" | "canceled" | "abandoned" | "archived" => Status::Cancelled,
            _ => return None,
        })
    }
}

/// How much it matters; the order is [`Priority::rank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    None,
    Low,
    #[default]
    Normal,
    High,
    Critical,
}

impl Priority {
    /// Lower sorts first: critical, high, normal, low, none.
    pub fn rank(self) -> u8 {
        match self {
            Priority::Critical => 0,
            Priority::High => 1,
            Priority::Normal => 2,
            Priority::Low => 3,
            Priority::None => 4,
        }
    }

    /// The priority a word names (`!high`, `urgent`, `p1`).
    pub fn parse(word: &str) -> Option<Priority> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "none" => Priority::None,
            "low" | "p3" => Priority::Low,
            "normal" | "medium" | "med" | "p2" => Priority::Normal,
            "high" | "p1" => Priority::High,
            "critical" | "urgent" | "p0" => Priority::Critical,
            _ => return None,
        })
    }
}

/// Who a to-do waits on, and when I asked. Chasing them happens outside Task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Waiting {
    pub person: Person,
    pub asked_on: Date,
}

impl Waiting {
    /// How many days I have waited as of `today` (never negative).
    pub fn days(&self, today: Date) -> i64 {
        today.days_after(self.asked_on).max(0)
    }
}

/// A slot in the calendar: when it starts and how long it lasts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub start: Zoned,
    pub length: Duration,
}

impl Placed {
    /// The stretch of time it takes.
    pub fn interval(&self) -> time::Interval {
        time::Interval {
            start: self.start.instant,
            end: self.start.instant.plus(self.length.clamped()),
        }
    }
}

/// What "next" means for a recurring to-do after one is finished. Which one
/// decides whether a habit works or gets ignored:
///
/// - [`Anchor::Scheduled`]: *the calendar decides.* "Every Monday" is Monday
///   whether or not last Monday's was done. Finishing late does not make
///   the next one due sooner or pile up copies: the next is the first date
///   the rule gives **after today** (or after the one just finished, if that
///   was ahead of today).
/// - [`Anchor::Completion`]: *the interval counts from when I did it.*
///   "Every 2 weeks" is two weeks after I actually finished it, so a missed
///   week never leaves a heap of overdue copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    Scheduled,
    Completion,
}

/// How a to-do repeats: an `RRULE` (no `RRULE:` prefix) and its anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Repeat {
    rule: String,
    pub anchor: Anchor,
}

impl Repeat {
    /// A repeat, if the rule is one this contract can expand.
    pub fn new(rule: &str, anchor: Anchor) -> Result<Repeat, TodoError> {
        let text = rule.trim().strip_prefix("RRULE:").unwrap_or(rule.trim());
        Rule::parse(text).map_err(|why| TodoError::BadRepeat { why: why.to_string() })?;
        Ok(Repeat {
            rule: text.to_string(),
            anchor,
        })
    }

    /// The rule as written.
    pub fn rule_text(&self) -> &str {
        &self.rule
    }

    /// The rule, parsed. (It parsed when this was made, so this is `Some`
    /// unless a hand-edited document says otherwise.)
    pub fn rule(&self) -> Option<Rule> {
        Rule::parse(&self.rule).ok()
    }
}

/// A to-do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Todo {
    pub id: TodoId,
    pub title: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub priority: Priority,
    /// The day it is due: a deadline.
    #[serde(default)]
    pub due: Option<Date>,
    /// The day I plan to do it: soft, never makes it overdue.
    #[serde(default)]
    pub scheduled: Option<Date>,
    /// A time slot in the calendar.
    #[serde(default)]
    pub placed: Option<Placed>,
    /// How long it should take.
    #[serde(default)]
    pub estimate: Option<Duration>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    /// `studio`, `phone`: the bare word. The `@` is how it is typed and shown;
    /// a store that still holds `@studio` reads as `studio`.
    #[serde(default)]
    pub contexts: BTreeSet<String>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The to-do this is a subtask of.
    #[serde(default)]
    pub parent: Option<TodoId>,
    /// Who it waits on; set exactly when the status is [`Status::Waiting`].
    #[serde(default)]
    pub waiting: Option<Waiting>,
    #[serde(default)]
    pub repeat: Option<Repeat>,
    /// The dates of the occurrences completed (a repeating to-do's history).
    #[serde(default)]
    pub completed: BTreeSet<Date>,
    /// The day it was last completed.
    #[serde(default)]
    pub completed_on: Option<Date>,
    /// Every link, in order.
    #[serde(default)]
    pub links: Vec<Link>,
    /// The links added one at a time. `links` is one value, so of two devices
    /// that each add one only the last writer's list is left; this and
    /// [`Todo::links_removed`] merge link by link, and [`TodoList::settled`]
    /// puts `links` right from them.
    #[serde(default)]
    pub links_added: BTreeSet<Link>,
    /// The links taken off ([`Todo::links_added`]).
    #[serde(default)]
    pub links_removed: BTreeSet<Link>,
    /// Which change of status finished it, counted up over the whole list,
    /// so that the later of two changes is known without a clock. 0: before
    /// anyone counted, or it was finished under another parent.
    #[serde(default)]
    pub finished_turn: u64,
    /// Which change of status last opened it again by hand, in the same
    /// count: a parent stays open over the subtasks finished before that.
    #[serde(default)]
    pub reopened_turn: u64,
    /// Written once, when it was made.
    #[serde(default)]
    pub creator: Creator,
    pub created: Instant,
}

impl Todo {
    /// An open to-do with only what every one has.
    pub fn new(id: &str, title: &str, created: Instant) -> Todo {
        Todo {
            id: TodoId(id.to_string()),
            title: title.to_string(),
            notes: String::new(),
            status: Status::Open,
            priority: Priority::Normal,
            due: None,
            scheduled: None,
            placed: None,
            estimate: None,
            tags: BTreeSet::new(),
            contexts: BTreeSet::new(),
            project: None,
            parent: None,
            waiting: None,
            repeat: None,
            completed: BTreeSet::new(),
            completed_on: None,
            links: Vec::new(),
            links_added: BTreeSet::new(),
            links_removed: BTreeSet::new(),
            finished_turn: 0,
            reopened_turn: 0,
            creator: Creator::nobody(),
            created,
        }
    }

    pub fn is_open(&self) -> bool {
        !self.status.is_terminal()
    }

    /// This one, as far along as it was `before`: open or not, with its days
    /// and its place in the list. The words are its own.
    fn as_far_as(&self, before: &Todo) -> Todo {
        Todo {
            status: before.status,
            waiting: before.waiting.clone(),
            due: before.due,
            scheduled: before.scheduled,
            placed: before.placed.clone(),
            parent: before.parent.clone(),
            repeat: before.repeat.clone(),
            completed: before.completed.clone(),
            completed_on: before.completed_on,
            finished_turn: before.finished_turn,
            reopened_turn: before.reopened_turn,
            ..self.clone()
        }
    }

    /// Due on `day` or before (`todo.due.rule`): the deadline, not the plan.
    pub fn is_due_by(&self, day: Date) -> bool {
        self.due.is_some_and(|due| due <= day)
    }

    /// Due or scheduled on `day` or before, for a query that asks for both.
    pub fn is_due_or_scheduled_by(&self, day: Date) -> bool {
        self.is_due_by(day) || self.scheduled.is_some_and(|scheduled| scheduled <= day)
    }

    /// Whether it says where or when it happens, or is already moving
    /// (`moving`: a timer runs on it): what makes it a next action, not a
    /// vague someday.
    pub fn is_next_action(&self, moving: bool) -> bool {
        moving || !self.contexts.is_empty() || self.due.is_some() || self.scheduled.is_some() || self.placed.is_some()
    }

    /// The date its current occurrence is for: due, else scheduled.
    pub fn occurrence_date(&self) -> Option<Date> {
        self.due.or(self.scheduled)
    }

    /// The slot it gets when it is put in the calendar at `start`: as long as
    /// it should take, or half an hour when nobody said.
    pub fn slot_at(&self, start: Zoned) -> Placed {
        let length = self.estimate.filter(|estimate| *estimate > Duration::ZERO);
        Placed {
            start,
            length: length.unwrap_or_else(|| Duration::minutes(30)),
        }
    }

    /// Finished as of `turn`, so nobody is waited on any more.
    pub(crate) fn finish(&mut self, status: Status, on: Option<Date>, turn: u64) {
        self.status = status;
        self.waiting = None;
        self.completed_on = on;
        self.finished_turn = turn;
    }

    /// Opened again by a person as of `turn`.
    pub(crate) fn reopen(&mut self, turn: u64) {
        self.status = Status::Open;
        self.waiting = None;
        self.completed_on = None;
        self.reopened_turn = turn;
    }

    /// A repeating to-do that a person puts on a date is to be done on that
    /// date, though it was done for it before.
    pub(crate) fn ask_again(&mut self) {
        if let Some(date) = self.occurrence_date().filter(|_| self.repeat.is_some()) {
            self.completed.remove(&date);
        }
    }
}

/// `@Studio ` as `Studio`: the word of a context, however it was typed.
pub fn context_word(raw: &str) -> &str {
    raw.trim_end()
        .trim_start_matches(|letter: char| letter == '@' || letter.is_whitespace())
}

/// The to-dos, kept somewhere (a Loro document carried by Drive; or a fake).
/// Every answer is as of now.
#[architect::service(fake)]
pub trait Todos {
    /// Do an action, by [`TodoList::apply`]'s rule. **Every** front end
    /// comes through here.
    #[traced(name = "todo action", record(action))]
    fn execute(&self, action: TodoAction) -> Result<(), TodoError>;

    /// One to-do, as of now.
    fn get(&self, id: TodoId) -> Option<Todo>;

    /// Every to-do.
    #[traced(skip)]
    fn list(&self) -> TodoList;

    /// The list now, then again each time it changes, here or on another
    /// device.
    fn changes(&self) -> architect::Subscription<TodoList>;
}

/// The JSON Schema of [`TodoAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TodoAction)
}

/// Keep a `BTreeMap` lookup in one place for the tests.
pub(crate) type ById = BTreeMap<TodoId, Todo>;

#[cfg(test)]
mod tests;
