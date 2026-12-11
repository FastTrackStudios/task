//! A timer in memory, for tests, kept by the contract's rule
//! ([`TimerLog::apply`]), so it keeps the same promises as the documents
//! (`timer-conformance`).

use timer::{Entry, EntryId, TimerAction, TimerError, TimerLog, Timers};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Entries held in memory; a watch channel tells subscribers.
pub struct MemoryTimers {
    log: watch::Sender<TimerLog>,
}

impl Default for MemoryTimers {
    fn default() -> Self {
        MemoryTimers {
            log: watch::Sender::new(TimerLog::new()),
        }
    }
}

impl MemoryTimers {
    pub fn new() -> MemoryTimers {
        MemoryTimers::default()
    }
}

impl Timers for MemoryTimers {
    fn execute(&self, action: TimerAction) -> Result<(), TimerError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.log.send_if_modified(|log| match log.apply(&action) {
            Ok(next) => {
                *log = next;
                true
            }
            Err(why) => {
                outcome = Err(why);
                false
            }
        });
        outcome
    }

    fn get(&self, id: EntryId) -> Option<Entry> {
        self.log.borrow().get(&id).cloned()
    }

    fn log(&self) -> TimerLog {
        self.log.borrow().clone()
    }

    fn changes(&self) -> architect::Subscription<TimerLog> {
        Box::pin(WatchStream::new(self.log.subscribe()))
    }
}
