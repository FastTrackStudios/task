use people::Creator;

use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};

use capture::{Capture, CaptureAction, CaptureList, Response, Source};
use event::{Event, EventId, Shown as Laid};
use time::{Date, Duration, Instant, When, Zoned};
use timer::{For, TimerAction, TimerLog};

use super::*;

fn at(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn reminder(id: &str, due: i64) -> Reminder {
    Reminder {
        id: ReminderId(id.into()),
        about: About::Capture { capture: "c".into() },
        title: "words".into(),
        due: at(due),
        raised: at(due + 5),
        seen: None,
    }
}

fn raise(id: &str, due: i64) -> ReminderAction {
    ReminderAction::Raise {
        reminder: reminder(id, due),
    }
}

#[test]
fn raising_twice_leaves_the_first_and_a_dismissed_one_stays_dismissed() {
    let list = ReminderList::new().apply(&raise("a", 10)).expect("raised");
    let list = list
        .apply(&ReminderAction::Dismiss {
            id: ReminderId("a".into()),
            at: at(50),
        })
        .expect("dismissed");
    let again = list.apply(&raise("a", 10)).expect("raised again");
    assert_eq!(again, list, "nothing changed");
    assert_eq!(again.get(&ReminderId("a".into())).and_then(|reminder| reminder.seen), Some(at(50)));
    assert!(again.unseen().is_empty());
}

#[test]
fn a_dismissal_keeps_the_first_time_and_needs_a_reminder() {
    let list = ReminderList::new().apply(&raise("a", 10)).expect("raised");
    let dismiss = |at_seconds| ReminderAction::Dismiss {
        id: ReminderId("a".into()),
        at: at(at_seconds),
    };
    let once = list.apply(&dismiss(20)).expect("dismissed");
    let twice = once.apply(&dismiss(90)).expect("dismissed again");
    assert_eq!(once, twice);
    assert_eq!(
        ReminderList::new().apply(&dismiss(1)),
        Err(ReminderError::NoSuchReminder {
            id: ReminderId("a".into())
        })
    );
}

#[test]
fn a_reminder_needs_an_id_and_is_raised_unseen() {
    assert_eq!(ReminderList::new().apply(&raise("", 1)), Err(ReminderError::NoId));
    let mut seen = reminder("a", 1);
    seen.seen = Some(at(2));
    assert_eq!(
        ReminderList::new().apply(&ReminderAction::Raise { reminder: seen }),
        Err(ReminderError::RaisedSeen {
            id: ReminderId("a".into())
        })
    );
}

#[test]
fn pruning_forgets_old_dismissed_reminders_and_never_an_unseen_one() {
    let mut list = ReminderList::new();
    for (id, due) in [("old", 1), ("new", 100), ("never", 2)] {
        list = list.apply(&raise(id, due)).expect("raised");
    }
    for (id, when) in [("old", 10), ("new", 200)] {
        list = list
            .apply(&ReminderAction::Dismiss {
                id: ReminderId(id.into()),
                at: at(when),
            })
            .expect("dismissed");
    }
    let pruned = list.apply(&ReminderAction::Prune { before: at(100) }).expect("pruned");
    let ids: Vec<&str> = pruned.iter().map(|reminder| reminder.id.0.as_str()).collect();
    assert_eq!(ids, ["never", "new"]);
}

#[test]
fn the_unseen_come_latest_due_first() {
    let mut list = ReminderList::new();
    for (id, due) in [("a", 10), ("b", 30), ("c", 20)] {
        list = list.apply(&raise(id, due)).expect("raised");
    }
    let ids: Vec<&str> = list.unseen().iter().map(|reminder| reminder.id.0.as_str()).collect();
    assert_eq!(ids, ["b", "c", "a"]);
}

fn creator() -> Creator {
    Creator::new("user:ana", "Ana")
}

fn captures(later: Option<&str>) -> CaptureList {
    let mut capture = Capture::new("c1", "call the venue\nabout the 29th", Source::Ui, at(0), creator());
    let list = CaptureList::new()
        .apply(&CaptureAction::Add { capture: capture.clone() })
        .expect("added");
    let Some(later) = later else { return list };
    capture.resurface_on = Some(day(later));
    CaptureList::from_captures([capture])
}

fn shown(id: &str, title: &str, start: i64, length: i64) -> Laid {
    let zoned = Zoned::utc(at(start));
    let when = When::Timed {
        end: zoned.plus(Duration::seconds(length)),
        start: zoned,
    };
    Laid {
        id: EventId(id.into()),
        series: None,
        occurrence: None,
        generated: false,
        event: Event::new(id, title, when),
    }
}

struct World {
    captures: CaptureList,
    upcoming: Vec<Laid>,
    timers: TimerLog,
}

impl World {
    fn empty() -> World {
        World {
            captures: CaptureList::new(),
            upcoming: Vec::new(),
            timers: TimerLog::new(),
        }
    }

    fn due_at(&self, now: i64, today: &str) -> Vec<Reminder> {
        let inputs = Inputs {
            now: at(now),
            today: day(today),
            today_start: at(now - 3600),
            captures: &self.captures,
            upcoming: &self.upcoming,
            timers: &self.timers,
        };
        due(&inputs, &Rules::default())
    }
}

#[test]
fn a_later_capture_is_due_on_its_day_and_not_before() {
    let world = World {
        captures: captures(Some("2026-12-14")),
        ..World::empty()
    };
    assert!(world.due_at(0, "2026-12-13").is_empty(), "the day has not come");
    let on_the_day = world.due_at(0, "2026-12-14");
    assert_eq!(on_the_day.len(), 1);
    assert_eq!(on_the_day[0].id.0, "capture:c1:2026-12-14");
    assert_eq!(on_the_day[0].title, "call the venue", "its first line");
    assert_eq!(on_the_day[0].about, About::Capture { capture: "c1".into() });
    assert_eq!(world.due_at(0, "2026-12-16").len(), 1, "a peer that was off still raises it, once");
}

#[test]
fn a_capture_that_was_not_put_off_or_is_processed_is_not_due() {
    let world = World {
        captures: captures(None),
        ..World::empty()
    };
    assert!(world.due_at(0, "2026-12-14").is_empty());
    let mut processed = captures(Some("2026-12-14"));
    processed = processed
        .apply(&CaptureAction::Process {
            id: capture::CaptureId("c1".into()),
            into: None,
        })
        .expect("processed");
    let world = World {
        captures: processed,
        ..World::empty()
    };
    assert!(world.due_at(0, "2026-12-14").is_empty());
}

#[test]
fn snoozing_again_makes_a_new_reminder_for_the_new_day() {
    let first = World {
        captures: captures(Some("2026-12-14")),
        ..World::empty()
    };
    let snoozed = first
        .captures
        .apply(&CaptureAction::Later {
            id: capture::CaptureId("c1".into()),
            response: Response::Good,
            today: day("2026-12-14"),
        })
        .expect("snoozed");
    let next_day = snoozed
        .get(&capture::CaptureId("c1".into()))
        .and_then(|capture| capture.resurface_on)
        .expect("a new day");
    let second = World {
        captures: snoozed,
        ..World::empty()
    };
    assert!(second.due_at(0, "2026-12-14").is_empty());
    let id = second.due_at(0, &next_day.to_string());
    assert_eq!(id.len(), 1);
    assert_ne!(id[0].id, first.due_at(0, "2026-12-14")[0].id, "a new day is a new reminder");
}

#[test]
fn an_event_is_due_from_ten_minutes_before_until_a_quarter_hour_after_it_starts() {
    let world = World {
        upcoming: vec![shown("band", "Band practice", 1_000, 7_200)],
        ..World::empty()
    };
    assert!(world.due_at(1_000 - 601, "2026-12-14").is_empty(), "too early");
    let early = world.due_at(1_000 - 600, "2026-12-14");
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].due, at(1_000), "due when it starts");
    assert_eq!(
        early[0].about,
        About::Event {
            event: "band".into(),
            starts: at(1_000)
        }
    );
    assert_eq!(world.due_at(1_000 + 900, "2026-12-14").len(), 1);
    assert!(
        world.due_at(1_000 + 901, "2026-12-14").is_empty(),
        "too late: not last week's meeting"
    );
}

