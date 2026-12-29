//! What every [`Reminders`] promises. A store runs
//! `reminder_conformance::suite!(<make an empty one>)` in a test (the Loro
//! document carried by Drive, the fake in memory), so no implementation can
//! drift from [`ReminderList::apply`]: raising is idempotent, a dismissal
//! stays, one taken back is gone, a refusal changes nothing.

use std::collections::BTreeSet;

use futures_util::{FutureExt, StreamExt};
use reminder::{About, Reminder, ReminderAction, ReminderError, ReminderId, ReminderList, Reminders};
use time::Instant;

fn id(text: &str) -> ReminderId {
    ReminderId(text.into())
}

fn t(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

fn reminder(name: &str, due: i64) -> Reminder {
    Reminder {
        id: id(name),
        about: About::Event {
            event: "band".into(),
            starts: t(due),
        },
        title: format!("{name} starts"),
        due: t(due),
        raised: t(due - 600),
        seen: None,
    }
}

fn raise(name: &str, due: i64) -> ReminderAction {
    ReminderAction::Raise {
        reminder: reminder(name, due),
    }
}

/// Every action does what [`ReminderList::apply`] says: what is read back is
/// the rule's answer, step by step.
pub fn it_keeps_what_the_rule_decides<S: Reminders>(new: impl Fn() -> S) {
    let store = new();
    assert!(store.list().is_empty(), "a new store has none");
    let steps = [
        raise("a", 100),
        raise("b", 200),
        raise("a", 100),
        ReminderAction::Dismiss { id: id("a"), at: t(300) },
        ReminderAction::Dismiss { id: id("a"), at: t(400) },
        raise("a", 100),
        ReminderAction::Prune {
            before: t(350),
            keep: BTreeSet::from([id("a")]),
        },
        ReminderAction::Prune {
            before: t(350),
            keep: BTreeSet::new(),
        },
        ReminderAction::DismissShown {
            reminder: reminder("c", 500),
            at: t(510),
        },
        raise("c", 500),
        ReminderAction::Withdraw { id: id("c") },
        raise("d", 600),
        ReminderAction::Withdraw { id: id("d") },
        ReminderAction::Withdraw { id: id("d") },
    ];
    let mut expected = ReminderList::new();
    for action in steps {
        expected = expected.apply(&action).expect("the rule allows it");
        store.execute(action).expect("the store allows what the rule allows");
        assert_eq!(store.list(), expected);
    }
    assert_eq!(store.get(id("a")), None, "a dismissed one was forgotten");
    assert_eq!(store.get(id("b")).map(|reminder| reminder.title), Some("b starts".into()));
    assert_eq!(
        store.get(id("c")).and_then(|reminder| reminder.seen),
        Some(t(510)),
        "dismissed before anybody raised it, it stays dismissed"
    );
    assert_eq!(store.get(id("d")), None, "one nobody has seen was taken back");
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Reminders>(new: impl Fn() -> S) {
    let store = new();
    assert_eq!(
        store.execute(ReminderAction::Dismiss { id: id("a"), at: t(0) }),
        Err(ReminderError::NoSuchReminder { id: id("a") })
    );
    store.execute(raise("a", 10)).expect("raised");
    let before = store.list();
    let mut seen = reminder("b", 20);
    seen.seen = Some(t(21));
    let nameless = ReminderAction::DismissShown {
        reminder: reminder("", 5),
        at: t(6),
    };
    for action in [raise("", 5), ReminderAction::Raise { reminder: seen }, nameless] {
        assert!(store.execute(action).is_err());
    }
    assert_eq!(store.list(), before, "a refusal changes nothing");
}

/// A subscriber is told how things stand, then each change.
pub fn a_subscriber_hears_every_change<S: Reminders>(new: impl Fn() -> S) {
    let store = new();
    let mut heard = store.changes();
    assert!(heard.next().now_or_never().flatten().is_some_and(|list| list.is_empty()));
    store.execute(raise("a", 10)).expect("raised");
    let list = heard.next().now_or_never().flatten().expect("told");
    assert_eq!(list.len(), 1);
    store
        .execute(ReminderAction::Dismiss { id: id("a"), at: t(20) })
        .expect("dismissed");
    let list = heard.next().now_or_never().flatten().expect("told");
    assert!(list.unseen().is_empty());
}

/// Every promise above as a `#[test]` of its own. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The reminder store's promises (`reminder-conformance`), one test each.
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
