//! The to-dos as a Loro document, carried by Drive (or kept in memory).
//!
//! **Layout.** One document per org for all to-dos, `<org>/task:todo`
//! (`NAME`). Its root map `todos` holds one mergeable map per to-do, under the
//! to-do's id, with a field for each of its fields. `tags`, `contexts`,
//! `completed` and the links added and taken off are **sets** (a map of
//! element to `true`), so two devices adding different tags both keep theirs,
//! and a repeating to-do completed for the same date on two devices has that
//! date once. Every other field is last writer wins, field by field: the
//! title edited on the phone and the due date on the laptop both stay.
//! (`links` is still written as one list, because an app from before the two
//! link sets reads no other.) Why one document for all to-dos and not
//! one each: the list, Today and the calendar's placed to-dos read them all,
//! and a subtask's cascade (completing the last one completes its parent)
//! changes several at once, in one commit.
//!
//! **Settling.** Fields that merge one by one can leave what no action would:
//! each device completed one of two subtasks, and the parent is open with
//! both done. Every read goes through [`TodoList::settled`], which works the
//! list out from the fields alone, so every device reads the same one.
//!
//! **Writing.** [`Todos::execute`] reads the to-dos as the document holds
//! them, asks [`TodoList::apply`] what the list becomes, and writes the
//! difference. A cascade is several to-dos changing in one action, so it is
//! one commit and one message to Drive. What settling alone decided is not
//! written along with an edit of something else (`recorded`): it could
//! overwrite what a person is doing to that to-do on another device.

use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use todo::{Todo, TodoAction, TodoError, TodoId, TodoList, Todos, context_word};

/// The document's name within its org.
pub const NAME: &str = "task:todo";

const ROOT: &str = "todos";

/// The fields that are sets.
const SETS: &[&str] = &["tags", "contexts", "completed", "links_added", "links_removed"];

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

/// The to-dos as the document holds them, whatever a merge left.
fn held(items: &Items) -> TodoList {
    TodoList::from_todos(items.read::<Todo>())
}

/// The to-dos as everyone reads them.
fn read(items: &Items) -> TodoList {
    held(items).settled()
}

/// What the document is to hold once an action made the list `after`: the
/// fields the action changed, and the rest as they are `held`. When that
/// would not read as `after` (the action took away what settling went by, as
/// deleting the last subtask of a parent it finished does), the to-dos it
/// changed as a whole, and when that isn't enough either, everything as it
/// was settled.
fn recorded(held: &TodoList, after: &TodoList) -> TodoList {
    let before = held.settled();
    let changed_fields = TodoList::from_todos(after.iter().map(|todo| match (held.get(&todo.id), before.get(&todo.id)) {
        (Some(held), Some(before)) => edited(held, before, todo),
        _ => todo.clone(),
    }));
    if changed_fields.settled() == *after {
        return changed_fields;
    }
    let changed_only = TodoList::from_todos(after.iter().map(|todo| {
        let untouched = before.get(&todo.id) == Some(todo);
        held.get(&todo.id).filter(|_| untouched).unwrap_or(todo).clone()
    }));
    if changed_only.settled() == *after {
        changed_only
    } else {
        after.clone()
    }
}

/// `held` with only what an action changed: `before` is the to-do as it was
/// read, `after` as it is now. A set changes by the elements that came and
/// went.
fn edited(held: &Todo, before: &Todo, after: &Todo) -> Todo {
    macro_rules! each {
        ($($field:ident),* $(,)?) => {
            Todo {
                $($field: if before.$field == after.$field { held.$field.clone() } else { after.$field.clone() },)*
                tags: elements(&held.tags, &before.tags, &after.tags, |tag| tag),
                // A context may be held as an older app spelled it.
                contexts: elements(&held.contexts, &before.contexts, &after.contexts, |context| context_word(context)),
                completed: elements(&held.completed, &before.completed, &after.completed, |date| date),
                links_added: elements(&held.links_added, &before.links_added, &after.links_added, |link| link),
                links_removed: elements(&held.links_removed, &before.links_removed, &after.links_removed, |link| link),
            }
        };
    }
    each!(
        id,
        title,
        notes,
        status,
        priority,
        due,
        scheduled,
        placed,
        estimate,
        project,
        parent,
        waiting,
        repeat,
        completed_on,
        links,
        finished_turn,
        reopened_turn,
        creator,
        created,
    )
}

/// `held` without the elements that went from `before` to `after`, whichever
/// way it says them (`same`), and with the ones that came.
fn elements<T: Ord + Clone, K: PartialEq + ?Sized>(
    held: &BTreeSet<T>,
    before: &BTreeSet<T>,
    after: &BTreeSet<T>,
    same: impl Fn(&T) -> &K,
) -> BTreeSet<T> {
    let went: Vec<&T> = before.difference(after).collect();
    let stays = |element: &&T| !went.iter().any(|gone| same(gone) == same(element));
    held.iter().filter(stays).chain(after.difference(before)).cloned().collect()
}

impl Todos for TodoDocument {
    fn execute(&self, action: TodoAction) -> Result<(), TodoError> {
        // One writer at a time: the list read is the list written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let held = held(&self.items);
        let after = recorded(&held, &held.apply(&action)?);
        // Notes are an edit of what they said when the writing began.
        let began = match &action {
            TodoAction::SetNotes { id, was: Some(was), .. } => held.get(id).map(|todo| Todo {
                notes: was.clone(),
                ..todo.clone()
            }),
            _ => None,
        };
        let from = held
            .iter()
            .map(|todo| began.as_ref().filter(|began| began.id == todo.id).unwrap_or(todo));
        self.items.write(from, after.iter(), |todo| todo.id.0.clone());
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
