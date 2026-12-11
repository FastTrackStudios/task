use alloc::{string::ToString, vec, vec::Vec};

use capture::{Capture, CaptureAction, Source};
use event::Event;
use people::{Creator, Person};
use time::{Duration, FixedZones, When, Zoned};
use timer::{EntryId, TimerAction};
use todo::{Placed, Priority, TodoAction, Waiting};

use super::*;

const TODAY: &str = "2026-10-20";

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn todo(title: &str, due: Option<&str>) -> Todo {
    let mut todo = Todo::new(&title.to_lowercase().replace(' ', "-"), title, Instant(1_700_000_000));
    todo.due = due.map(day);
    todo
}

fn list(todos: impl IntoIterator<Item = Todo>) -> TodoList {
    TodoList::from_todos(todos)
}

/// A clock running on `todo`.
fn working_on(todo: &Todo) -> TimerLog {
    TimerLog::new()
        .apply(&TimerAction::Start {
            id: EntryId("e".into()),
            at: at("2026-10-20T09:00:00Z"),
            description: String::new(),
            on: For::Todo(todo.id.0.clone()),
        })
        .unwrap()
}

fn titles<'a>(todos: &[&'a Todo]) -> Vec<&'a str> {
    todos.iter().map(|todo| todo.title.as_str()).collect()
}

// ── the rule and the order: old Task's due.rs tests ─────────────────────

#[test]
fn today_is_in_progress_or_due_by_today() {
    let today = day(TODAY);
    assert!(is_due_now(&todo("a", Some("2026-10-19")), false, today));
    assert!(is_due_now(&todo("b", Some(TODAY)), false, today));
    assert!(is_due_now(&todo("c", None), true, today), "work in hand");
    assert!(!is_due_now(&todo("d", Some("2026-10-21")), false, today));
    assert!(!is_due_now(&todo("e", None), false, today));
    let mut finished = todo("f", Some("2026-10-01"));
    finished.status = Status::Done;
    assert!(!is_due_now(&finished, false, today));
    // Scheduled is a soft plan: it does not make a to-do due.
    let mut soft = todo("g", None);
    soft.scheduled = Some(day("2026-10-01"));
    assert!(!is_due_now(&soft, false, today));
    // Waiting on someone is not work to do.
    let mut waiting = todo("h", Some("2026-10-01"));
    waiting.status = Status::Waiting;
    assert!(!is_due_now(&waiting, false, today));
}

#[test]
fn the_queue_leads_with_work_in_hand_then_oldest_due() {
    let comping = todo("Comping", None);
    let mut finished = todo("Finished", Some("2026-10-02"));
    finished.status = Status::Done;
    let todos = list([
        todo("Due today", Some(TODAY)),
        todo("Way late", Some("2026-10-01")),
        comping.clone(),
        todo("Tomorrow", Some("2026-10-21")),
        finished,
    ]);
    let q = queue(&todos, &working_on(&comping), day(TODAY));
    assert_eq!(titles(&q), ["Comping", "Way late", "Due today"]);
    assert_eq!(overdue_count(&q, day(TODAY)), 1);
}

#[test]
fn the_queue_breaks_ties_by_priority_then_title_then_id() {
    let mut high = todo("zeta", Some(TODAY));
    high.priority = Priority::High;
    let todos = list([
        todo("beta", Some(TODAY)),
        todo("Alpha", Some(TODAY)),
        high,
        Todo {
            id: todo::TodoId("a-second".into()),
            ..todo("beta", Some(TODAY))
        },
    ]);
    let q = queue(&todos, &TimerLog::new(), day(TODAY));
    assert_eq!(titles(&q), ["zeta", "Alpha", "beta", "beta"]);
    assert_eq!(q[2].id.0, "a-second", "equal rows never swap: by id");
}

#[test]
fn the_project_being_timed_ranks_its_work_first() {
    let working = Todo {
        project: Some(ProjectId("mix".into())),
        ..todo("Running", None)
    };
    let mut same_project = todo("Same project", Some(TODAY));
    same_project.project = Some(ProjectId("mix".into()));
    let todos = list([todo("Older elsewhere", Some("2026-10-01")), same_project, working.clone()]);
    let q = queue(&todos, &working_on(&working), day(TODAY));
    assert_eq!(titles(&q), ["Running", "Same project", "Older elsewhere"]);
}

#[test]
fn overdue_leads_the_rest() {
    let todos = list([
        todo("today", Some(TODAY)),
        todo("late", Some("2026-10-19")),
        todo("later", Some("2026-10-05")),
    ]);
    assert_eq!(titles(&queue(&todos, &TimerLog::new(), day(TODAY))), ["later", "late", "today"]);
}

