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

fn switch(entry: &str, at: i64, on: For) -> TimerAction {
    TimerAction::Switch {
        id: id(entry),
        at: t(at),
        description: entry.to_string(),
        on,
    }
}

fn finish(on: For, at: i64) -> TimerAction {
    TimerAction::Finish { on, at: t(at) }
}

fn logged(entry: &str, from: i64, to: i64, on: For) -> TimerAction {
    TimerAction::Log {
        id: id(entry),
        start: t(from),
        end: t(to),
        description: entry.to_string(),
        on,
    }
}

/// When an entry starts and ends, in the tests' seconds.
fn times(log: &TimerLog, entry: &str) -> (i64, Option<i64>) {
    let entry = log.get(&id(entry)).expect("the entry is there");
    (entry.start.0 - t(0).0, entry.end.map(|end| end.0 - t(0).0))
}

fn stop(at: Instant) -> TimerAction {
    TimerAction::Stop { at, id: None, on: None }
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
    let log = run(&log, stop(t(90)));
    assert_eq!(log.running(), None);
    let entry = log.get(&id("a")).unwrap();
    assert_eq!(entry.end, Some(t(90)));
    assert_eq!(entry.length(t(1000)), Duration::seconds(90));
}

#[test]
fn stop_without_active_timer_errors() {
    assert_eq!(refused(&TimerLog::new(), stop(t(0))), TimerError::NotRunning);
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
            clocked: None,
            project: None,
        },
        Entry {
            id: id("b"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
            clocked: None,
            project: None,
        },
        Entry {
            id: id("c"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
            clocked: None,
            project: None,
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
            clocked: None,
            project: None,
        },
        Entry {
            id: id("b"),
            start: t(50),
            end: None,
            description: String::new(),
            on: For::None,
            clocked: None,
            project: None,
        },
    ]);
    let stopped = run(&log, stop(t(80)));
    assert!(stopped.iter().all(|entry| !entry.is_running()));
    assert_eq!(stopped.get(&id("a")).unwrap().end, Some(t(50)));
    assert_eq!(stopped.get(&id("b")).unwrap().end, Some(t(80)));
}

#[test]
fn running_is_derived_from_open_entry() {
    let log = run(&TimerLog::new(), start("a", 0, todo("t1")));
    assert!(log.get(&id("a")).unwrap().is_running());
    assert_eq!(log.running().unwrap().id, id("a"));
    let finished = run(&log, stop(t(5)));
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
    let log = run(&log, stop(t(5)));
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
            clocked: None,
            project: None,
        },
        Entry {
            id: id("skewed"),
            start: t(500),
            end: Some(t(400)),
            description: String::new(),
            on: todo("t1"),
            clocked: None,
            project: None,
        },
        Entry {
            id: id("running"),
            start: t(1000),
            end: None,
            description: String::new(),
            on: todo("t1"),
            clocked: None,
            project: None,
        },
        Entry {
            id: id("other"),
            start: t(0),
            end: Some(t(9999)),
            description: String::new(),
            on: todo("t2"),
            clocked: None,
            project: None,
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
    let log = run(&log, stop(t(100)));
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
    let log = run(&log, stop(t(10)));
    let log = run(&log, start("b", 20, For::None));
    let reopen = TimerAction::Edit {
        id: id("a"),
        change: EntryChange {
            end: Some(None),
            ..EntryChange::default()
        },
    };
    assert_eq!(refused(&log, reopen.clone()), TimerError::AlreadyRunning { running: id("b") });
    let log = run(&log, stop(t(30)));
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
        refused(&log, switch("b", 100 - 2 * 86_400, For::None)),
        TimerError::EndsBeforeStart,
        "days before the running one is old time, not a slow clock"
    );
    assert_eq!(
        refused(&log, TimerAction::Finish { on: For::None, at: t(200) }),
        TimerError::NothingFinished
    );
}

#[test]
fn applying_never_changes_the_log_it_was_given() {
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let before = log.clone();
    let _ = log.apply(&stop(t(5)));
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
        clocked: None,
        project: None,
    };
    let json = serde_json::to_string(&entry).unwrap();
    assert!(json.contains("\"for\":\"todo:t1\""), "{json}");
    assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), entry);
    assert!(serde_json::to_string(&action_schema()).unwrap().contains("switch"));
}

// ── the clock and what it is for ────────────────────────────────────────

#[test]
fn finishing_what_the_clock_runs_on_stops_it_and_nothing_starts_it_again() {
    let log = run(&TimerLog::new(), start("a", 0, todo("mix")));
    let log = run(&log, finish(todo("mix"), 1800));
    assert_eq!(times(&log, "a"), (0, Some(1800)));
    assert_eq!(log.running(), None);
    // A clock started on it afterwards is new work, and runs.
    let log = run(&log, start("b", 1800, todo("mix")));
    assert!(log.in_progress(&todo("mix")), "started in the same second as it was finished");
    assert_eq!(log.settled(), log);
}