#[test]
fn an_all_day_event_and_a_removed_one_are_not_reminded() {
    let mut all_day = shown("holiday", "Holiday", 1_000, 1);
    all_day.event.when = When::all_day(day("2026-12-14"));
    let mut removed = shown("gone", "Gone", 1_000, 60);
    removed.event.tombstone = Some(at(0));
    let world = World {
        upcoming: vec![all_day, removed],
        ..World::empty()
    };
    assert!(world.due_at(1_000, "2026-12-14").is_empty());
}

#[test]
fn a_timer_left_running_is_due_at_the_limit_and_again_at_each_multiple() {
    let timers = TimerLog::new()
        .apply(&TimerAction::Start {
            id: timer::EntryId("e1".into()),
            at: at(0),
            description: "Mixing".into(),
            on: For::None,
        })
        .expect("started");
    let world = World { timers, ..World::empty() };
    let hours = |count: i64| count * 3600;
    assert!(world.due_at(hours(8) - 1, "2026-12-14").is_empty());
    let first = world.due_at(hours(8), "2026-12-14");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id.0, "timer:e1:1");
    assert_eq!(first[0].title, "Mixing");
    assert_eq!(first[0].due, at(hours(8)));
    assert_eq!(
        world.due_at(hours(15), "2026-12-14")[0].id.0,
        "timer:e1:1",
        "the same reminder until the next multiple"
    );
    assert_eq!(world.due_at(hours(16), "2026-12-14")[0].id.0, "timer:e1:2");
}

#[test]
fn a_stopped_timer_is_not_due() {
    let timers = TimerLog::new()
        .apply(&TimerAction::Start {
            id: timer::EntryId("e1".into()),
            at: at(0),
            description: String::new(),
            on: For::None,
        })
        .and_then(|log| {
            log.apply(&TimerAction::Stop {
                at: at(100),
                id: None,
                on: None,
            })
        })
        .expect("started and stopped");
    let world = World { timers, ..World::empty() };
    assert!(world.due_at(100 * 3600, "2026-12-14").is_empty());
}

#[test]
fn the_window_is_where_the_rules_look() {
    let rules = Rules::default();
    assert_eq!(window(at(1_000), &rules), (at(1_000 - 900), at(1_000 + 601)));
}

#[test]
fn an_action_is_json_a_front_end_can_send() {
    let action = raise("a", 5);
    let json = serde_json::to_string(&action).expect("json");
    assert_eq!(serde_json::from_str::<ReminderAction>(&json).expect("back"), action);
    assert!(json.contains("\"action\":\"raise\""));
}
