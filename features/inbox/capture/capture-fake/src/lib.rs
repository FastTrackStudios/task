//! A capture store in memory, for tests, kept by the contract's rule
//! ([`CaptureList::apply`]), so it keeps the same promises as the documents
//! (`capture-conformance`).

use capture::{Capture, CaptureAction, CaptureError, CaptureId, CaptureList, Captures};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Captures held in memory; a watch channel tells subscribers.
pub struct MemoryCaptures {
    list: watch::Sender<CaptureList>,
}

impl Default for MemoryCaptures {
    fn default() -> Self {
        MemoryCaptures {
            list: watch::Sender::new(CaptureList::new()),
        }
    }
}

impl MemoryCaptures {
    pub fn new() -> MemoryCaptures {
        MemoryCaptures::default()
    }
}

impl Captures for MemoryCaptures {
    fn execute(&self, action: CaptureAction) -> Result<(), CaptureError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.list.send_if_modified(|list| match list.apply(&action) {
            Ok(next) => {
                // Like the documents: an action that leaves everything as it
                // was is not a change to tell anyone about.
                let changed = *list != next;
                *list = next;
                changed
            }
            Err(why) => {
                outcome = Err(why);
                false
            }
        });
        outcome
    }

    fn get(&self, id: CaptureId) -> Option<Capture> {
        self.list.borrow().get(&id).cloned()
    }

    fn list(&self) -> CaptureList {
        self.list.borrow().clone()
    }

    fn changes(&self) -> architect::Subscription<CaptureList> {
        Box::pin(WatchStream::new(self.list.subscribe()))
    }
}