#[test]
fn finishing_something_else_leaves_the_clock_running() {
    let log = run(&TimerLog::new(), start("a", 0, todo("mix")));
    let log = run(&log, finish(todo("email"), 60));
    assert!(log.in_progress(&todo("mix")));
    let idle = run(&TimerLog::new(), finish(todo("email"), 60));
    assert!(
        idle.is_empty(),
        "with no clock on it there is nothing to stop, and nothing is refused"
    );
}

#[test]
fn a_stop_that_names_a_todo_never_stops_another_ones_clock() {
    let log = run(&TimerLog::new(), start("mixing", 0, todo("mix")));
    let done_on_the_other_card = TimerAction::Stop {
        at: t(60),
        id: None,
        on: Some(todo("reply")),
    };
    assert_eq!(
        refused(&log, done_on_the_other_card),
        TimerError::OtherRunning { running: id("mixing") }
    );
    let by_id = |entry: &str| TimerAction::Stop {
        at: t(60),
        id: Some(id(entry)),
        on: None,
    };
    assert!(matches!(refused(&log, by_id("old")), TimerError::OtherRunning { .. }));
    assert_eq!(run(&log, by_id("mixing")).running(), None);
    let named = TimerAction::Stop {
        at: t(60),
        id: None,
        on: Some(todo("mix")),
    };
    let stopped = run(&log, named.clone());
    assert_eq!(times(&stopped, "mixing"), (0, Some(60)));
    assert_eq!(refused(&stopped, named), TimerError::NotRunning);
}

