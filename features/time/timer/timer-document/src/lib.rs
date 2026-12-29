//! The timer as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org for every time entry, `<org>/task:timer`
//! (`NAME`). Its root map `entries` holds one mergeable map per entry, under
//! the entry's id, with a field for each of its fields (`start`, `end`,
//! `description`, `for`, and `clocked`: how a clock made it). Entries are
//! separate records, never a list inside a to-do, so an entry made on the
//! phone and one on the laptop are two entries, and a stop on one device and
//! an edited description on another both stay. Why one document for all entries and not one per day or month:
//! the log is read whole for "is a timer running" and for reports, and a
//! person makes a handful of entries a day (a year is a few thousand maps,
//! well inside what Loro keeps). If that ever stops being true the document
//! splits by year under the same root, and `NAME` gains a suffix.
//!
//! Its root map `finished` holds, for each thing that was finished (its key is
//! the thing, `todo:<id>`), the moments it was: a **set**, so two devices
//! that finish the same to-do both keep theirs. It is what ends a clock on a
//! device that hadn't heard. A version that doesn't know this map, or
//! `clocked`, reads the entries as it always did.
//!
//! **Settling.** "Is a timer running" is never stored: it is an entry with no
//! end. A unique index cannot exist in a CRDT, so two devices starting
//! offline leave two open entries in the document. Every read goes through
//! [`TimerLog::settled`] (the later start closes the earlier at its start,
//! and a thing finished ends the clock on it), so every device sees the same
//! one running, and the next write (a stop, or any other action) records the settlement in the document, because
//! [`TimerLog::apply`] works on the settled log and the diff of what it
//! changed includes the entry it closed. Two devices that both settle write
//! the same value into the same field.
//!
//! **Writing.** [`Timers::execute`] reads the entries as the document holds
//! them, asks [`TimerLog::apply`] what they become, and writes the difference.

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use timer::{Entry, EntryId, Finished, TimerAction, TimerError, TimerLog, Timers};

/// The document's name within its org.
pub const NAME: &str = "task:timer";

const ENTRIES: &str = "entries";

const FINISHED: &str = "finished";

/// The timer, kept in one Loro document.
pub struct TimerDocument {
    kept: Kept,
    feed: Feed,
    writing: Mutex<()>,
}

impl TimerDocument {
    /// The entries in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> TimerDocument {
        let kept = Kept {
            finished: Items::new(document.clone(), FINISHED, &["at"]),
            entries: Items::new(document, ENTRIES, &[]),
        };
        TimerDocument {
            feed: kept.entries.feed(),
            kept,
            writing: Mutex::new(()),
        }
    }
}

/// The document's two maps.
#[derive(Clone)]
struct Kept {
    entries: Items,
    finished: Items,
}

impl Kept {
    /// The log as the document holds it: two open entries stay two.
    fn raw(&self) -> TimerLog {
        TimerLog::from_entries(self.entries.read::<Entry>()).with_finished(self.finished.read::<Finished>())
    }

    fn write(&self, before: &TimerLog, after: &TimerLog) {
        self.finished
            .write(before.finished(), after.finished(), |finished| String::from(finished.on.clone()));
        self.entries.write(before.iter(), after.iter(), |entry| entry.id.0.clone());
    }
}

impl Timers for TimerDocument {
    fn execute(&self, action: TimerAction) -> Result<(), TimerError> {
        // One writer at a time: the log read is the log written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.kept.raw();
        let after = before.apply(&action)?;
        self.kept.write(&before, &after);
        Ok(())
    }

    fn get(&self, id: EntryId) -> Option<Entry> {
        self.log().get(&id).cloned()
    }

    fn log(&self) -> TimerLog {
        self.kept.raw().settled()
    }

    fn changes(&self) -> Subscription<TimerLog> {
        let kept = self.kept.clone();
        self.feed.stream(move || kept.raw().settled())
    }
}

#[cfg(test)]
mod tests;
