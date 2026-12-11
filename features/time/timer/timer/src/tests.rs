use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn id(text: &str) -> EntryId {
    EntryId(text.to_string())
}

fn t(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

fn start(entry: &str, at: i64, on: For) -> TimerAction {
    TimerAction::Start {
        id: id(entry),
        at: t(at),
        description: entry.to_string(),
        on,
    }
}

fn run(log: &TimerLog, action: TimerAction) -> TimerLog {
    log.apply(&action).expect("the action is allowed")
}

fn refused(log: &TimerLog, action: TimerAction) -> TimerError {
    log.apply(&action).expect_err("the action is refused")
}

fn todo(name: &str) -> For {
    For::Todo(name.to_string())
}

// ── ported from old Task's start_stop_cascade.rs ────────────────────────

#[test]
fn second_start_conflicts_with_already_running() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    assert_eq!(
        refused(&log, start("b", 10, For::None)),
        TimerError::AlreadyRunning { running: id("a") }
    );
    assert_eq!(log.len(), 1, "nothing was written");
}

#[test]
fn start_then_stop_round_trip() {
    let log = run(&TimerLog::new(), start("a", 0, todo("t1")));
    assert_eq!(log.running().map(|entry| entry.id), Some(id("a")));
    let log = run(&log, TimerAction::Stop { at: t(90) });
    assert_eq!(log.running(), None);
    let entry = log.get(&id("a")).unwrap();
    assert_eq!(entry.end, Some(t(90)));
    assert_eq!(entry.length(t(1000)), Duration::seconds(90));
}

#[test]
fn stop_without_active_timer_errors() {
    assert_eq!(refused(&TimerLog::new(), TimerAction::Stop { at: t(0) }), TimerError::NotRunning);
}

#[test]
fn switch_closes_then_opens_in_one_call() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let log = run(
        &log,
        TimerAction::Switch {
            id: id("b"),
            at: t(60),
            description: "b".into(),
            on: For::Project("p".into()),
        },
    );
    assert_eq!(
        log.get(&id("a")).unwrap().end,
        Some(t(60)),
        "the old one ends where the new one starts"
    );
    assert_eq!(log.running().map(|entry| entry.id), Some(id("b")));
    assert_eq!(log.iter().filter(|entry| entry.is_running()).count(), 1);
}

#[test]
fn switch_with_no_existing_session_just_opens() {
    let log = run(
        &TimerLog::new(),
        TimerAction::Switch {
            id: id("a"),
            at: t(0),
            description: String::new(),
            on: For::None,
        },
    );
    assert_eq!(log.running().map(|entry| entry.id), Some(id("a")));
    assert_eq!(log.len(), 1);
}

#[test]
fn log_session_skips_active_invariant() {
    // `log_past_does_not_need_idle`
    let log = run(&TimerLog::new(), start("running", 1000, For::None));
    let log = run(
        &log,
        TimerAction::Log {
            id: id("past"),
            start: t(0),
            end: t(600),
            description: "yesterday".into(),
            on: For::None,
        },
    );
    assert_eq!(log.len(), 2);
    assert_eq!(log.running().map(|entry| entry.id), Some(id("running")));
}

// ── what the rewrite decided ────────────────────────────────────────────

#[test]
fn two_devices_start_offline_converge_to_one() {
    // Two devices, each idle, each starts a timer while offline; then they
    // meet, in either order, and with a resend.
    let one = run(&TimerLog::new(), start("phone", 100, todo("t1")));
    let two = run(&TimerLog::new(), start("laptop", 160, todo("t2")));
    let a = one.merged_with(&two).settled();
    let b = two.merged_with(&one).merged_with(&one).settled();
    assert_eq!(a, b, "the same whichever arrives first");
    assert_eq!(a.running().map(|entry| entry.id), Some(id("laptop")), "the later start wins");
    assert_eq!(
        a.get(&id("phone")).unwrap().end,
        Some(t(160)),
        "and closes the earlier at its start time"
    );
    assert_eq!(a.iter().filter(|entry| entry.is_running()).count(), 1);
    assert_eq!(a.settled(), a, "settling twice changes nothing");
}

