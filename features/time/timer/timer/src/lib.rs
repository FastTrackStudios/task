//! The timer.
//!
//! - **Entries are separate records**, one per stretch of time, not a list
//!   inside a to-do. Two devices that both track time offline keep both.
//! - **At most one is running**: the entry with no end. "Is a timer running"
//!   is derived from the entries, never stored. A unique index can't exist
//!   in a CRDT, so two devices starting offline can leave two open entries;
//!   [`TimerLog::settled`] decides: **the later start closes the earlier one
//!   at its start time.** Every action works on the settled log, so every
//!   device settles the same way.
//! - What an entry is *for*: a to-do, an event, a project, or nothing yet
//!   (filed later with an edit).
//! - [`TimerAction`] and [`TimerLog::apply`]: start, switch, stop, log past
//!   time, edit, delete. The clock is always an argument.
//! - Derived, never stored: [`TimerLog::running`], [`TimerLog::in_progress`],
//!   [`TimerLog::tracked`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, Instant, Interval};

/// An entry's id: any string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EntryId(pub String);

impl core::fmt::Display for EntryId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// What the time was spent on. The ids are the ones the other contracts
/// use (`todo`'s, `event`'s, `project`'s), kept as text so this contract
/// stands alone. Written `todo:<id>`, `event:<id>`, `project:<id>`, or
/// nothing at all for time not filed yet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(from = "String", into = "String")]
#[schemars(with = "String")]
pub enum For {
    /// Not filed yet.
    #[default]
    None,
    Todo(String),
    Event(String),
    Project(String),
}

impl From<String> for For {
    fn from(text: String) -> For {
        match text.split_once(':') {
            Some(("todo", id)) => For::Todo(id.into()),
            Some(("event", id)) => For::Event(id.into()),
            Some(("project", id)) => For::Project(id.into()),
            _ => For::None,
        }
    }
}

impl From<For> for String {
    fn from(on: For) -> String {
        match on {
            For::None => String::new(),
            For::Todo(id) => alloc::format!("todo:{id}"),
            For::Event(id) => alloc::format!("event:{id}"),
            For::Project(id) => alloc::format!("project:{id}"),
        }
    }
}

/// A stretch of time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub id: EntryId,
    pub start: Instant,
    /// None while it runs.
    #[serde(default)]
    pub end: Option<Instant>,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "for")]
    pub on: For,
}

impl Entry {
    pub fn is_running(&self) -> bool {
        self.end.is_none()
    }

    /// How long, counting a running one up to `now`. A negative span (clock
    /// skew, a hand edit) counts as nothing.
    pub fn length(&self, now: Instant) -> Duration {
        self.start.until(self.end.unwrap_or(now)).clamped()
    }

    /// The stretch it covers, a running one up to `now`.
    pub fn interval(&self, now: Instant) -> Interval {
        let end = self.end.unwrap_or(now).max(self.start);
        Interval { start: self.start, end }
    }
}

/// What an edit changes: anything left out stays.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct EntryChange {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "for")]
    pub on: Option<For>,
    #[serde(default)]
    pub start: Option<Instant>,
    /// `Some(None)` reopens it (and is refused while another runs).
    #[serde(default)]
    pub end: Option<Option<Instant>>,
}

/// Everything a person (or a program) does to the timer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TimerAction {
    /// Start an entry now. Refused while one runs.
    Start {
        id: EntryId,
        at: Instant,
        description: String,
        #[serde(rename = "for", default)]
        on: For,
    },
    /// Stop the one running, then start this one at the same moment; with
    /// nothing running it just starts.
    Switch {
        id: EntryId,
        at: Instant,
        description: String,
        #[serde(rename = "for", default)]
        on: For,
    },
    /// Stop the one running. Refused when none runs.
    Stop {
        at: Instant,
    },
    /// Log past time. It never needs the timer idle.
    Log {
        id: EntryId,
        start: Instant,
        end: Instant,
        description: String,
        #[serde(rename = "for", default)]
        on: For,
    },
    Edit {
        id: EntryId,
        change: EntryChange,
    },
    Delete {
        id: EntryId,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum TimerError {
    #[error("{running} is already running")]
    AlreadyRunning { running: EntryId },
    #[error("no timer is running")]
    NotRunning,
    #[error("entry {id} already exists")]
    Exists { id: EntryId },
    #[error("no entry {id}")]
    NoSuchEntry { id: EntryId },
    #[error("an entry needs an id")]
    NoId,
    #[error("an entry can't end before it starts")]
    EndsBeforeStart,
    #[error("nothing to change")]
    NothingToChange,
}

/// Every entry, by id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TimerLog {
    entries: BTreeMap<EntryId, Entry>,
}