// ── the sections: old Task's list.rs tests ──────────────────────────────

#[test]
fn today_holds_overdue_due_today_and_in_progress() {
    let today = day("2026-10-06");
    let section = |title: &str, due: Option<&str>, moving: bool, done: bool| {
        let mut item = todo(title, due);
        if done {
            item.status = Status::Done;
        }
        classify(&item, moving, today)
    };
    assert_eq!(section("a", Some("2026-08-27"), false, false), Section::Today);
    assert_eq!(section("b", Some("2026-10-06"), false, false), Section::Today);
    assert_eq!(section("c", None, true, false), Section::Today);
    assert_eq!(section("d", Some("2026-12-01"), true, false), Section::Today);
    assert_eq!(section("e", Some("2026-10-07"), false, false), Section::Upcoming);
    assert_eq!(section("f", None, false, false), Section::Anytime);
    assert_eq!(section("g", Some("2026-08-27"), false, true), Section::Done);
}

#[test]
fn the_oldest_date_leads_and_undated_work_follows() {
    let working = todo("working", None);
    let items = [
        todo("due today", Some("2026-10-06")),
        working.clone(),
        todo("overdue", Some("2026-08-27")),
        todo("undated", None),
    ];
    let mut bucket: Vec<&Todo> = items.iter().collect();
    sort_bucket(&mut bucket, &working_on(&working));
    assert_eq!(titles(&bucket), ["overdue", "due today", "working", "undated"]);
}

#[test]
fn the_overdue_band_holds_only_past_due_work() {
    let today = day("2026-10-06");
    let working = todo("working", None);
    let todos = list([
        todo("overdue", Some("2026-08-27")),
        todo("due today", Some("2026-10-06")),
        working.clone(),
    ]);
    let q = queue(&todos, &working_on(&working), today);
    assert_eq!(q.len(), 3);
    assert_eq!(overdue_count(&q, today), 1);
}

#[test]
fn anytime_groups_by_project_with_the_unfiled_last() {
    let filed = |title: &str, project: Option<&str>| Todo {
        project: project.map(|id| ProjectId(id.into())),
        ..todo(title, None)
    };
    let todos = list([
        filed("loose", None),
        filed("b1", Some("p2")),
        filed("a1", Some("p1")),
        filed("b2", Some("p2")),
    ]);
    let names = vec![
        (ProjectId("p1".into()), "First Single".to_string()),
        (ProjectId("p2".into()), "Track Two".to_string()),
    ];
    let sections = sections(&todos, &TimerLog::new(), day(TODAY), &names);
    let heads: Vec<Option<&str>> = sections.anytime.iter().map(|(head, _)| head.as_deref()).collect();
    assert_eq!(heads, [Some("First Single"), Some("Track Two"), None]);
    assert_eq!(sections.anytime[1].1.len(), 2);
    assert!(sections.today.is_empty() && sections.upcoming.is_empty() && sections.done.is_empty());
}

