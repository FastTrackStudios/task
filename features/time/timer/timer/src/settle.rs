//! Clocks started on different devices, put in order.
//!
//! No device can stop another's clock while they are apart, so a merge can
//! leave two entries open, or a stopped one lying over the one that was
//! running. This is the one rule that puts it right, from the entries alone:
//!
//! - every entry a clock made says when it was started ([`Clocked`]);
//! - an entry ends where the **next clock was started**, whether that one
//!   still runs or was stopped again long ago;
//! - an entry ends when **what it is for was finished** ([`Finished`]), if
//!   its clock was started before that. A clock started after it is new work;
//! - only what a clock made is ever shortened. Time logged by hand, imported
//!   or given an end by a person stays as it was given, and closes nothing.
//!
//! The answer depends on nothing but the log, so every device that holds the
//! same entries reads the same, and settling twice changes nothing.

use alloc::{collections::BTreeSet, vec::Vec};
use core::cmp::Ordering;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, Instant};

use crate::{Entry, For, TimerLog};

/// How a clock made an entry: what a merge puts entries in order by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Clocked {
    /// When it was started, by the clock of the device that did. It stays
    /// when a person edits the entry's `start`.
    pub at: Instant,
    /// Its place among the starts: `at`, or just after the last start that
    /// device knew of, when its own clock is behind.
    pub order: Instant,
    /// A person set its end, or filed it once it had ended: nothing shortens
    /// it any more.
    #[serde(default)]
    pub end_by_hand: bool,
}

/// When something the time was for was finished (each time, if it was opened
/// again): what stops a clock no one here knows of yet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Finished {
    #[serde(rename = "for")]
    pub on: For,
    #[serde(default)]
    pub at: BTreeSet<Instant>,
}

impl Entry {
    /// How a clock made it; none for time logged by hand. An open entry
    /// from a version that didn't write this has only its start to go by.
    fn clock(&self) -> Option<Clocked> {
        let start = self.start;
        self.clocked.or_else(|| {
            self.is_running().then_some(Clocked {
                at: start,
                order: start,
                end_by_hand: false,
            })
        })
    }
}

impl TimerLog {
    /// The log with at most one entry running and no clock over another:
    /// see the rule above ([`Clocked`], [`Finished`]). Every read and every
    /// action goes through it.
    pub fn settled(&self) -> TimerLog {
        let mut clocks: Vec<(Clocked, &Entry)> = self.clocks().collect();
        clocks.sort_by(started_first);
        let mut settled = self.clone();
        for (place, (clock, entry)) in clocks.iter().enumerate() {
            if let Some(kept) = settled.entries.get_mut(&entry.id) {
                kept.end = ended(entry, clock, &clocks[place + 1..], self.finished.get(&entry.on));
                kept.clocked = Some(*clock);
            }
        }
        settled
    }

    /// The entry running, once settled: the last clock started, if nothing
    /// ended it. "Is a timer running" is never stored.
    pub fn running(&self) -> Option<Entry> {
        let (clock, entry) = self.clocks().max_by(started_first)?;
        let runs = ended(entry, &clock, &[], self.finished.get(&entry.on)).is_none();
        runs.then(|| Entry {
            clocked: Some(clock),
            ..entry.clone()
        })
    }

    /// The place of a clock started at `at` on `on`: after every start known
    /// here, after every end a clock is known to have, and after `on` was last
    /// finished, however far behind the clock of this device is.
    pub(crate) fn place_of(&self, at: Instant, on: &For) -> Instant {
        let finished = self.finished.get(on).and_then(|finished| finished.at.last().copied());
        self.clocks()
            .map(|(clock, entry)| match entry.end {
                // Over before this one starts, whatever this device's clock says.
                Some(end) if end > at && !clock.end_by_hand => clock.order.max(end),
                _ => clock.order,
            })
            .chain(finished)
            .max()
            .map_or(at, |last| at.max(last.plus(Duration::seconds(1))))
    }

    fn clocks(&self) -> impl Iterator<Item = (Clocked, &Entry)> {
        self.entries.values().filter_map(|entry| Some((entry.clock()?, entry)))
    }
}

/// The order clocks were started in, the same on every device.
fn started_first(a: &(Clocked, &Entry), b: &(Clocked, &Entry)) -> Ordering {
    a.0.order
        .cmp(&b.0.order)
        .then(a.0.at.cmp(&b.0.at))
        .then_with(|| a.1.id.cmp(&b.1.id))
}

/// When `entry` ended, given the clocks started after it and when what it is
/// for was finished; none while it runs. An end is only ever moved earlier,
/// and never before the entry's own start.
fn ended(entry: &Entry, clock: &Clocked, later: &[(Clocked, &Entry)], finished: Option<&Finished>) -> Option<Instant> {
    if clock.end_by_hand && entry.end.is_some() {
        return entry.end;
    }
    let next = match entry.end {
        None => later.first(),
        // A start that a clock running behind dates before this one, or that
        // has its place after this one's end, was made knowing this one had
        // ended: it doesn't reach past it.
        Some(end) => later.iter().find(|(next, _)| next.at >= clock.at && next.order <= end),
    };
    let next = next.map(|(next, _)| next.at);
    let finished = finished.and_then(|finished| finished.at.range(clock.order..).next().copied());
    [next, finished]
        .into_iter()
        .flatten()
        .map(|end| end.max(entry.start))
        .chain(entry.end)
        .min()
}