/// What to list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Filter {
    /// Only entries that overlap this stretch.
    #[serde(default)]
    pub within: Option<Interval>,
    /// Only entries for this.
    #[serde(default, rename = "for")]
    pub on: Option<For>,
    /// Only running (`true`) or only finished (`false`) entries.
    #[serde(default)]
    pub running: Option<bool>,
}

impl TimerLog {
    pub fn new() -> TimerLog {
        TimerLog::default()
    }

    pub fn get(&self, id: &EntryId) -> Option<&Entry> {
        self.entries.get(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    /// Build from entries already as they should be (a document loading).
    pub fn from_entries(entries: impl IntoIterator<Item = Entry>) -> TimerLog {
        TimerLog {
            entries: entries.into_iter().map(|entry| (entry.id.clone(), entry)).collect(),
        }
    }

    /// The union of two devices' logs, an entry on both sides taken as the
    /// one that is further along (finished beats running, then the later
    /// end), so it is the same whichever is `self`.
    pub fn merged_with(&self, other: &TimerLog) -> TimerLog {
        let mut entries = self.entries.clone();
        for (id, theirs) in &other.entries {
            let kept = match entries.get(id) {
                Some(mine)
                    if (mine.end.is_some(), mine.end, &mine.description, &mine.on, mine.start)
                        >= (theirs.end.is_some(), theirs.end, &theirs.description, &theirs.on, theirs.start) =>
                {
                    mine.clone()
                }
                _ => theirs.clone(),
            };
            entries.insert(id.clone(), kept);
        }
        TimerLog { entries }
    }

    /// The log with at most one entry running: where two are open, the
    /// earlier is closed at the start of the next one to start. The later
    /// start wins, ties going to the greater id.
    pub fn settled(&self) -> TimerLog {
        let mut open: Vec<&Entry> = self.entries.values().filter(|entry| entry.is_running()).collect();
        if open.len() < 2 {
            return self.clone();
        }
        open.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
        let mut settled = self.clone();
        for pair in open.windows(2) {
            if let Some(entry) = settled.entries.get_mut(&pair[0].id) {
                entry.end = Some(pair[1].start);
            }
        }
        settled
    }

    /// The entry running, once settled. Derived from the entries: "is a
    /// timer running" is "is there an entry with no end".
    pub fn running(&self) -> Option<Entry> {
        self.entries
            .values()
            .filter(|entry| entry.is_running())
            .max_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)))
            .cloned()
    }

    /// Whether the thing is being worked on right now: a running entry is
    /// for it. What marks a to-do "in progress" (`Doing: …`).
    pub fn in_progress(&self, on: &For) -> bool {
        *on != For::None && self.running().is_some_and(|entry| entry.on == *on)
    }

    /// Time tracked on `on`: every entry for it, a running one up to `now`,
    /// negative spans counted as nothing.
    pub fn tracked(&self, on: &For, now: Instant) -> Duration {
        self.entries
            .values()
            .filter(|entry| entry.on == *on)
            .fold(Duration::seconds(0), |total, entry| total.plus(entry.length(now)))
    }

    /// The entries matching `filter`, earliest first, ties by id.
    pub fn list(&self, filter: &Filter, now: Instant) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = self
            .entries
            .values()
            .filter(|entry| filter.on.as_ref().is_none_or(|on| entry.on == *on))
            .filter(|entry| filter.running.is_none_or(|running| entry.is_running() == running))
            .filter(|entry| {
                filter.within.is_none_or(|within| {
                    entry.interval(now).overlaps(&within) || (entry.start == entry.end.unwrap_or(now) && within.contains(entry.start))
                })
            })
            .collect();
        out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// The log after `action`, or why it can't be done. Pure. The log is
    /// settled first, so the rules see one running entry at most.
    ///
    /// # Errors
    ///
    /// One [`TimerError`] for each way an action can be refused.
    pub fn apply(&self, action: &TimerAction) -> Result<TimerLog, TimerError> {
        let mut next = self.settled();
        match action {
            TimerAction::Start { id, at, description, on } => {
                next.check_new(id)?;
                if let Some(running) = next.running() {
                    return Err(TimerError::AlreadyRunning { running: running.id });
                }
                next.insert(id, *at, None, description, on);
            }
            TimerAction::Switch { id, at, description, on } => {
                next.check_new(id)?;
                if let Some(running) = next.running() {
                    if *at < running.start {
                        return Err(TimerError::EndsBeforeStart);
                    }
                    next.close(&running.id, *at);
                }
                next.insert(id, *at, None, description, on);
            }
            TimerAction::Stop { at } => {
                let running = next.running().ok_or(TimerError::NotRunning)?;
                if *at < running.start {
                    return Err(TimerError::EndsBeforeStart);
                }
                next.close(&running.id, *at);
            }
            TimerAction::Log {
                id,
                start,
                end,
                description,
                on,
            } => {
                next.check_new(id)?;
                if end < start {
                    return Err(TimerError::EndsBeforeStart);
                }
                next.insert(id, *start, Some(*end), description, on);
            }
            TimerAction::Edit { id, change } => {
                if *change == EntryChange::default() {
                    return Err(TimerError::NothingToChange);
                }
                let mut entry = next
                    .entries
                    .get(id)
                    .cloned()
                    .ok_or_else(|| TimerError::NoSuchEntry { id: id.clone() })?;
                if let Some(description) = &change.description {
                    entry.description.clone_from(description);
                }
                if let Some(on) = &change.on {
                    entry.on = on.clone();
                }
                if let Some(start) = change.start {
                    entry.start = start;
                }
                if let Some(end) = change.end {
                    entry.end = end;
                }
                if entry.end.is_some_and(|end| end < entry.start) {
                    return Err(TimerError::EndsBeforeStart);
                }
                if entry.is_running()
                    && let Some(other) = next.running().filter(|other| other.id != entry.id)
                {
                    return Err(TimerError::AlreadyRunning { running: other.id });
                }
                next.entries.insert(id.clone(), entry);
            }
            TimerAction::Delete { id } => {
                next.entries.remove(id).ok_or_else(|| TimerError::NoSuchEntry { id: id.clone() })?;
            }
        }
        Ok(next)
    }

    fn check_new(&self, id: &EntryId) -> Result<(), TimerError> {
        if id.0.trim().is_empty() {
            return Err(TimerError::NoId);
        }
        if self.entries.contains_key(id) {
            return Err(TimerError::Exists { id: id.clone() });
        }
        Ok(())
    }

    fn insert(&mut self, id: &EntryId, start: Instant, end: Option<Instant>, description: &str, on: &For) {
        self.entries.insert(
            id.clone(),
            Entry {
                id: id.clone(),
                start,
                end,
                description: description.into(),
                on: on.clone(),
            },
        );
    }

    fn close(&mut self, id: &EntryId, at: Instant) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.end = Some(at);
        }
    }
}

/// The timer, kept somewhere (a Loro document carried by Drive; or a fake).
/// Every answer is as of now.
#[architect::service(fake)]
pub trait Timers {
    /// Do an action, by [`TimerLog::apply`]'s rule. **Every** front end
    /// comes through here.
    #[traced(name = "timer action", record(action))]
    fn execute(&self, action: TimerAction) -> Result<(), TimerError>;

    /// One entry, as of now.
    fn get(&self, id: EntryId) -> Option<Entry>;

    /// Every entry, settled.
    #[traced(skip)]
    fn log(&self) -> TimerLog;

    /// The log now, then again each time it changes, here or on another
    /// device. The stream carries entries only; whether a timer is running
    /// is derived from them.
    fn changes(&self) -> architect::Subscription<TimerLog>;
}

/// The JSON Schema of [`TimerAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TimerAction)
}

#[cfg(test)]
mod tests;