#[test]
fn every_todo_is_in_exactly_one_section() {
    let mut finished = todo("done", Some("2026-01-01"));
    finished.status = Status::Done;
    let todos = list([
        todo("late", Some("2026-10-01")),
        todo("soon", Some("2026-11-01")),
        todo("someday", None),
        finished,
    ]);
    let s = sections(&todos, &TimerLog::new(), day(TODAY), &[]);
    assert_eq!(
        (
            s.today.len(),
            s.upcoming.len(),
            s.anytime.iter().map(|(_, items)| items.len()).sum::<usize>(),
            s.done.len()
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(Section::Anytime.label(), "Anytime");
}

// ── the badge and Today as one value ────────────────────────────────────

fn capture(name: &str, at: i64) -> Capture {
    Capture::new(name, name, Source::Ui, Instant(at), Creator::nobody())
}

#[test]
fn badge_count_equals_deck_length() {
    let mut captures = capture::CaptureList::new();
    for (name, at) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        captures = captures
            .apply(&CaptureAction::Add {
                capture: capture(name, at),
            })
            .unwrap();
    }
    captures = captures
        .apply(&CaptureAction::Process {
            id: capture::CaptureId("a".into()),
            into: None,
        })
        .unwrap();
    captures = captures
        .apply(&CaptureAction::Later {
            id: capture::CaptureId("b".into()),
            response: capture::Response::Good,
            today: day(TODAY),
        })
        .unwrap();
    let no_todos = TodoList::new();
    let todays = today(
        &no_todos,
        &captures,
        &TimerLog::new(),
        &event::Calendar::new(),
        &Clock {
            today: day(TODAY),
            now: at("2026-10-20T12:00:00Z"),
            zone: Zone::utc(),
            zones: &FixedZones,
        },
    );
    assert_eq!(todays.badge, captures.due_queue(day(TODAY)).len());
    assert_eq!(todays.badge, 2, "c and d; a is processed and b is snoozed");
}

#[test]
fn count_equals_queue_length() {
    let todos = list([todo("a", Some(TODAY)), todo("b", Some("2026-10-01")), todo("c", Some("2026-11-01"))]);
    let todays = today(
        &todos,
        &capture::CaptureList::new(),
        &TimerLog::new(),
        &event::Calendar::new(),
        &Clock {
            today: day(TODAY),
            now: at("2026-10-20T12:00:00Z"),
            zone: Zone::utc(),
            zones: &FixedZones,
        },
    );
    assert_eq!(todays.queue.len(), 2);
    assert_eq!(todays.overdue, 1);
}

#[test]
fn today_projection() {
    let working = todo("Working", None);
    let mut waiting = todo("Waiting on the drummer", Some("2026-10-01"));
    waiting.status = Status::Waiting;
    waiting.waiting = Some(Waiting {
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-10-15"),
    });
    let todos = list([todo("Late", Some("2026-10-10")), todo("Due", Some(TODAY)), working.clone(), waiting]);
    let timers = working_on(&working);
    let captures = capture::CaptureList::from_captures([capture("a", 1), capture("b", 2)]);
    let start = Zoned::utc(at("2026-10-20T18:00:00Z"));
    let calendar = event::Calendar::new()
        .apply(
            &FixedZones,
            &event::EventAction::Add {
                event: Event::new(
                    "gig",
                    "Gig",
                    When::Timed {
                        end: start.plus(Duration::hours(2)),
                        start,
                    },
                ),
            },
        )
        .unwrap()
        .apply(
            &FixedZones,
            &event::EventAction::Add {
                event: Event::new(
                    "tomorrow",
                    "Tomorrow",
                    When::AllDay {
                        first: day("2026-10-21"),
                        days: 1,
                    },
                ),
            },
        )
        .unwrap();
    let clock = Clock {
        today: day(TODAY),
        now: at("2026-10-20T12:00:00Z"),
        zone: Zone::utc(),
        zones: &FixedZones,
    };
    let todays = today(&todos, &captures, &timers, &calendar, &clock);
    assert_eq!(todays.badge, 2, "N captures to process");
    assert_eq!(titles(&todays.queue), ["Working", "Late", "Due"]);
    assert_eq!(todays.overdue, 1);
    assert_eq!(todays.running.map(|entry| entry.id.0), Some("e".to_string()));
    assert_eq!(
        todays.events.iter().map(|shown| shown.event.title.as_str()).collect::<Vec<_>>(),
        ["Gig"],
        "only today's events"
    );
    assert_eq!(todays.waiting.len(), 1);
}

#[test]
fn today_shows_waiting_days() {
    let mut waiting = todo("Waiting on the drummer", None);
    waiting.status = Status::Waiting;
    waiting.waiting = Some(Waiting {
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-10-15"),
    });
    let mut recent = waiting.clone();
    recent.id = todo::TodoId("recent".into());
    recent.waiting = Some(Waiting {
        person: Person::named("Bo").unwrap(),
        asked_on: day("2026-10-19"),
    });
    let todos = list([recent, waiting]);
    let shown = super::waiting(&todos, day(TODAY));
    assert_eq!(
        shown.iter().map(|(_, days)| *days).collect::<Vec<_>>(),
        [5, 1],
        "the longest wait first"
    );
    // The to-do rule is the one in the list.
    let moved = todos
        .apply(&TodoAction::StopWaiting {
            id: todo::TodoId("recent".into()),
        })
        .unwrap();
    assert_eq!(super::waiting(&moved, day(TODAY)).len(), 1);
}

// ── placed in time ──────────────────────────────────────────────────────

fn placed(title: &str, start: &str, minutes: i64) -> Todo {
    Todo {
        placed: Some(Placed {
            start: Zoned::utc(at(start)),
            length: Duration::minutes(minutes),
        }),
        ..todo(title, None)
    }
}

#[test]
fn placed_todo_appears_in_calendar_range() {
    let todos = list([
        placed("Mix", "2026-10-20T10:00:00Z", 60),
        placed("Later", "2026-10-20T15:00:00Z", 30),
        placed("Tomorrow", "2026-10-21T10:00:00Z", 60),
        todo("Unplaced", None),
    ]);
    let window = day_window(day(TODAY), &Zone::utc(), &FixedZones);
    let shown = placed_in(
        &todos,
        &Interval {
            start: window.from,
            end: window.to,
        },
    );
    assert_eq!(titles(&shown), ["Mix", "Later"]);
    let narrow = Interval {
        start: at("2026-10-20T10:30:00Z"),
        end: at("2026-10-20T11:00:00Z"),
    };
    assert_eq!(titles(&placed_in(&todos, &narrow)), ["Mix"]);
    let edge = Interval {
        start: at("2026-10-20T11:00:00Z"),
        end: at("2026-10-20T12:00:00Z"),
    };
    assert!(placed_in(&todos, &edge).is_empty(), "back to back shares an edge, not time");
}

// ── the suggestion ──────────────────────────────────────────────────────

#[test]
fn the_slot_walks_its_order_and_skips_what_was_set_aside() {
    let today = day("2026-10-12");
    let now = at("2026-10-12T10:00:00Z");
    let planned = placed("Comp lead vocals", "2026-10-12T09:30:00Z", 120);
    let moving = todo("Bounce stems", None);
    let older = todo("Mix revisions", Some("2026-09-24"));
    let late = todo("Master review", Some("2026-09-29"));
    let due = todo("Send stems", Some("2026-10-12"));
    let todos = list([planned, moving.clone(), older, late, due]);
    // Time was tracked on "Bounce stems" earlier, and no clock runs now.
    let timers = TimerLog::new()
        .apply(&TimerAction::Log {
            id: EntryId("old".into()),
            start: at("2026-10-11T08:00:00Z"),
            end: at("2026-10-11T09:00:00Z"),
            description: String::new(),
            on: For::Todo(moving.id.0.clone()),
        })
        .unwrap();
    let mut declined: Vec<String> = Vec::new();
    let next = |declined: &mut Vec<String>| {
        let suggestion = suggest(&todos, &timers, 3, today, now, declined);
        if let Some(suggestion) = &suggestion {
            declined.push(suggestion.key());
        }
        suggestion.map(|suggestion| (suggestion.key(), suggestion.todo().map(|todo| todo.title.clone())))
    };
    assert_eq!(
        next(&mut declined).unwrap().1.as_deref(),
        Some("Comp lead vocals"),
        "the calendar's plan comes first"
    );
    assert_eq!(next(&mut declined).unwrap().1.as_deref(), Some("Bounce stems"), "then work in hand");
    assert_eq!(
        next(&mut declined).unwrap().1.as_deref(),
        Some("Mix revisions"),
        "oldest late first"
    );
    assert_eq!(next(&mut declined).unwrap().1.as_deref(), Some("Master review"));
    assert_eq!(next(&mut declined).unwrap().0, "process");
    assert_eq!(next(&mut declined).unwrap().1.as_deref(), Some("Send stems"));
    assert_eq!(next(&mut declined), None);
}

#[test]
fn what_is_already_running_is_not_suggested_again() {
    let planned = placed("Comp lead vocals", "2026-10-12T09:30:00Z", 120);
    let todos = list([planned.clone()]);
    let timers = working_on(&planned);
    assert_eq!(
        suggest(&todos, &timers, 0, day("2026-10-12"), at("2026-10-12T10:00:00Z"), &[]),
        None
    );
}

#[test]
fn declined_keys_hide_for_the_day() {
    let todos = list([todo("Send stems", Some("2026-10-12"))]);
    let now = at("2026-10-12T10:00:00Z");
    let first = suggest(&todos, &TimerLog::new(), 0, day("2026-10-12"), now, &[]).unwrap();
    assert_eq!(first.key(), "today:send-stems");
    assert_eq!(suggest(&todos, &TimerLog::new(), 0, day("2026-10-12"), now, &[first.key()]), None);
    // A different suggestion is not hidden by it.
    assert_eq!(
        suggest(&todos, &TimerLog::new(), 2, day("2026-10-12"), now, &[first.key()]).map(|s| s.key()),
        Some("process".to_string())
    );
}

#[test]
fn the_card_words_each_kind() {
    let late = todo("Mix", Some("2026-09-24"));
    assert_eq!(Suggestion::Overdue(&late).card().eyebrow, "Overdue · since Sep 24");
    assert_eq!(Suggestion::Overdue(&late).card().action, "Done");
    assert_eq!(Suggestion::Process(1).card().title, "Process 1 capture");
    assert_eq!(Suggestion::Process(3).card().title, "Process 3 captures");
    assert_eq!(Suggestion::Process(3).card().action, "Process");
    let card = Suggestion::Continue(&late).card();
    assert_eq!(card.why, "In progress · Pick up where you left off");
    assert_eq!(Suggestion::DueToday(&late).card().why, "Due today");
}
