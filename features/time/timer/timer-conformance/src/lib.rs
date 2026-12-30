//! What every [`Timers`] promises. A store runs
//! `timer_conformance::suite!(<make an empty one>)` in a test (the Loro
//! document carried by Drive, the fake in memory), so no implementation can
//! drift from [`TimerLog::apply`]: one running at most, stopping, switching,
//! finishing what the clock runs on, logging past time.

use futures_util::{FutureExt, StreamExt};
use time::Instant;
use timer::{EntryChange, EntryId, For, TimerAction, TimerError, TimerLog, Timers};

fn id(text: &str) -> EntryId {
    EntryId(text.into())
}

fn t(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

fn start(name: &str, at: i64) -> TimerAction {
    TimerAction::Start {
        id: id(name),
        at: t(at),
        description: name.into(),
        on: For::Todo("t1".into()),
    }
}

/// Stop whatever runs.
fn stop(at: i64) -> TimerAction {
    TimerAction::Stop {
        at: t(at),
        id: None,
        on: None,
    }
}

/// Every action does what [`TimerLog::apply`] says: what's read back is the
/// rule's answer, step by step.
pub fn it_keeps_what_the_rule_decides<S: Timers>(new: impl Fn() -> S) {
    let store = new();
    assert!(store.log().is_empty(), "a new store has no entries");
    let steps = [
        start("a", 0),
        stop(60),
        TimerAction::Log {
            id: id("past"),
            start: t(-600),
            end: t(-300),
            description: "yesterday".into(),
            on: For::Project("p".into()),
        },
        start("b", 100),
        TimerAction::Switch {
            id: id("c"),
            at: t(160),
            description: "c".into(),
            on: For::Event("e".into()),
        },
        TimerAction::Edit {
            id: id("a"),
            change: EntryChange {
                description: Some("renamed".into()),
                ..EntryChange::default()
            },
        },
        TimerAction::Stop {
            at: t(200),
            id: Some(id("c")),
            on: Some(For::Event("e".into())),
        },
        start("d", 300),
        TimerAction::Finish {
            on: For::Todo("t1".into()),
            at: t(360),
        },
        // Nothing runs on it: the moment is kept, and nothing refused.
        TimerAction::Finish {
            on: For::Todo("t2".into()),
            at: t(400),
        },
        TimerAction::Reopen {
            on: For::Todo("t2".into()),
        },
        TimerAction::KeepProject {
            on: For::Todo("t1".into()),
            project: "p".into(),
        },
        TimerAction::Delete { id: id("past") },
    ];
    let mut expected = TimerLog::new();
    for action in steps {
        expected = expected.apply(&action).expect("the rule allows it");
        store.execute(action).expect("the store allows what the rule allows");
        assert_eq!(store.log(), expected);
    }
    assert_eq!(store.get(id("a")).map(|entry| entry.description), Some("renamed".into()));
    assert_eq!(store.get(id("past")), None);
    assert_eq!(
        store.get(id("d")).and_then(|entry| entry.end),
        Some(t(360)),
        "finishing the to-do stopped its clock"
    );
    assert!(store.log().running().is_none());
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Timers>(new: impl Fn() -> S) {
    let store = new();
    assert_eq!(store.execute(stop(0)), Err(TimerError::NotRunning));
    store.execute(start("a", 10)).expect("it starts");
    let before = store.log();
    let refused = [
        start("b", 20),
        start("a", 20),
        TimerAction::Stop {
            at: t(20),
            id: None,
            on: Some(For::Todo("t2".into())),
        },
        TimerAction::Finish { on: For::None, at: t(20) },
        TimerAction::Delete { id: id("zz") },
        TimerAction::Edit {
            id: id("a"),
            change: EntryChange::default(),
        },
    ];
    for action in refused {
        let expected: TimerError = before.apply(&action).expect_err("the rule refuses it");
        assert_eq!(store.execute(action.clone()), Err(expected), "{action:?}");
        assert_eq!(store.log(), before, "a refused action changes nothing");
    }
}

/// A subscriber hears the log as it is, then every change, and a refused
/// action is not one.
pub fn a_subscriber_hears_every_change<S: Timers>(new: impl Fn() -> S) {
    let store = new();
    let mut changes = store.changes();
    assert_eq!(
        changes.next().now_or_never().flatten(),
        Some(TimerLog::new()),
        "the first item is the log now"
    );
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");

    store.execute(start("a", 0)).expect("it starts");
    let started = changes.next().now_or_never().flatten().expect("told of the start");
    assert!(started.running().is_some());

    let _ = store.execute(start("b", 5));
    assert!(changes.next().now_or_never().is_none(), "a refused action is not a change");

    store.execute(stop(30)).expect("allowed");
    let stopped = changes.next().now_or_never().flatten().expect("told of the stop");
    assert!(
        stopped.running().is_none(),
        "running is derived from the entries the stream carries"
    );

    // Someone subscribing late is told how things stand, not the history.
    assert_eq!(store.changes().next().now_or_never().flatten(), Some(store.log()));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Timers`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The timer store's promises (`timer-conformance`), one test each.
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
