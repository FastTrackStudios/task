//! The reminders as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org, `<org>/task:reminder` ([`NAME`]). Its
//! root map `reminders` holds one mergeable map per reminder, under the
//! reminder's id, with a field for each of its fields. The id is made from
//! what the reminder is about, so two peers that both notice the same
//! meeting write the same map and meet in one reminder; `seen` is its own
//! field, so a dismissal on the phone and a raise on the peer both stay.
//!
//! **Writing.** [`Reminders::execute`] reads the list, asks
//! [`ReminderList::apply`] what it becomes, and writes the difference.

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use reminder::{Reminder, ReminderAction, ReminderError, ReminderId, ReminderList, Reminders};

/// The document's name within its org.
pub const NAME: &str = "task:reminder";

const ROOT: &str = "reminders";

/// The reminders, kept in one Loro document.
pub struct ReminderDocument {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
}

impl ReminderDocument {
    /// The reminders in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> ReminderDocument {
        let items = Items::new(document, ROOT, &[]);
        ReminderDocument {
            feed: items.feed(),
            items,
            writing: Mutex::new(()),
        }
    }
}

fn read(items: &Items) -> ReminderList {
    ReminderList::from_reminders(items.read::<Reminder>())
}

impl Reminders for ReminderDocument {
    fn execute(&self, action: ReminderAction) -> Result<(), ReminderError> {
        // One writer at a time: the list read is the list written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = read(&self.items);
        let after = before.apply(&action)?;
        self.items.write(before.iter(), after.iter(), |reminder| reminder.id.0.clone());
        Ok(())
    }

    fn get(&self, id: ReminderId) -> Option<Reminder> {
        read(&self.items).get(&id).cloned()
    }

    fn list(&self) -> ReminderList {
        read(&self.items)
    }

    fn changes(&self) -> Subscription<ReminderList> {
        let items = self.items.clone();
        self.feed.stream(move || read(&items))
    }
}

#[cfg(test)]
mod tests;
