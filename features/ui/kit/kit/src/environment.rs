//! What a screen is handed to know when and where it is, and to make ids:
//! the clock, the zone, the zone database, a source of new ids and a way to
//! wait. A screen never reads these itself; the app passes them in, so
//! every rule over them is a pure function and a test says what day it is
//! (the guide's "time and randomness").

use std::{cell::Cell, future::Future, pin::Pin, rc::Rc};

use dioxus::prelude::*;
use time::{Date, FixedZones, Instant, Offset, Zone, Zoned, Zones};

/// What a screen's host provides. An implementation reads the real clock
/// (the app) or holds a fixed one (a test, the gallery).
pub trait Clock {
    /// Now.
    fn now(&self) -> Instant;

    /// The zone the person reads time in.
    fn zone(&self) -> Zone;

    /// What each zone's wall clock means.
    fn zones(&self) -> &dyn Zones;

    /// A new id, unique across devices (a UUID in the app).
    fn new_id(&self) -> String;

    /// Wait this many milliseconds. A fixed clock never wakes, so a test's
    /// screen stands still.
    fn sleep(&self, millis: u64) -> Pin<Box<dyn Future<Output = ()>>>;
}

/// A clock a screen can hold in its props: cheap to clone, equal when it is
/// the same clock.
#[derive(Clone)]
pub struct Environment(Rc<dyn Clock>);

impl PartialEq for Environment {
    fn eq(&self, other: &Environment) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Environment {
    pub fn new(clock: impl Clock + 'static) -> Environment {
        Environment(Rc::new(clock))
    }

    /// A clock stopped at `now`, in UTC, that makes ids `id-1`, `id-2`...
    pub fn fixed(now: Instant) -> Environment {
        Environment::new(FixedClock::new(now))
    }

    pub fn now(&self) -> Instant {
        self.0.now()
    }

    pub fn zone(&self) -> Zone {
        self.0.zone()
    }

    pub fn new_id(&self) -> String {
        self.0.new_id()
    }

    pub async fn sleep(&self, seconds: u32) {
        self.0.sleep(u64::from(seconds) * 1000).await;
    }

    pub async fn sleep_millis(&self, millis: u64) {
        self.0.sleep(millis).await;
    }

    /// Now, as the person's zone reads it.
    pub fn zoned_now(&self) -> Zoned {
        let (now, zone) = (self.now(), self.zone());
        self.zoned(&zone, now).unwrap_or_else(|| Zoned::new(now, Zone::utc(), Offset::UTC))
    }

    /// The day it is, where the person is.
    pub fn today(&self) -> Date {
        self.zoned_now().date()
    }
}

impl Zones for Environment {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        self.0.zones().offset_at(zone, at)
    }
}

/// A clock that says one moment, forever.
pub struct FixedClock {
    now: Instant,
    next: Cell<u64>,
}

impl FixedClock {
    pub fn new(now: Instant) -> FixedClock {
        FixedClock { now, next: Cell::new(1) }
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Instant {
        self.now
    }

    fn zone(&self) -> Zone {
        Zone::utc()
    }

    fn zones(&self) -> &dyn Zones {
        &FixedZones
    }

    fn new_id(&self) -> String {
        let id = self.next.get();
        self.next.set(id + 1);
        format!("id-{id}")
    }

    fn sleep(&self, _millis: u64) -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(std::future::pending())
    }
}

/// The environment the host provided (`KitProvider`).
pub fn use_environment() -> Environment {
    use_context::<Environment>()
}

/// Re-render once a second, so a running clock advances. The signal's value
/// is how many seconds have passed.
pub fn use_second_tick() -> Signal<u64> {
    let environment = use_environment();
    let mut tick = use_signal(|| 0u64);
    use_future(move || {
        let environment = environment.clone();
        async move {
            loop {
                environment.sleep(1).await;
                tick += 1;
            }
        }
    });
    tick
}

/// How often the clock is looked at for a new minute. Short, so a phone
/// woken in the afternoon does not go on showing the morning.
const MINUTE_LOOK: u32 = 5;

/// The minute it is (since the epoch), changing once a minute: what a "now"
/// line, a late count, an age or today's date is drawn from. Reading it
/// re-renders the reader once a minute, and at once after a sleep.
pub fn use_minute() -> Signal<i64> {
    let environment = use_environment();
    let of = |environment: &Environment| environment.now().0.div_euclid(60);
    let mut minute = use_signal(|| of(&environment));
    use_future(move || {
        let environment = environment.clone();
        async move {
            loop {
                environment.sleep(MINUTE_LOOK).await;
                crate::signals::set_if_changed(&mut minute, of(&environment));
            }
        }
    });
    minute
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_clock_says_one_day_and_counts_ids() {
        let environment = Environment::fixed(Instant(1_797_000_000));
        assert_eq!(environment.today().to_string(), "2026-12-11");
        assert_eq!((environment.new_id(), environment.new_id()), ("id-1".into(), "id-2".into()));
    }

    #[test]
    fn a_clock_is_equal_to_itself_only() {
        let one = Environment::fixed(Instant(0));
        assert!(one == one.clone() && one != Environment::fixed(Instant(0)));
    }
}
