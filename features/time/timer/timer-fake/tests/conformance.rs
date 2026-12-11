//! The fake keeps the store's promises.

use timer_fake::MemoryTimers;

timer_conformance::suite!(MemoryTimers::new);