#[test]
fn three_open_entries_settle_into_a_chain() {
    let log = TimerLog::from_entries([
        Entry {
            id: id("a"),
            start: t(0),
            end: None,
            description: String::new(),
            on: For::None,
        },
        Entry {
            id: id("b"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
        },
        Entry {
            id: id("c"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
        },
    ]);
    let settled = log.settled();
    assert_eq!(settled.get(&id("a")).unwrap().end, Some(t(50)));
    assert_eq!(settled.get(&id("b")).unwrap().end, Some(t(50)), "a tie goes to the greater id");
    assert_eq!(settled.running().map(|entry| entry.id), Some(id("c")));
}

#[test]
fn an_action_settles_what_it_was_given() {
    let log = TimerLog::from_entries([
        Entry {
            id: id("a"),
            start: t(0),
            end: None,
            description: String::new(),
            on: For::None,
        },
        Entry {
            id: id("b"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
        },
    ]);
    let stopped = run(&log, TimerAction::Stop { at: t(80) });
    assert!(stopped.iter().all(|entry| !entry.is_running()));
    assert_eq!(stopped.get(&id("a")).unwrap().end, Some(t(50)));
    assert_eq!(stopped.get(&id("b")).unwrap().end, Some(t(80)));
}

#[test]
fn running_is_derived_from_open_entry() {
    let log = run(&TimerLog::new(), start("a", 0, todo("t1")));
    assert!(log.get(&id("a")).unwrap().is_running());
    assert_eq!(log.running().unwrap().id, id("a"));
    let finished = run(&log, TimerAction::Stop { at: t(5) });
    assert!(finished.running().is_none());
    // Nothing else is stored: a log loaded from entries alone says the same.
    assert_eq!(TimerLog::from_entries(log.iter().cloned()).running(), log.running());
}

#[test]
fn in_progress_follows_the_running_entry() {
    let log = run(&TimerLog::new(), start("a", 0, todo("t1")));
    assert!(log.in_progress(&todo("t1")));
    assert!(!log.in_progress(&todo("t2")));
    assert!(!log.in_progress(&For::None), "unfiled time is in progress for nothing");
    let log = run(&log, TimerAction::Stop { at: t(5) });
    assert!(!log.in_progress(&todo("t1")));
}

#[test]
fn tracked_seconds_clamps_negative_spans() {
    let log = TimerLog::from_entries([
        Entry {
            id: id("a"),
            start: t(0),
            end: Some(t(100)),
            description: String::new(),
            on: todo("t1"),
        },
        Entry {
            id: id("skewed"),
            start: t(500),
            end: Some(t(400)),
            description: String::new(),
            on: todo("t1"),
        },
        Entry {
            id: id("running"),
            start: t(1000),
            end: None,
            description: String::new(),
            on: todo("t1"),
        },
        Entry {
            id: id("other"),
            start: t(0),
            end: Some(t(9999)),
            description: String::new(),
            on: todo("t2"),
        },
    ]);
    assert_eq!(
        log.tracked(&todo("t1"), t(1060)),
        Duration::seconds(160),
        "100, nothing for the skewed one, 60 for the running one"
    );
    assert_eq!(
        log.tracked(&todo("t1"), t(0)),
        Duration::seconds(100),
        "a clock behind the start counts nothing"
    );
}

#[test]
fn start_from_todo_event_project_or_bare() {
    let mut log = TimerLog::new();
    for (index, on) in [todo("t1"), For::Event("e1".into()), For::Project("p1".into()), For::None]
        .into_iter()
        .enumerate()
    {
        let name = alloc::format!("e{index}");
        log = run(
            &log,
            TimerAction::Switch {
                id: id(&name),
                at: t(index as i64 * 10),
                description: String::new(),
                on: on.clone(),
            },
        );
        assert_eq!(log.running().unwrap().on, on);
    }
    assert_eq!(log.len(), 4);
}

#[test]
fn edit_and_delete_entry() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let log = run(&log, TimerAction::Stop { at: t(100) });
    let change = EntryChange {
        description: Some("mixing".into()),
        on: Some(For::Project("p".into())),
        end: Some(Some(t(200))),
        ..EntryChange::default()
    };
    let log = run(&log, TimerAction::Edit { id: id("a"), change });
    let entry = log.get(&id("a")).unwrap();
    assert_eq!(
        (entry.description.as_str(), &entry.on, entry.end),
        ("mixing", &For::Project("p".into()), Some(t(200)))
    );
    assert_eq!(
        refused(
            &log,
            TimerAction::Edit {
                id: id("a"),
                change: EntryChange {
                    start: Some(t(300)),
                    ..EntryChange::default()
                }
            }
        ),
        TimerError::EndsBeforeStart
    );
    assert_eq!(
        refused(
            &log,
            TimerAction::Edit {
                id: id("a"),
                change: EntryChange::default()
            }
        ),
        TimerError::NothingToChange
    );
    assert_eq!(
        refused(
            &log,
            TimerAction::Edit {
                id: id("zz"),
                change: EntryChange {
                    start: Some(t(1)),
                    ..EntryChange::default()
                }
            }
        ),
        TimerError::NoSuchEntry { id: id("zz") }
    );
    let log = run(&log, TimerAction::Delete { id: id("a") });
    assert!(log.is_empty());
    assert_eq!(
        refused(&log, TimerAction::Delete { id: id("a") }),
        TimerError::NoSuchEntry { id: id("a") }
    );
}

#[test]
fn reopening_an_entry_is_refused_while_another_runs() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let log = run(&log, TimerAction::Stop { at: t(10) });
    let log = run(&log, start("b", 20, For::None));
    let reopen = TimerAction::Edit {
        id: id("a"),
        change: EntryChange {
            end: Some(None),
            ..EntryChange::default()
        },
    };
    assert_eq!(refused(&log, reopen.clone()), TimerError::AlreadyRunning { running: id("b") });
    let log = run(&log, TimerAction::Stop { at: t(30) });
    assert!(run(&log, reopen).running().is_some());
}

#[test]
fn list_by_range_and_project() {
    let mut log = TimerLog::new();
    for (name, from, to, on) in [
        ("a", 0, 100, todo("t1")),
        ("b", 100, 200, For::Project("p".into())),
        ("c", 300, 400, For::Project("p".into())),
    ] {
        log = run(
            &log,
            TimerAction::Log {
                id: id(name),
                start: t(from),
                end: t(to),
                description: String::new(),
                on,
            },
        );
    }
    log = run(&log, start("run", 1000, For::Project("p".into())));
    let ids = |filter: &Filter| -> Vec<EntryId> { log.list(filter, t(1100)).into_iter().map(|entry| entry.id.clone()).collect() };
    assert_eq!(ids(&Filter::default()), vec![id("a"), id("b"), id("c"), id("run")]);
    assert_eq!(
        ids(&Filter {
            on: Some(For::Project("p".into())),
            ..Filter::default()
        }),
        vec![id("b"), id("c"), id("run")]
    );
    assert_eq!(
        ids(&Filter {
            within: Interval::new(t(100), t(300)),
            ..Filter::default()
        }),
        vec![id("b")],
        "back-to-back shares an edge, not time"
    );
    assert_eq!(
        ids(&Filter {
            within: Interval::new(t(1050), t(1200)),
            ..Filter::default()
        }),
        vec![id("run")],
        "a running one counts up to now"
    );
    assert_eq!(
        ids(&Filter {
            running: Some(true),
            ..Filter::default()
        }),
        vec![id("run")]
    );
}

#[test]
fn what_is_not_allowed_is_refused() {
    let log = run(&TimerLog::new(), start("a", 100, For::None));
    assert_eq!(refused(&log, start("a", 200, For::None)), TimerError::Exists { id: id("a") });
    assert_eq!(refused(&TimerLog::new(), start(" ", 0, For::None)), TimerError::NoId);
    assert_eq!(refused(&log, TimerAction::Stop { at: t(50) }), TimerError::EndsBeforeStart);
    assert_eq!(
        refused(
            &TimerLog::new(),
            TimerAction::Log {
                id: id("x"),
                start: t(10),
                end: t(5),
                description: String::new(),
                on: For::None
            }
        ),
        TimerError::EndsBeforeStart
    );
    assert_eq!(
        refused(
            &log,
            TimerAction::Switch {
                id: id("b"),
                at: t(50),
                description: String::new(),
                on: For::None
            }
        ),
        TimerError::EndsBeforeStart
    );
}

#[test]
fn applying_never_changes_the_log_it_was_given() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let before = log.clone();
    let _ = log.apply(&TimerAction::Stop { at: t(5) });
    let _ = log.apply(&TimerAction::Delete { id: id("zz") });
    assert_eq!(log, before);
}

#[test]
fn an_action_is_json_a_person_or_a_program_can_send() {
    let action: TimerAction =
        serde_json::from_str(r#"{"action": "start", "id": "a", "at": 1800000000, "description": "mix", "for": "todo:x"}"#).unwrap();
    assert_eq!(
        action,
        TimerAction::Start {
            id: id("a"),
            at: Instant(1_800_000_000),
            description: "mix".into(),
            on: todo("x")
        }
    );
    let bare: TimerAction = serde_json::from_str(r#"{"action": "start", "id": "a", "at": 1800000000, "description": "mix"}"#).unwrap();
    assert!(matches!(bare, TimerAction::Start { on: For::None, .. }));
    let entry = Entry {
        id: id("a"),
        start: t(0),
        end: None,
        description: "mix".into(),
        on: todo("t1"),
    };
    let json = serde_json::to_string(&entry).unwrap();
    assert!(json.contains("\"for\":\"todo:t1\""), "{json}");
    assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), entry);
    assert!(serde_json::to_string(&action_schema()).unwrap().contains("switch"));
}
