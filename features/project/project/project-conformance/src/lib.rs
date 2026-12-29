//! What every [`Projects`] promises. A store runs
//! `project_conformance::suite!(<make an empty one>)` in a test (the Loro
//! documents carried by Drive, the fake in memory), so no implementation can
//! drift from [`Portfolio::apply`].

use futures_util::{FutureExt, StreamExt};
use project::{App, Part, PartId, Portfolio, ProjectAction, ProjectError, ProjectId, Projects, State};

fn id(text: &str) -> ProjectId {
    ProjectId(text.into())
}

fn create(project: &str, name: &str) -> ProjectAction {
    ProjectAction::Create {
        id: id(project),
        name: name.into(),
        kind: "MusicRecording".into(),
        created: 1_000,
    }
}

/// Every action does what [`Portfolio::apply`] says: what's read back is the
/// rule's answer, step by step, whichever app asked.
pub fn it_keeps_what_the_rule_decides<S: Projects>(new: impl Fn() -> S) {
    let store = new();
    assert_eq!(store.portfolio(), Portfolio::new(), "a new store has no projects");
    let steps = [
        (App::Drive, create("p1", "Amazing Grace")),
        (App::Task, create("p2", "Recital")),
        (
            App::Task,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::OnHold,
            },
        ),
        (
            App::Task,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::Planned,
            },
        ),
        (
            App::Task,
            ProjectAction::SetDates {
                id: id("p1"),
                start: time::Date::new(2026, 12, 1),
                target: time::Date::new(2027, 1, 1),
            },
        ),
        (
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: Part::new("audio", "Audio", "disk", "AG/Audio"),
            },
        ),
        (
            App::Drive,
            ProjectAction::SetPartAvailable {
                id: id("p1"),
                part: PartId("audio".into()),
                on: true,
            },
        ),
        (
            App::Drive,
            ProjectAction::ShareWith {
                id: id("p1"),
                org: "cbu".into(),
                on: true,
            },
        ),
        (
            App::Task,
            ProjectAction::LinkDoc {
                id: id("p1"),
                doc: "studio:song:amazing-grace".into(),
                on: true,
            },
        ),
        (
            App::Task,
            ProjectAction::Rename {
                id: id("p2"),
                name: "Spring Recital".into(),
            },
        ),
        (App::Drive, ProjectAction::Remove { id: id("p2") }),
    ];
    let mut expected = Portfolio::new();
    for (by, action) in steps {
        expected = expected.apply(by, &action).expect("the rule allows it");
        store.execute(by, action).expect("the store allows what the rule allows");
        assert_eq!(store.portfolio(), expected);
    }
    assert_eq!(store.get(id("p1")), expected.get(&id("p1")).cloned());
    assert_eq!(store.get(id("p2")), None, "a removed project is gone");
}

/// What the rule refuses is refused with the rule's error, and nothing changes.
pub fn it_refuses_what_the_rule_refuses<S: Projects>(new: impl Fn() -> S) {
    let store = new();
    store.execute(App::Drive, create("p1", "Amazing Grace")).expect("it's made");
    let before = store.portfolio();
    let refused = [
        (App::Task, create("p1", "Again")),
        (
            App::Task,
            ProjectAction::Rename {
                id: id("nope"),
                name: "x".into(),
            },
        ),
        (
            App::Drive,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::Done,
            },
        ),
        (
            App::Task,
            ProjectAction::AddPart {
                id: id("p1"),
                part: Part::new("a", "Audio", "disk", ""),
            },
        ),
        (
            App::Drive,
            ProjectAction::Rename {
                id: id("p1"),
                name: " ".into(),
            },
        ),
    ];
    for (by, action) in refused {
        let expected: ProjectError = before.apply(by, &action).expect_err("the rule refuses it");
        assert_eq!(store.execute(by, action.clone()), Err(expected), "{action:?}");
        assert_eq!(store.portfolio(), before, "a refused action changes nothing");
    }
}

/// A subscriber hears the portfolio as it is, then every change, and a
/// refused action is not one.
pub fn a_subscriber_hears_every_change<S: Projects>(new: impl Fn() -> S) {
    let store = new();
    let mut changes = store.changes();
    let first = changes
        .next()
        .now_or_never()
        .flatten()
        .expect("the first item is the portfolio now");
    assert_eq!(first, Portfolio::new());
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");

    store.execute(App::Drive, create("p1", "Amazing Grace")).expect("it's made");
    let after_create = changes.next().now_or_never().flatten().expect("told of the new project");
    assert!(after_create.get(&id("p1")).is_some());

    let _ = store.execute(
        App::Task,
        ProjectAction::Rename {
            id: id("nope"),
            name: "x".into(),
        },
    );
    assert!(changes.next().now_or_never().is_none(), "a refused action is not a change");

    store
        .execute(
            App::Task,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::Done,
            },
        )
        .expect("allowed");
    let after_state = changes.next().now_or_never().flatten().expect("told of the state");
    assert_eq!(after_state.get(&id("p1")).map(|project| project.work.state), Some(State::Done));

    // Someone subscribing late is told how things stand, not the history.
    let mut late = store.changes();
    assert_eq!(late.next().now_or_never().flatten(), Some(store.portfolio()));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Projects`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The project store's promises (`project-conformance`), one test each.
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
