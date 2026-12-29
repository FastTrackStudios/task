//! The to-dos as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org for all to-dos, `<org>/task:todo`
//! (`NAME`). Its root map `todos` holds one mergeable map per to-do, under the
//! to-do's id, with a field for each of its fields. `tags`, `contexts` and
//! `completed` are **sets** (a map of element to `true`), so two devices
//! adding different tags both keep theirs, and a repeating to-do completed
//! for the same date on two devices has that date once. Every other field is
//! last writer wins, field by field: the title edited on the phone and the
//! due date on the laptop both stay. Why one document for all to-dos and not
//! one each: the list, Today and the calendar's placed to-dos read them all,
//! and a subtask's cascade (completing the last one completes its parent)
//! changes several at once, in one commit.
//!
//! **Writing.** [`Todos::execute`] reads the list, asks [`TodoList::apply`]
//! what it becomes, and writes the difference. A cascade is several to-dos
//! changing in one action, so it is one commit and one message to Drive.
//!
//! **Two devices.** The same to-do completed on both ends done. Two devices
//! that each complete the same subtask and the other's sibling both reach
//! the same list after they meet, because every field settles the same way
//! on every device; the cascade is not re-run on a merge, so a parent can
//! be open with every child done until someone next completes or reopens
//! one of them (the contract's rule runs on actions, never on a merge).

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use todo::{Todo, TodoAction, TodoError, TodoId, TodoList, Todos};

/// The document's name within its org.
pub const NAME: &str = "task:todo";

const ROOT: &str = "todos";

/// The fields that are sets.
const SETS: &[&str] = &["tags", "contexts", "completed"];

/// The to-dos, kept in one Loro document.
pub struct TodoDocument {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
}

impl TodoDocument {
    /// The to-dos in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> TodoDocument {
        let items = Items::new(document, ROOT, SETS).with_texts(&["notes"]);
        TodoDocument {
            feed: items.feed(),
            items,
            writing: Mutex::new(()),
        }
    }
}

fn read(items: &Items) -> TodoList {
    TodoList::from_todos(items.read::<Todo>())
}

impl Todos for TodoDocument {
    fn execute(&self, action: TodoAction) -> Result<(), TodoError> {
        // One writer at a time: the list read is the list written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = read(&self.items);
        let after = before.apply(&action)?;
        self.items.write(before.iter(), after.iter(), |todo| todo.id.0.clone());
        Ok(())
    }

    fn get(&self, id: TodoId) -> Option<Todo> {
        read(&self.items).get(&id).cloned()
    }

    fn list(&self) -> TodoList {
        read(&self.items)
    }

    fn changes(&self) -> Subscription<TodoList> {
        let items = self.items.clone();
        self.feed.stream(move || read(&items))
    }
}

#[cfg(test)]
mod tests;
