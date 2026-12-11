//! The timer as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org for every time entry, `<org>/task:timer`
//! (`NAME`). Its root map `entries` holds one mergeable map per entry, under
//! the entry's id, with a field for each of its fields (`start`, `end`,
//! `description`, `for`). Entries are separate records, never a list inside a
//! to-do, so an entry made on the phone and one on the laptop are two
//! entries, and a stop on one device and an edited description on another
//! both stay. Why one document for all entries and not one per day or month:
//! the log is read whole for "is a timer running" and for reports, and a
//! person makes a handful of entries a day (a year is a few thousand maps,
//! well inside what Loro keeps). If that ever stops being true the document
//! splits by year under the same root, and `NAME` gains a suffix.
//!
//! **Settling.** "Is a timer running" is never stored: it is an entry with no
//! end. A unique index cannot exist in a CRDT, so two devices starting
//! offline leave two open entries in the document. Every read goes through
//! [`TimerLog::settled`] (the later start closes the earlier at its start),
//! so every device sees the same one running, and the next write (a stop, or
//! any other action) records the settlement in the document, because
//! [`TimerLog::apply`] works on the settled log and the diff of what it
//! changed includes the entry it closed. Two devices that both settle write
//! the same value into the same field.
//!
//! **Writing.** [`Timers::execute`] reads the entries as the document holds
//! them, asks [`TimerLog::apply`] what they become, and writes the difference.

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use timer::{Entry, EntryId, TimerAction, TimerError, TimerLog, Timers};

/// The document's name within its org.
pub const NAME: &str = "task:timer";

const ROOT: &str = "entries";

/// The timer, kept in one Loro document.
pub struct TimerDocument {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
}

impl TimerDocument {
    /// The entries in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> TimerDocument {
        let items = Items::new(document, ROOT, &[]);
        TimerDocument {
            feed: items.feed(),
            items,
            writing: Mutex::new(()),
        }
    }
}

/// The entries as the document holds them: two open ones stay two.
fn raw(items: &Items) -> TimerLog {
    TimerLog::from_entries(items.read::<Entry>())
}

impl Timers for TimerDocument {
    fn execute(&self, action: TimerAction) -> Result<(), TimerError> {
        // One writer at a time: the log read is the log written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = raw(&self.items);
        let after = before.apply(&action)?;
        self.items.write(before.iter(), after.iter(), |entry| entry.id.0.clone());
        Ok(())
    }

    fn get(&self, id: EntryId) -> Option<Entry> {
        raw(&self.items).settled().get(&id).cloned()
    }

    fn log(&self) -> TimerLog {
        raw(&self.items).settled()
    }

    fn changes(&self) -> Subscription<TimerLog> {
        let items = self.items.clone();
        self.feed.stream(move || raw(&items).settled())
    }
}

#[cfg(test)]
mod tests;
