//! The timer.
//!
//! - **Entries are separate records**, one per stretch of time, not a list
//!   inside a to-do. Two devices that both track time offline keep both.
//! - **At most one is running**: the entry with no end. "Is a timer running"
//!   is derived from the entries, never stored. A unique index can't exist
//!   in a CRDT, so two devices starting offline can leave two open entries;
//!   [`TimerLog::settled`] decides: **the later start closes the earlier one
//!   at its start time**, also when the later one was stopped again before
//!   they met. Every action works on the settled log, so every device
//!   settles the same way (`settle.rs`).
//! - What an entry is *for*: a to-do, an event, a project, or nothing yet
//!   (filed later with an edit).
//! - **Finishing a thing stops the clock on it** ([`TimerAction::Finish`]),
//!   and the log keeps when, so a clock another device had running on it
//!   ends at that moment too, once they meet.
//! - [`TimerAction`] and [`TimerLog::apply`]: start, switch, stop, finish,
//!   reopen, log past time, edit, delete. The clock is always an argument.
//! - Derived, never stored: [`TimerLog::running`], [`TimerLog::in_progress`],
//!   [`TimerLog::tracked`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, Instant, Interval};

mod settle;
pub use settle::{Clocked, Finished};

/// How far behind a device's clock may be: a stop or a switch dated longer
/// than this before the running entry started is refused, rather than written
/// as no time at all.
const SLOWEST_CLOCK: Duration = Duration(600);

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
    /// How a clock made it; none for time logged by hand or imported (and
    /// for what older versions wrote).
    #[serde(default)]
    pub clocked: Option<Clocked>,
    /// The project it was in, said on the entry itself once the to-do or
    /// event that said so is gone.
    #[serde(default)]
    pub project: Option<String>,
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
    #[serde(default)]
    pub project: Option<String>,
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
    /// Stop the one running. Refused when none runs, or when it isn't the
    /// one named: by `id`, by what it is `for`, or by neither (whatever runs).
    Stop {
        at: Instant,
        #[serde(default)]
        id: Option<EntryId>,
        #[serde(rename = "for", default)]
        on: Option<For>,
    },
    /// What the time was for is finished (done, cancelled, gone): stop the
    /// clock on it, here and on any device that doesn't know yet. With no
    /// clock on it, the moment is all that's kept.
    Finish {
        #[serde(rename = "for")]
        on: For,
        at: Instant,
    },
    /// It wasn't finished after all: forget the last time it was, so that no
    /// clock elsewhere ends for it. One already stopped stays stopped.
    Reopen {
        #[serde(rename = "for")]
        on: For,
    },
    /// What the time was for is gone, and this is the project it was in: said
    /// on every entry for it.
    KeepProject {
        #[serde(rename = "for")]
        on: For,
        project: String,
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
    #[error("that timer isn't running: {running} is")]
    OtherRunning { running: EntryId },
    #[error("say what was finished")]
    NothingFinished,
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

/// Every entry, by id, and when what they are for was finished.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TimerLog {
    entries: BTreeMap<EntryId, Entry>,
    #[serde(default)]
    finished: BTreeMap<For, Finished>,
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
            finished: BTreeMap::new(),
        }
    }

    /// This log, knowing when these things were finished (a document loading).
    #[must_use]
    pub fn with_finished(self, finished: impl IntoIterator<Item = Finished>) -> TimerLog {
        TimerLog {
            finished: finished.into_iter().map(|finished| (finished.on.clone(), finished)).collect(),
            ..self
        }
    }

    /// When each thing was finished.
    pub fn finished(&self) -> impl Iterator<Item = &Finished> {
        self.finished.values()
    }

    /// The union of two devices' logs, an entry on both sides taken as the
    /// one that is further along (finished beats running, then the later
    /// end), so it is the same whichever is `self`. A thing finished on both
    /// was finished at both moments.
    pub fn merged_with(&self, other: &TimerLog) -> TimerLog {
        let mut entries = self.entries.clone();
        for (id, theirs) in &other.entries {
            let kept = match entries.get(id) {
                Some(mine) if further_along(mine) >= further_along(theirs) => mine.clone(),
                _ => theirs.clone(),
            };
            entries.insert(id.clone(), kept);
        }
        let mut merged = TimerLog {
            entries,
            finished: self.finished.clone(),
        };
        for finished in other.finished.values() {
            merged.remember(&finished.on, finished.at.iter().copied());
        }
        merged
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
        if let TimerAction::Start { at, .. }
        | TimerAction::Switch { at, .. }
        | TimerAction::Stop { at, .. }
        | TimerAction::Finish { at, .. } = action
        {
            next.end_by_now(self, *at);
        }
        match action {
            TimerAction::Start { id, at, description, on } => {
                next.check_new(id)?;
                if let Some(running) = next.running() {
                    return Err(TimerError::AlreadyRunning { running: running.id });
                }
                next.begin(id, *at, description, on);
            }
            TimerAction::Switch { id, at, description, on } => {
                next.check_new(id)?;
                if let Some(running) = next.running() {
                    next.stop(&running, *at)?;
                }
                next.begin(id, *at, description, on);
            }
            TimerAction::Stop { at, id, on } => {
                let running = next.running_as(id.as_ref(), on.as_ref())?;
                next.stop(&running, *at)?;
            }
            TimerAction::Finish { on, at } => next.finish(on, *at)?,
            TimerAction::Reopen { on } => {
                if let Some(finished) = next.finished.get_mut(on) {
                    finished.at.pop_last();
                }
            }
            TimerAction::KeepProject { on, project } => {
                for entry in next.entries.values_mut().filter(|entry| *on != For::None && entry.on == *on) {
                    entry.project = Some(project.clone());
                }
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
                next.entries.insert(
                    id.clone(),
                    Entry {
                        id: id.clone(),
                        start: *start,
                        end: Some(*end),
                        description: description.clone(),
                        on: on.clone(),
                        clocked: None,
                        project: None,
                    },
                );
            }
            TimerAction::Edit { id, change } => {
                let edited = next.edited(id, change)?;
                next.entries.insert(id.clone(), edited);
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

    /// The entry running, if it is the one named; naming nothing means
    /// whichever it is.
    fn running_as(&self, id: Option<&EntryId>, on: Option<&For>) -> Result<Entry, TimerError> {
        let running = self.running().ok_or(TimerError::NotRunning)?;
        if id.is_none_or(|id| running.id == *id) && on.is_none_or(|on| running.on == *on) {
            Ok(running)
        } else {
            Err(TimerError::OtherRunning { running: running.id })
        }
    }

    /// Start a clock.
    fn begin(&mut self, id: &EntryId, at: Instant, description: &str, on: &For) {
        let clocked = Clocked {
            at,
            order: self.place_of(at, on),
            end_by_hand: false,
        };
        self.entries.insert(
            id.clone(),
            Entry {
                id: id.clone(),
                start: at,
                end: None,
                description: description.into(),
                on: on.clone(),
                clocked: Some(clocked),
                project: None,
            },
        );
    }

    /// End `running` for a person who stops it.
    ///
    /// # Errors
    ///
    /// When `at` is so long before its start that a slow clock can't be why.
    fn stop(&mut self, running: &Entry, at: Instant) -> Result<(), TimerError> {
        if at.until(running.start) > SLOWEST_CLOCK {
            return Err(TimerError::EndsBeforeStart);
        }
        self.close(&running.id, at);
        Ok(())
    }

    /// An entry still open in `was`, and ended here by a clock that is ahead,
    /// can't have ended after `now`: it ends now.
    fn end_by_now(&mut self, was: &TimerLog, now: Instant) {
        for entry in self.entries.values_mut() {
            let open = was.entries.get(&entry.id).is_some_and(Entry::is_running);
            if open && entry.start <= now && entry.end.is_some_and(|end| end > now) {
                entry.end = Some(now);
            }
        }
    }

    /// End an entry. One started by a device whose clock is ahead starts
    /// after `at`: it ends where it began, rather than never.
    fn close(&mut self, id: &EntryId, at: Instant) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.end = Some(at.max(entry.start));
        }
    }

    fn finish(&mut self, on: &For, at: Instant) -> Result<(), TimerError> {
        if *on == For::None {
            return Err(TimerError::NothingFinished);
        }
        if let Some(running) = self.running().filter(|entry| entry.on == *on) {
            self.close(&running.id, at);
        }
        // Time known to be spent on it came before it was finished, however
        // far behind this device's clock is.
        let spent = self
            .entries
            .values()
            .filter(|entry| entry.on == *on && entry.clocked.is_some_and(|clock| !clock.end_by_hand))
            .filter_map(|entry| entry.end)
            .max();
        self.remember(on, [spent.map_or(at, |end| at.max(end))]);
        Ok(())
    }

    /// Keep that `on` was finished at these moments too.
    fn remember(&mut self, on: &For, at: impl IntoIterator<Item = Instant>) {
        self.finished
            .entry(on.clone())
            .or_insert_with(|| Finished {
                on: on.clone(),
                at: BTreeSet::new(),
            })
            .at
            .extend(at);
    }

    /// The entry `id` after `change`, or why it can't be.
    fn edited(&self, id: &EntryId, change: &EntryChange) -> Result<Entry, TimerError> {
        if *change == EntryChange::default() {
            return Err(TimerError::NothingToChange);
        }
        let was = self.entries.get(id).ok_or_else(|| TimerError::NoSuchEntry { id: id.clone() })?;
        let mut entry = Entry {
            id: id.clone(),
            start: change.start.unwrap_or(was.start),
            end: change.end.unwrap_or(was.end),
            description: change.description.clone().unwrap_or_else(|| was.description.clone()),
            on: change.on.clone().unwrap_or_else(|| was.on.clone()),
            clocked: was.clocked,
            project: match &change.on {
                // The project was that of what it was for before.
                Some(on) if *on != was.on => change.project.clone(),
                _ => change.project.clone().or_else(|| was.project.clone()),
            },
        };
        if entry.end.is_some_and(|end| end < entry.start) {
            return Err(TimerError::EndsBeforeStart);
        }
        if entry.is_running()
            && let Some(other) = self.running().filter(|other| other.id != entry.id)
        {
            return Err(TimerError::AlreadyRunning { running: other.id });
        }
        entry.clocked = self.clocked_after(was, &entry);
        Ok(entry)
    }

    /// How a clock made an entry a person edited from `was` to `now`: a
    /// person's word on when it ended, or on what it was for once it had
    /// ended, stands, and one opened again (or filed while it runs) is the
    /// last clock started.
    fn clocked_after(&self, was: &Entry, now: &Entry) -> Option<Clocked> {
        let last = |at: Instant| Clocked {
            at,
            order: self.place_of(at, &now.on),
            end_by_hand: false,
        };
        let (ended, filed) = (was.end != now.end, was.on != now.on);
        match was.clocked {
            _ if now.is_running() && ended => Some(last(now.start)),
            Some(clock) if now.is_running() && filed => Some(last(clock.at)),
            Some(clock) if ended || filed => Some(Clocked {
                end_by_hand: true,
                ..clock
            }),
            clocked => clocked,
        }
    }
}

/// How far along an entry is, to choose between two devices' versions of it.
fn further_along(entry: &Entry) -> impl Ord {
    let Entry {
        end,
        description,
        on,
        start,
        clocked,
        project,
        ..
    } = entry;
    (end.is_some(), *end, description, on, *start, *clocked, project)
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
