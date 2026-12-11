//! The reminders in memory, for tests, kept by the contract's rule
//! ([`ReminderList::apply`]), so they keep the same promises as the document
//! (`reminder-conformance`).

use reminder::{Reminder, ReminderAction, ReminderError, ReminderId, ReminderList, Reminders};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Reminders held in memory; a watch channel tells subscribers.
pub struct MemoryReminders {
    list: watch::Sender<ReminderList>,
}

impl Default for MemoryReminders {
    fn default() -> Self {
        MemoryReminders {
            list: watch::Sender::new(ReminderList::new()),
        }
    }
}

impl MemoryReminders {
    pub fn new() -> MemoryReminders {
        MemoryReminders::default()
    }
}

impl Reminders for MemoryReminders {
    fn execute(&self, action: ReminderAction) -> Result<(), ReminderError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.list.send_if_modified(|list| match list.apply(&action) {
            Ok(next) => {
                let changed = next != *list;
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

    fn get(&self, id: ReminderId) -> Option<Reminder> {
        self.list.borrow().get(&id).cloned()
    }

    fn list(&self) -> ReminderList {
        self.list.borrow().clone()
    }

    fn changes(&self) -> architect::Subscription<ReminderList> {
        Box::pin(WatchStream::new(self.list.subscribe()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    reminder_conformance::suite!(MemoryReminders::new);
}
