//! The captures as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org for all captures, `<org>/task:capture`
//! (`NAME`). Its root map `captures` holds one mergeable map per capture,
//! under the capture's id, with a field for each of the capture's fields
//! (`document-items` says how). Why one document and not one per capture: the
//! inbox is read whole (the deck, the badge, today's count), a capture is
//! small and short-lived, and a document per capture would be a Drive sync
//! room per thought; why not one document for everything: a phone that only
//! captures should not have to carry the time entries.
//!
//! **Writing.** [`Captures::execute`] reads the list, asks
//! [`CaptureList::apply`] what it becomes, and writes the difference
//! (`Items::write`). Storage names no action. A refused action writes
//! nothing, so it is not a change.
//!
//! **Two devices.** A capture made on each is two captures. The same one
//! processed on both ends processed, into whichever device's write wins the
//! field, the same on every device. Two devices editing different fields of
//! one capture keep both edits.

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use capture::{Capture, CaptureAction, CaptureError, CaptureId, CaptureList, Captures};
use document_items::{Document, Feed, Items};

/// The document's name within its org.
pub const NAME: &str = "task:capture";

const ROOT: &str = "captures";

/// The captures, kept in one Loro document.
pub struct CaptureDocument {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
}

impl CaptureDocument {
    /// The captures in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> CaptureDocument {
        let items = Items::new(document, ROOT, &[]);
        CaptureDocument {
            feed: items.feed(),
            items,
            writing: Mutex::new(()),
        }
    }
}

fn read(items: &Items) -> CaptureList {
    CaptureList::from_captures(items.read::<Capture>())
}

impl Captures for CaptureDocument {
    fn execute(&self, action: CaptureAction) -> Result<(), CaptureError> {
        // One writer at a time: the list read is the list written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = read(&self.items);
        let after = before.apply(&action)?;
        self.items.write(before.iter(), after.iter(), |capture| capture.id.0.clone());
        Ok(())
    }

    fn get(&self, id: CaptureId) -> Option<Capture> {
        read(&self.items).get(&id).cloned()
    }

    fn list(&self) -> CaptureList {
        read(&self.items)
    }

    fn changes(&self) -> Subscription<CaptureList> {
        let items = self.items.clone();
        self.feed.stream(move || read(&items))
    }
}

#[cfg(test)]
mod tests;
