//! The fake keeps the store's promises.

use todo_fake::MemoryTodos;

todo_conformance::suite!(MemoryTodos::new);
