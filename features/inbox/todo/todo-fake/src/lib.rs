//! A to-do store in memory, for tests, kept by the contract's rule
//! ([`TodoList::apply`]), so it keeps the same promises as the documents
//! (`todo-conformance`). What `apply` gives is settled
//! ([`TodoList::settled`]), and nothing merges here, so what it holds is
//! what everyone reads.

use todo::{Todo, TodoAction, TodoError, TodoId, TodoList, Todos};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// To-dos held in memory; a watch channel tells subscribers.
pub struct MemoryTodos {
    list: watch::Sender<TodoList>,
}

impl Default for MemoryTodos {
    fn default() -> Self {
        MemoryTodos {
            list: watch::Sender::new(TodoList::new()),
        }
    }
}

impl MemoryTodos {
    pub fn new() -> MemoryTodos {
        MemoryTodos::default()
    }
}

impl Todos for MemoryTodos {
    fn execute(&self, action: TodoAction) -> Result<(), TodoError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.list.send_if_modified(|list| match list.apply(&action) {
            Ok(next) => {
                *list = next;
                true
            }
            Err(why) => {
                outcome = Err(why);
                false
            }
        });
        outcome
    }

    fn get(&self, id: TodoId) -> Option<Todo> {
        self.list.borrow().get(&id).cloned()
    }

    fn list(&self) -> TodoList {
        self.list.borrow().clone()
    }

    fn changes(&self) -> architect::Subscription<TodoList> {
        Box::pin(WatchStream::new(self.list.subscribe()))
    }
}
