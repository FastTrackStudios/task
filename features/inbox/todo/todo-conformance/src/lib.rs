//! What every [`Todos`] promises. A store runs
//! `todo_conformance::suite!(<make an empty one>)` in a test (the Loro
//! document carried by Drive, the fake in memory), so no implementation can
//! drift from [`TodoList::apply`]: the subtask cascade, the roll-forward of
//! a repeating to-do and the undo of either included.

use futures_util::{FutureExt, StreamExt};
use people::Person;
use time::{Date, Instant};
use todo::{Anchor, Repeat, Todo, TodoAction, TodoError, TodoId, TodoList, Todos};

pub mod random;

fn id(text: &str) -> TodoId {
    TodoId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn todo(name: &str) -> Todo {
    Todo::new(name, name, Instant(1_700_000_000))
}

fn add(todo: Todo) -> TodoAction {
    TodoAction::Add { todo }
}

/// Every action does what [`TodoList::apply`] says: what's read back is the
/// rule's answer, step by step. The steps cover the cascade across a family
/// and a repeating to-do rolling forward.
pub fn it_keeps_what_the_rule_decides<S: Todos>(new: impl Fn() -> S) {
    let store = new();
    assert!(store.list().is_empty(), "a new store has no to-dos");
    let weekly = Todo {
        repeat: Some(Repeat::new("FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled).unwrap()),
        due: Some(day("2026-12-07")),
        ..todo("weekly")
    };
    let steps = [
        add(todo("parent")),
        add(Todo {
            parent: Some(id("parent")),
            ..todo("a")
        }),
        add(Todo {
            parent: Some(id("parent")),
            ..todo("b")
        }),
        add(weekly),
        TodoAction::SetDue {
            id: id("a"),
            due: Some(day("2026-12-12")),
        },
        TodoAction::WaitOn {
            id: id("b"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        },
        TodoAction::StopWaiting { id: id("b") },
        TodoAction::Complete {
            id: id("a"),
            on: day("2026-12-11"),
        },
        TodoAction::Complete {
            id: id("b"),
            on: day("2026-12-11"),
        },
        TodoAction::Complete {
            id: id("weekly"),
            on: day("2026-12-07"),
        },
        TodoAction::Reopen { id: id("weekly") },
        TodoAction::Complete {
            id: id("weekly"),
            on: day("2026-12-07"),
        },
        TodoAction::SetContext {
            id: id("a"),
            context: "@home".into(),
            on: true,
        },
        TodoAction::SetContext {
            id: id("weekly"),
            context: "home".into(),
            on: true,
        },
        TodoAction::Reopen { id: id("a") },
        TodoAction::Delete { id: id("b") },
    ];
    let mut expected = TodoList::new();
    for action in steps {
        expected = expected.apply(&action).expect("the rule allows it");
        store.execute(action).expect("the store allows what the rule allows");
        assert_eq!(store.list(), expected);
        assert_eq!(store.list().settled(), expected, "what is read is settled");
    }
    assert_eq!(
        store.get(id("weekly")).and_then(|todo| todo.due),
        Some(day("2026-12-14")),
        "the repeat rolled forward"
    );
    assert_eq!(
        store.get(id("parent")).map(|todo| todo.status),
        Some(todo::Status::Open),
        "the parent was reopened by its subtask"
    );
    assert_eq!(store.get(id("b")), None);
    assert_eq!(
        store.get(id("a")).map(|todo| todo.contexts),
        store.get(id("weekly")).map(|todo| todo.contexts),
        "@home and home are one context"
    );
}

/// An undo puts back everything the action changed: the subtasks a parent
/// took with it, and the parent a last subtask completed.
pub fn undo_puts_a_whole_family_back<S: Todos>(new: impl Fn() -> S) {
    let store = new();
    for name in ["parent", "a", "b"] {
        let parent = (name != "parent").then(|| id("parent"));
        store.execute(add(Todo { parent, ..todo(name) })).expect("it's added");
    }
    store
        .execute(TodoAction::WaitOn {
            id: id("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        })
        .expect("allowed");
    let before = store.list();
    let actions = [
        TodoAction::Complete {
            id: id("parent"),
            on: day("2026-12-11"),
        },
        TodoAction::Cancel { id: id("parent") },
        TodoAction::Delete { id: id("parent") },
        TodoAction::Complete {
            id: id("b"),
            on: day("2026-12-11"),
        },
    ];
    for action in actions {
        let undo = store.list().undo_of(&action).expect("it changes something");
        store.execute(action.clone()).expect("allowed");
        assert_ne!(store.list(), before, "{action:?}");
        store.execute(undo).expect("it can be taken back");
        assert_eq!(store.list(), before, "{action:?} is as if it was never done");
    }
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Todos>(new: impl Fn() -> S) {
    let store = new();
    store.execute(add(todo("a"))).expect("it's added");
    store
        .execute(add(Todo {
            parent: Some(id("a")),
            ..todo("b")
        }))
        .expect("it's added");
    let before = store.list();
    let refused = [
        add(todo("a")),
        add(Todo {
            title: "  ".into(),
            ..todo("c")
        }),
        add(Todo {
            parent: Some(id("zz")),
            ..todo("c")
        }),
        TodoAction::SetParent {
            id: id("a"),
            parent: Some(id("b")),
        },
        TodoAction::SetTitle {
            id: id("nope"),
            title: "x".into(),
        },
        TodoAction::Reopen { id: id("a") },
        TodoAction::StopWaiting { id: id("a") },
    ];
    for action in refused {
        let expected: TodoError = before.apply(&action).expect_err("the rule refuses it");
        assert_eq!(store.execute(action.clone()), Err(expected), "{action:?}");
        assert_eq!(store.list(), before, "a refused action changes nothing");
    }
}

/// Whatever is done in whatever order, the store reads as the rule says and
/// refuses what the rule refuses.
pub fn it_keeps_the_rule_whatever_is_done<S: Todos>(new: impl Fn() -> S) {
    for round in 0..25 {
        let mut dice = random::Dice(round);
        let store = new();
        for step in 0..25 {
            let before = store.list();
            let action = random::action(&mut dice, &before, &format!("t{step}"));
            let expected = before.apply(&action);
            assert_eq!(
                store.execute(action.clone()),
                expected.clone().map(drop),
                "round {round}: {action:?}"
            );
            assert_eq!(store.list(), expected.unwrap_or(before), "round {round}: {action:?}");
            random::the_rules_hold(&store.list());
        }
    }
}

/// A subscriber hears the list as it is, then every change, and a refused
/// action is not one.
pub fn a_subscriber_hears_every_change<S: Todos>(new: impl Fn() -> S) {
    let store = new();
    let mut changes = store.changes();
    assert_eq!(
        changes.next().now_or_never().flatten(),
        Some(TodoList::new()),
        "the first item is the list now"
    );
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");

    store.execute(add(todo("a"))).expect("it's added");
    let after_add = changes.next().now_or_never().flatten().expect("told of the new to-do");
    assert!(after_add.get(&id("a")).is_some());

    let _ = store.execute(TodoAction::SetTitle {
        id: id("nope"),
        title: "x".into(),
    });
    assert!(changes.next().now_or_never().is_none(), "a refused action is not a change");

    store
        .execute(TodoAction::Complete {
            id: id("a"),
            on: day("2026-12-11"),
        })
        .expect("allowed");
    let after_done = changes.next().now_or_never().flatten().expect("told of the completion");
    assert_eq!(after_done.get(&id("a")).map(|todo| todo.status), Some(todo::Status::Done));

    // Someone subscribing late is told how things stand, not the history.
    assert_eq!(store.changes().next().now_or_never().flatten(), Some(store.list()));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Todos`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The to-do store's promises (`todo-conformance`), one test each.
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
            fn undo_puts_a_whole_family_back() {
                $crate::undo_puts_a_whole_family_back($new);
            }

            #[test]
            fn it_keeps_the_rule_whatever_is_done() {
                $crate::it_keeps_the_rule_whatever_is_done($new);
            }

            #[test]
            fn a_subscriber_hears_every_change() {
                $crate::a_subscriber_hears_every_change($new);
            }
        }
    };
}
