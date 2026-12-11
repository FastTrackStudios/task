//! The fake keeps the store's promises.

use event_fake::MemoryEvents;

event_conformance::suite!(MemoryEvents::new);
