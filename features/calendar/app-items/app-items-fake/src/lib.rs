//! Other apps' items held in memory: what a test (or a calendar with no
//! other app) shows. It keeps the contract's promises
//! (`app-items-conformance`).

use app_items::{AppItem, AppItems, in_order};
use time::Date;
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Items held in memory; a watch channel tells subscribers.
pub struct MemoryAppItems {
    items: watch::Sender<Vec<AppItem>>,
}

impl Default for MemoryAppItems {
    fn default() -> Self {
        MemoryAppItems {
            items: watch::Sender::new(Vec::new()),
        }
    }
}

impl MemoryAppItems {
    pub fn new() -> MemoryAppItems {
        MemoryAppItems::default()
    }

    /// Replace everything the other apps have scheduled.
    pub fn set(&self, items: Vec<AppItem>) {
        self.items.send_replace(items);
    }
}

impl AppItems for MemoryAppItems {
    fn between(&self, first: Date, last: Date) -> Vec<AppItem> {
        let mut items: Vec<AppItem> = self
            .items
            .borrow()
            .iter()
            .filter(|item| first <= item.date && item.date <= last)
            .cloned()
            .collect();
        in_order(&mut items);
        items
    }

    fn changes(&self) -> architect::Subscription<()> {
        Box::pin(tokio_stream::StreamExt::map(WatchStream::new(self.items.subscribe()), |_| ()))
    }
}
