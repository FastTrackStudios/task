//! What every [`Events`] promises. A store runs
//! `event_conformance::suite!(<make an empty one>)` in a test (the Loro
//! document carried by Drive, the fake in memory), so no implementation can
//! drift from [`Calendar::apply`]: this one, this and following, and all
//! included. Only UTC is used, so no store needs a tz database to pass.

use event::{Calendar, Change, Event, EventAction, EventError, EventId, Events, Scope, Window};
use futures_util::{FutureExt, StreamExt};
use time::{Date, Duration, FixedZones, Instant, Zone, Zoned};

fn id(text: &str) -> EventId {
    EventId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn hour(date: &str, clock: &str) -> time::When {
    let start = Zoned::utc(at(&format!("{date}T{clock}:00Z")));
    time::When::Timed {
        end: start.plus(Duration::hours(1)),
        start,
    }
}

fn one(name: &str) -> Event {
    Event::new(name, name, hour("2026-12-12", "10:00"))
}

fn weekly(name: &str) -> Event {
    let mut event = Event::new(name, name, hour("2026-12-06", "10:00"));
    event.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    event
}

fn window() -> Window {
    Window::new(at("2026-12-01T00:00:00Z"), at("2027-01-01T00:00:00Z"), Zone::utc())
}

fn retitle(title: &str) -> Change {
    Change {
        title: Some(title.into()),
        ..Change::default()
    }
}

/// Every action does what [`Calendar::apply`] says: what's read back is the
/// rule's answer, step by step, and the range is the rule's range.
pub fn it_keeps_what_the_rule_decides<S: Events>(new: impl Fn() -> S) {
    let store = new();
    assert!(store.calendar().is_empty(), "a new store has no events");
    let steps = [
        EventAction::Add { event: one("dinner") },
        EventAction::Add { event: weekly("service") },
        EventAction::Skip {
            id: id("service"),
            date: day("2026-12-13"),
            on: true,
        },
        EventAction::Edit {
            id: id("service"),
            scope: Scope::This,
            occurrence: Some(day("2026-12-20")),
            change: retitle("Carols"),
            new_id: None,
        },
        EventAction::Edit {
            id: id("service"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(day("2026-12-27")),
            change: retitle("Late"),
            new_id: Some(id("service-late")),
        },
        EventAction::Delete {
            id: id("dinner"),
            scope: Scope::All,
            occurrence: None,
        },
    ];
    let mut expected = Calendar::new();
    for action in steps {
        expected = expected.apply(&FixedZones, &action).expect("the rule allows it");
        store.execute(action).expect("the store allows what the rule allows");
        assert_eq!(store.calendar(), expected);
    }
    assert_eq!(store.range(window()), expected.range(&FixedZones, &window(), &[]));
    assert_eq!(store.get(id("service-late")), expected.get(&id("service-late")).cloned());
    assert_eq!(store.get(id("dinner")), None);
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Events>(new: impl Fn() -> S) {
    let store = new();
    store.execute(EventAction::Add { event: one("a") }).expect("it's added");
    store.execute(EventAction::Add { event: weekly("s") }).expect("it's added");
    let before = store.calendar();
    let refused = [
        EventAction::Add { event: one("a") },
        EventAction::Add {
            event: Event::new("b", " ", hour("2026-12-12", "10:00")),
        },
        EventAction::Skip {
            id: id("a"),
            date: day("2026-12-12"),
            on: true,
        },
        EventAction::Delete {
            id: id("nope"),
            scope: Scope::All,
            occurrence: None,
        },
        EventAction::Edit {
            id: id("a"),
            scope: Scope::All,
            occurrence: None,
            change: Change::default(),
            new_id: None,
        },
        EventAction::Edit {
            id: id("s"),
            scope: Scope::This,
            occurrence: Some(day("2026-12-07")),
            change: retitle("x"),
            new_id: None,
        },
    ];
    for action in refused {
        let expected: EventError = before.apply(&FixedZones, &action).expect_err("the rule refuses it");
        assert_eq!(store.execute(action.clone()), Err(expected), "{action:?}");
        assert_eq!(store.calendar(), before, "a refused action changes nothing");
    }
}

/// A subscriber hears the calendar as it is, then every change, and a
/// refused action is not one.
pub fn a_subscriber_hears_every_change<S: Events>(new: impl Fn() -> S) {
    let store = new();
    let mut changes = store.changes();
    assert_eq!(
        changes.next().now_or_never().flatten(),
        Some(Calendar::new()),
        "the first item is the calendar now"
    );
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");

    store.execute(EventAction::Add { event: one("a") }).expect("it's added");
    let after_add = changes.next().now_or_never().flatten().expect("told of the new event");
    assert!(after_add.get(&id("a")).is_some());

    let _ = store.execute(EventAction::Delete {
        id: id("nope"),
        scope: Scope::All,
        occurrence: None,
    });
    assert!(changes.next().now_or_never().is_none(), "a refused action is not a change");

    store
        .execute(EventAction::Delete {
            id: id("a"),
            scope: Scope::All,
            occurrence: None,
        })
        .expect("allowed");
    let after_delete = changes.next().now_or_never().flatten().expect("told of the removal");
    assert!(after_delete.get(&id("a")).is_none());

    // Someone subscribing late is told how things stand, not the history.
    assert_eq!(store.changes().next().now_or_never().flatten(), Some(store.calendar()));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Events`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The calendar store's promises (`event-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_keeps_what_the_rule_decides() {
                $crate::it_keeps_what_the_rule_decides($new);
            }

            #[test]
            fn it_refuses_what_the_rule_refuses() {
                $crate::it_refuses_what_the_rule_refuses($new);
            }

            #[test]
            fn a_subscriber_hears_every_change() {
                $crate::a_subscriber_hears_every_change($new);
            }
        }
    };
}
