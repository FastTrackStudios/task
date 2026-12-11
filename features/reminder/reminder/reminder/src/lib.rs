//! Reminders: what came due while every device slept.
//!
//! A phone that is asleep can't notice that a "later" capture's day has come
//! or that a meeting is about to start. The always-on peer can: a clock there
//! looks at the captures, the calendar and the timer, and **writes what is
//! due into the reminders document**. Every device shows it, live, the same
//! way it shows everything else. Nothing is sent outside Task (no push, no
//! mail): a reminder is a record, and the app that has it open draws it.
//!
//! - [`Reminder`]: what it is about ([`About`]), the words to show, when it
//!   was due and when it was raised, and whether a person has seen it.
//! - [`ReminderAction`] and [`ReminderList::apply`]: the one rule for each
//!   change. **Raising is idempotent**: a reminder has an id made from what it
//!   is about (the capture and the day, the event and its start, the timer
//!   and how many times over its limit), so a clock that runs twice, or two
//!   peers, leave one reminder. A reminder dismissed stays dismissed.
//! - [`due`]: what is due, as a pure function of the captures, the events
//!   about to start and the timer, the time and the rules ([`Rules`]).
//!   Nothing here reads a clock.
//! - [`Reminders`]: where they are kept (a Loro document carried by Drive; or
//!   a fake).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod due;
mod list;

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Instant;

pub use due::{Inputs, Rules, due, window};
pub use list::{ReminderAction, ReminderError, ReminderList};

/// A reminder's id: made from what it is about, so the same thing due twice
/// is one reminder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ReminderId(pub String);

impl core::fmt::Display for ReminderId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a reminder is about: enough to open it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum About {
    /// A capture put off until a day, and the day has come.
    Capture { capture: String },
    /// An event about to start (or just started): the stored event's id, and
    /// when this meeting of it starts.
    Event { event: String, starts: Instant },
    /// A timer left running past the limit.
    Timer { entry: String },
}

/// Something that came due.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reminder {
    pub id: ReminderId,
    pub about: About,
    /// What to show: the capture's words, the event's title, the timer's
    /// description.
    pub title: String,
    /// When it came due (a meeting's start; the moment a capture's day began
    /// is not known to the second, so the day's start in the owner's zone).
    pub due: Instant,
    /// When the peer wrote it.
    pub raised: Instant,
    /// When a person dismissed it. Left out while unseen, so a document never
    /// writes "not seen" over a dismissal made on another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Instant>,
}

impl Reminder {
    pub fn is_seen(&self) -> bool {
        self.seen.is_some()
    }
}

/// The reminders, kept somewhere (a Loro document carried by Drive; or a
/// fake). Every answer is as of now.
#[architect::service(fake)]
pub trait Reminders {
    /// Do an action, by [`ReminderList::apply`]'s rule. **Every** writer
    /// comes through here: the peer's clock raising, a screen dismissing.
    #[traced(name = "reminder action", record(action))]
    fn execute(&self, action: ReminderAction) -> Result<(), ReminderError>;

    /// One reminder, as of now.
    fn get(&self, id: ReminderId) -> Option<Reminder>;

    /// Every reminder.
    #[traced(skip)]
    fn list(&self) -> ReminderList;

    /// The list now, then again each time it changes, here or on another
    /// device.
    fn changes(&self) -> architect::Subscription<ReminderList>;
}

/// The JSON Schema of [`ReminderAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ReminderAction)
}

#[cfg(test)]
mod tests;