#[test]
fn a_stop_written_before_it_could_name_anything_still_reads() {
    let action: TimerAction = serde_json::from_str(r#"{"action": "stop", "at": 1800000000}"#).unwrap();
    assert_eq!(action, stop(t(0)));
    let named: TimerAction = serde_json::from_str(r#"{"action": "stop", "at": 1800000000, "for": "todo:mix"}"#).unwrap();
    assert!(matches!(named, TimerAction::Stop { on: Some(on), .. } if on == todo("mix")));
}

#[test]
fn a_clock_started_by_a_device_that_is_ahead_can_be_stopped_and_switched_at_once() {
    // The laptop is five minutes fast: its 300 is everyone else's 0.
    let log = run(&TimerLog::new(), start("laptop", 300, todo("mix")));
    let stopped = run(&log, stop(t(120)));
    assert_eq!(times(&stopped, "laptop"), (300, Some(300)));
    // The next one runs from when it was started, though the laptop's
    // "later" start is in the log.
    let next = run(&stopped, start("phone", 180, todo("reply")));
    assert_eq!(next.running().map(|entry| entry.id), Some(id("phone")));
    assert_eq!(times(&next, "phone"), (180, None));

    let switched = run(&log, switch("phone", 120, todo("reply")));
    assert_eq!(switched.running().map(|entry| entry.id), Some(id("phone")));
    assert_eq!(times(&switched, "phone"), (120, None));
    assert_eq!(switched.settled(), switched);
}

#[test]
fn two_clocks_in_one_second_leave_the_second_one_running() {
    // Ids that sort either way.
    for (first, second) in [("a", "b"), ("b", "a")] {
        let log = run(&TimerLog::new(), start(first, 0, For::None));
        let log = run(&log, switch(second, 0, For::None));
        assert_eq!(log.running().map(|entry| entry.id), Some(id(second)));
        assert_eq!(times(&log, first), (0, Some(0)));
    }
}

// ── what a merge leaves ─────────────────────────────────────────────────

/// Two devices' logs once they have met, the same whichever way round.
fn met(one: &TimerLog, two: &TimerLog) -> TimerLog {
    let merged = one.merged_with(two).settled();
    assert_eq!(two.merged_with(one).settled(), merged, "the same on both");
    assert_eq!(merged.settled(), merged, "settling twice changes nothing");
    merged
}

#[test]
fn a_clock_started_and_stopped_offline_still_closes_the_one_before_it() {
    // The phone runs Mix from 9:00; the laptop, offline, Email 10:00-10:30.
    let phone = run(&TimerLog::new(), start("mix", 0, todo("mix")));
    let laptop = run(&TimerLog::new(), start("email", 3600, todo("email")));
    let laptop = run(&laptop, stop(t(5400)));
    let log = met(&phone, &laptop);
    assert_eq!(times(&log, "mix"), (0, Some(3600)), "it ends where Email began");
    assert_eq!(times(&log, "email"), (3600, Some(5400)));
    assert_eq!(log.running(), None);
}

#[test]
fn an_entry_closed_later_on_another_device_is_cut_back_to_the_next_start() {
    // A runs on both. The laptop switches to C at 9:30, the phone to B at
    // 10:00, and the phone's end of A is the one that is kept.
    let both = run(&TimerLog::new(), start("a", 0, For::None));
    let laptop = run(&both, switch("c", 1800, For::None));
    let phone = run(&both, switch("b", 3600, For::None));
    let log = met(&laptop, &phone);
    assert_eq!(times(&log, "a"), (0, Some(1800)));
    assert_eq!(times(&log, "c"), (1800, Some(3600)));
    assert_eq!(log.running().map(|entry| entry.id), Some(id("b")));
}

#[test]
fn a_todo_finished_offline_ends_the_clock_another_device_had_on_it() {
    // The laptop's clock runs on Mix from 9:00; the phone, offline and not
    // knowing, finishes Mix at 10:00. They meet in the evening.
    let laptop = run(&TimerLog::new(), start("a", 0, todo("mix")));
    let phone = run(&TimerLog::new(), finish(todo("mix"), 3600));
    let log = met(&laptop, &phone);
    assert_eq!(times(&log, "a"), (0, Some(3600)));
    assert_eq!(log.running(), None);
    assert_eq!(log.tracked(&todo("mix"), t(36_000)), Duration::seconds(3600), "an hour, not ten");
    // Stopped by hand in the evening before they met: still an hour.
    let stopped = run(&laptop, stop(t(36_000)));
    assert_eq!(times(&met(&stopped, &phone), "a"), (0, Some(3600)));
}

#[test]
fn time_logged_by_hand_is_never_shortened_and_closes_nothing() {
    let phone = run(&TimerLog::new(), logged("by hand", 0, 7200, todo("mix")));
    let laptop = run(&TimerLog::new(), start("clock", 3600, todo("email")));
    let laptop = run(&laptop, finish(todo("mix"), 5400));
    let log = met(&phone, &laptop);
    assert_eq!(times(&log, "by hand"), (0, Some(7200)));

    // Time logged later than a clock started doesn't stop that clock.
    let log = run(&log, logged("lunch", 4000, 5000, For::None));
    assert_eq!(times(&log, "clock"), (3600, None));
    assert_eq!(log.running().map(|entry| entry.id), Some(id("clock")));
}

#[test]
fn an_end_a_person_set_stays_whatever_is_merged_in() {
    let phone = run(&TimerLog::new(), start("a", 0, For::None));
    let phone = run(&phone, stop(t(600)));
    let end = |end: i64| TimerAction::Edit {
        id: id("a"),
        change: EntryChange {
            end: Some(Some(t(end))),
            ..EntryChange::default()
        },
    };
    let phone = run(&phone, end(3600));
    let laptop = run(&TimerLog::new(), start("b", 1800, For::None));
    let log = met(&phone, &laptop);
    assert_eq!(times(&log, "a"), (0, Some(3600)));
    assert_eq!(log.running().map(|entry| entry.id), Some(id("b")));
}

#[test]
fn time_filed_afterwards_on_a_finished_todo_keeps_its_length() {
    let file = |on: For| TimerAction::Edit {
        id: id("a"),
        change: EntryChange {
            on: Some(on),
            ..EntryChange::default()
        },
    };
    let log = run(&TimerLog::new(), start("a", 0, For::None));
    let log = run(&log, finish(todo("mix"), 1800));
    let running = run(&log, file(todo("mix")));
    assert_eq!(times(&running, "a"), (0, None), "filed while it runs, it runs on");
    let stopped = run(&run(&log, stop(t(3600))), file(todo("mix")));
    assert_eq!(times(&stopped, "a"), (0, Some(3600)));
    assert_eq!(stopped.settled(), stopped);
}

#[test]
fn a_running_entry_whose_start_was_moved_back_runs_on() {
    // Mail 8:45-9:00, then Mix from 9:00, moved back to 8:30 by hand.
    let log = run(&TimerLog::new(), start("mail", 2700, For::None));
    let log = run(&log, switch("mix", 3600, For::None));
    let log = run(
        &log,
        TimerAction::Edit {
            id: id("mix"),
            change: EntryChange {
                start: Some(t(1800)),
                ..EntryChange::default()
            },
        },
    );
    assert_eq!(times(&log, "mix"), (1800, None));
    assert_eq!(times(&log, "mail"), (2700, Some(3600)));
    assert_eq!(log.settled(), log);
}

#[test]
fn an_entry_an_older_version_wrote_reads_as_it_did() {
    // Neither `clocked` nor `project`.
    let old = r#"{"id": "a", "start": 1800000000, "end": null, "description": "mix", "for": "todo:mix"}"#;
    let open: Entry = serde_json::from_str(old).unwrap();
    assert_eq!((open.clocked, &open.project), (None, &None));
    let log = TimerLog::from_entries([open.clone()]);
    assert!(log.in_progress(&todo("mix")));
    // Still running, it is a clock like any other.
    let next = run(&TimerLog::new(), start("b", 600, For::None));
    assert_eq!(times(&met(&log, &next), "a"), (0, Some(600)));
    // Ended, nothing says a clock made it, so it is left as it is.
    let ended = TimerLog::from_entries([Entry {
        end: Some(t(3600)),
        ..open
    }]);
    assert_eq!(times(&met(&ended, &next), "a"), (0, Some(3600)));
}

// ── a device whose clock is far off ─────────────────────────────────────

const HOUR: i64 = 3600;

#[test]
fn a_clock_running_behind_never_shortens_time_it_knew_had_ended() {
    let log = run(&TimerLog::new(), start("a", 9 * HOUR, For::None));
    let log = run(&log, stop(t(12 * HOUR)));
    // Two hours slow: its 10:00 is everyone else's 12:00.
    let log = run(&log, start("slow", 10 * HOUR, For::None));
    assert_eq!(times(&log.settled(), "a"), (9 * HOUR, Some(12 * HOUR)));
    assert_eq!(log.running().map(|entry| entry.id), Some(id("slow")));
}

#[test]
fn finishing_on_a_device_that_is_behind_keeps_the_time_already_stopped() {
    let log = run(&TimerLog::new(), start("a", 9 * HOUR, todo("mix")));
    let log = run(&log, stop(t(12 * HOUR)));
    let log = run(&log, finish(todo("mix"), 10 * HOUR));
    assert_eq!(times(&log.settled(), "a"), (9 * HOUR, Some(12 * HOUR)));
}

#[test]
fn a_device_hours_behind_cannot_wipe_the_entry_it_stops() {
    let log = run(&TimerLog::new(), start("a", 9 * HOUR, For::None));
    assert_eq!(refused(&log, stop(t(8 * HOUR))), TimerError::EndsBeforeStart);
    assert_eq!(refused(&log, switch("b", 8 * HOUR, For::None)), TimerError::EndsBeforeStart);
}

#[test]
fn a_clock_that_is_ahead_never_ends_another_one_in_the_future() {
    let phone = run(&TimerLog::new(), start("mix", 9 * HOUR, For::None));
    let laptop = run(&TimerLog::new(), start("email", 13 * HOUR, For::None));
    let laptop = run(&laptop, stop(t(13 * HOUR + 1800)));
    let log = run(&phone.merged_with(&laptop), start("next", 11 * HOUR, For::None));
    assert_eq!(times(&log, "mix"), (9 * HOUR, Some(11 * HOUR)));
}

#[test]
fn finished_and_taken_back_ends_no_clock_that_arrives_later() {
    let laptop = run(&TimerLog::new(), start("e", 9 * HOUR, todo("mix")));
    let phone = run(&TimerLog::new(), finish(todo("mix"), 10 * HOUR));
    let phone = run(&phone, TimerAction::Reopen { on: todo("mix") });
    assert_eq!(times(&phone.merged_with(&laptop).settled(), "e"), (9 * HOUR, None));

    // One that did stop for it stays stopped.
    let stopped = run(&laptop, finish(todo("mix"), 10 * HOUR));
    let stopped = run(&stopped, TimerAction::Reopen { on: todo("mix") });
    assert_eq!(times(&stopped, "e"), (9 * HOUR, Some(10 * HOUR)));
}

#[test]
fn the_project_is_kept_on_the_time_for_that_thing_only() {
    let log = run(&TimerLog::new(), logged("a", 0, 10, todo("mix")));
    let log = run(&log, logged("b", 20, 30, For::None));
    let keep = |on| TimerAction::KeepProject {
        on,
        project: "album".into(),
    };
    let log = run(&run(&log, keep(todo("mix"))), keep(For::None));
    let project = |log: &TimerLog, entry: &str| log.get(&id(entry)).and_then(|entry| entry.project.clone());
    assert_eq!((project(&log, "a"), project(&log, "b")), (Some("album".into()), None));

    let edit = |change| run(&log, TimerAction::Edit { id: id("a"), change });
    let renamed = edit(EntryChange {
        description: Some("the intro".into()),
        ..EntryChange::default()
    });
    assert_eq!(project(&renamed, "a"), Some("album".into()));
    let refiled = edit(EntryChange {
        on: Some(For::None),
        ..EntryChange::default()
    });
    assert_eq!(project(&refiled, "a"), None, "it is for nothing now, so in no project");
}
