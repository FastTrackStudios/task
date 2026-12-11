//! A calendar in memory, for tests, kept by the contract's rule
//! ([`Calendar::apply`]), so it keeps the same promises as the documents
//! (`event-conformance`). What a wall-clock time means on a day is the
//! [`Zones`] it is given; with none, only UTC and fixed-offset zones.

use event::{Calendar, Event, EventAction, EventError, EventId, Events, Shown, Window};
use time::{FixedZones, Zones};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Events held in memory; a watch channel tells subscribers.
pub struct MemoryEvents<Z = FixedZones> {
    calendar: watch::Sender<Calendar>,
    zones: Z,
}

impl Default for MemoryEvents<FixedZones> {
    fn default() -> Self {
        MemoryEvents::with_zones(FixedZones)
    }
}

impl MemoryEvents<FixedZones> {
    pub fn new() -> MemoryEvents<FixedZones> {
        MemoryEvents::default()
    }
}

impl<Z: Zones> MemoryEvents<Z> {
    pub fn with_zones(zones: Z) -> MemoryEvents<Z> {
        MemoryEvents {
            calendar: watch::Sender::new(Calendar::new()),
            zones,
        }
    }
}

impl<Z: Zones + Send + Sync + 'static> Events for MemoryEvents<Z> {
    fn execute(&self, action: EventAction) -> Result<(), EventError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.calendar
            .send_if_modified(|calendar| match calendar.apply(&self.zones, &action) {
                Ok(next) => {
                    *calendar = next;
                    true
                }
                Err(why) => {
                    outcome = Err(why);
                    false
                }
            });
        outcome
    }

    fn get(&self, id: EventId) -> Option<Event> {
        self.calendar.borrow().get(&id).cloned()
    }

    fn calendar(&self) -> Calendar {
        self.calendar.borrow().clone()
    }

    fn range(&self, window: Window) -> Vec<Shown> {
        self.calendar.borrow().range(&self.zones, &window, &[])
    }

    fn changes(&self) -> architect::Subscription<Calendar> {
        Box::pin(WatchStream::new(self.calendar.subscribe()))
    }
}
