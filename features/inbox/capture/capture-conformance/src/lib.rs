//! What every [`Captures`] promises. A store runs
//! `capture_conformance::suite!(<make an empty one>)` in a test (the Loro
//! document carried by Drive, the fake in memory), so no implementation can
//! drift from [`CaptureList::apply`]: the words kept, the creator written
//! once, the snooze by SM-2.

use capture::{Became, Capture, CaptureAction, CaptureError, CaptureId, CaptureList, Captures, Response, Source, Status};
use futures_util::{FutureExt, StreamExt};
use people::Creator;
use time::{Date, Instant};

fn id(text: &str) -> CaptureId {
    CaptureId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn capture(name: &str, at: i64) -> Capture {
    Capture::new(
        name,
        &format!("words of {name}"),
        Source::Ui,
        Instant(at),
        Creator::new("user:1", "Ana"),
    )
}

fn add(capture: Capture) -> CaptureAction {
    CaptureAction::Add { capture }
}

/// Every action does what [`CaptureList::apply`] says: what's read back is
/// the rule's answer, step by step.
pub fn it_keeps_what_the_rule_decides<S: Captures>(new: impl Fn() -> S) {
    let store = new();
    assert!(store.list().is_empty(), "a new store has no captures");
    let steps = [
        add(capture("a", 1)),
        add(capture("b", 2)),
        add(Capture {
            status: Status::Suggested,
            source: Source::Mcp,
            ..capture("s", 3)
        }),
        CaptureAction::Edit {
            id: id("a"),
            words: "new words".into(),
        },
        CaptureAction::Later {
            id: id("a"),
            response: Response::Good,
            today: day("2026-12-11"),
        },
        CaptureAction::Keep { id: id("s") },
        CaptureAction::Process {
            id: id("b"),
            into: Some(Became::Todo("t1".into())),
        },
        CaptureAction::Archive { id: id("s") },
        CaptureAction::Put { capture: capture("a", 1) },
        CaptureAction::Delete { id: id("s") },
    ];
    let mut expected = CaptureList::new();
    for action in steps {
        expected = expected.apply(&action).expect("the rule allows it");
        store.execute(action).expect("the store allows what the rule allows");
        assert_eq!(store.list(), expected);
    }
    assert_eq!(store.get(id("a")), Some(capture("a", 1)));
    assert_eq!(store.get(id("s")), None);
    assert_eq!(
        store.list().due_queue(day("2026-12-11")).len(),
        1,
        "only the open one is left to process"
    );
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Captures>(new: impl Fn() -> S) {
    let store = new();
    store.execute(add(capture("a", 1))).expect("it's added");
    store.execute(add(capture("done", 2))).expect("it's added");
    store
        .execute(CaptureAction::Process {
            id: id("done"),
            into: None,
        })
        .expect("it's processed");
    let before = store.list();
    let refused = [
        add(capture("a", 3)),
        add(Capture {
            words: "  ".into(),
            ..capture("c", 3)
        }),
        CaptureAction::Keep { id: id("a") },
        CaptureAction::Delete { id: id("zz") },
        CaptureAction::Edit {
            id: id("done"),
            words: "x".into(),
        },
        CaptureAction::Later {
            id: id("done"),
            response: Response::Hard,
            today: day("2026-12-11"),
        },
    ];
    for action in refused {
        let expected: CaptureError = before.apply(&action).expect_err("the rule refuses it");
        assert_eq!(store.execute(action.clone()), Err(expected), "{action:?}");
        assert_eq!(store.list(), before, "a refused action changes nothing");
    }
}

/// A subscriber hears the list as it is, then every change, and a refused
/// action is not one.
pub fn a_subscriber_hears_every_change<S: Captures>(new: impl Fn() -> S) {
    let store = new();
    let mut changes = store.changes();
    assert_eq!(
        changes.next().now_or_never().flatten(),
        Some(CaptureList::new()),
        "the first item is the list now"
    );
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");

    store.execute(add(capture("a", 1))).expect("it's added");
    let after_add = changes.next().now_or_never().flatten().expect("told of the new capture");
    assert!(after_add.get(&id("a")).is_some());

    let _ = store.execute(CaptureAction::Delete { id: id("nope") });
    assert!(changes.next().now_or_never().is_none(), "a refused action is not a change");

    store.execute(CaptureAction::Process { id: id("a"), into: None }).expect("allowed");
    let after = changes.next().now_or_never().flatten().expect("told of the processing");
    assert_eq!(after.get(&id("a")).map(|capture| capture.status), Some(Status::Processed));

    // Someone subscribing late is told how things stand, not the history.
    assert_eq!(store.changes().next().now_or_never().flatten(), Some(store.list()));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Captures`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The capture store's promises (`capture-conformance`), one test each.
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
