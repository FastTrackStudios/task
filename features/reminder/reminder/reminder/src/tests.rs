use people::Creator;

use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use capture::{Capture, CaptureAction, CaptureList, Response, Source};
use event::{Event, EventId, Shown as Laid};
use time::{Date, Duration, FixedZones, Instant, Offset, When, Zone, Zoned};
use timer::{For, TimerAction, TimerLog};
use todo::{Placed, Todo, TodoAction, TodoId, TodoList};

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
    let prune = |keep: &[&str]| ReminderAction::Prune {
        before: at(100),
        keep: keep.iter().map(|id| ReminderId((*id).into())).collect::<BTreeSet<_>>(),
    };
    assert_eq!(list.apply(&prune(&["old"])).expect("pruned"), list, "one still due is kept");
    let pruned = list.apply(&prune(&[])).expect("pruned");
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
    todos: TodoList,
    upcoming: Vec<Laid>,
    timers: TimerLog,
}

impl World {
    fn empty() -> World {
        World {
            captures: CaptureList::new(),
            todos: TodoList::new(),
            upcoming: Vec::new(),
            timers: TimerLog::new(),
        }
    }

    fn inputs(&self, now: i64, today: &str) -> Inputs<'_> {
        Inputs {
            now: at(now),
            today: day(today),
            today_start: at(now - 3600),
            captures: &self.captures,
            todos: &self.todos,
            upcoming: &self.upcoming,
            timers: &self.timers,
        }
    }

    fn due_at(&self, now: i64, today: &str) -> Vec<Reminder> {
        due(&self.inputs(now, today), &Rules::default())
    }

    /// The titles a person is shown, with `list` written down.
    fn shown_at(&self, list: &ReminderList, now: i64) -> Vec<String> {
        standing(list, &self.inputs(now, "2026-12-14"), &Rules::default())
            .into_iter()
            .map(|reminder| reminder.title)
            .collect()
    }

    /// `list` after a peer has looked.
    fn kept_at(&self, list: &ReminderList, now: i64) -> ReminderList {
        upkeep(list, &self.inputs(now, "2026-12-14"), &Rules::default())
            .iter()
            .fold(list.clone(), |list, action| list.apply(action).expect("the rule allows it"))
    }
}

fn placed(id: &str, title: &str, start: i64) -> TodoList {
    let mut todo = Todo::new(id, title, at(0));
    todo.placed = Some(Placed {
        start: Zoned::utc(at(start)),
        length: Duration::minutes(30),
    });
    TodoList::from_todos([todo])
}

fn running_since(start: i64, description: &str, on: For) -> TimerLog {
    TimerLog::new()
        .apply(&TimerAction::Start {
            id: timer::EntryId("e1".into()),
            at: at(start),
            description: description.into(),
            on,
        })
        .expect("started")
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
    let id = |due: i64| format!("timer:e1:{}", at(due).0);
    assert_eq!(first[0].id.0, id(hours(8)));
    assert_eq!(first[0].title, "Mixing");
    assert_eq!(first[0].due, at(hours(8)));
    assert_eq!(
        world.due_at(hours(15), "2026-12-14")[0].id.0,
        id(hours(8)),
        "the same reminder until the next multiple"
    );
    assert_eq!(world.due_at(hours(16), "2026-12-14")[0].id.0, id(hours(16)));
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
fn the_window_is_where_the_rules_look_and_reaches_what_is_written() {
    let rules = Rules::default();
    let none = ReminderList::new();
    assert_eq!(window(at(1_000), &rules, &none), (at(1_000 - 900), at(1_000 + 601)));
    // A peer told to raise an hour ahead wrote this one.
    let written = ReminderList::from_reminders([Reminder {
        about: About::Event {
            event: "band".into(),
            starts: at(4_600),
        },
        ..reminder("event:band", 4_600)
    }]);
    assert_eq!(window(at(1_000), &rules, &written), (at(1_000 - 900), at(4_601)));
}

#[test]
fn a_to_do_placed_in_the_calendar_reminds_like_an_event_until_it_is_finished() {
    let mut world = World {
        todos: placed("t1", "Call the bank", 1_000),
        ..World::empty()
    };
    assert!(world.due_at(1_000 - 601, "2026-12-14").is_empty(), "too early");
    let due = world.due_at(1_000 - 600, "2026-12-14");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].title, "Call the bank");
    assert_eq!(
        due[0].about,
        About::Todo {
            todo: "t1".into(),
            starts: at(1_000)
        }
    );
    assert!(world.due_at(1_000 + 901, "2026-12-14").is_empty(), "too late");

    world.todos = world
        .todos
        .apply(&TodoAction::Complete {
            id: TodoId("t1".into()),
            on: day("2026-12-14"),
        })
        .expect("completed");
    assert!(world.due_at(1_000, "2026-12-14").is_empty(), "it is done");
}

#[test]
fn a_reminder_shows_with_no_peer_and_is_one_with_a_peer() {
    let world = World {
        upcoming: vec![shown("band", "Band practice", 1_000, 7_200)],
        ..World::empty()
    };
    let nothing_written = ReminderList::new();
    assert_eq!(world.shown_at(&nothing_written, 500), ["Band practice"]);
    let written = world.kept_at(&nothing_written, 450);
    assert_eq!(written.len(), 1);
    assert_eq!(world.shown_at(&written, 500), ["Band practice"]);
}

#[test]
fn dismissed_on_a_device_before_any_peer_raised_it_it_is_gone_on_every_device() {
    let world = World {
        upcoming: vec![shown("band", "Band practice", 1_000, 7_200)],
        ..World::empty()
    };
    let here = standing(&ReminderList::new(), &world.inputs(500, "2026-12-14"), &Rules::default());
    let list = ReminderList::new()
        .apply(&ReminderAction::DismissShown {
            reminder: here[0].clone(),
            at: at(510),
        })
        .expect("dismissed");
    assert!(world.shown_at(&list, 520).is_empty());
    let list = world.kept_at(&list, 530);
    assert_eq!(list.len(), 1, "the peer raises nothing over it");
    assert!(list.unseen().is_empty() && world.shown_at(&list, 540).is_empty());
}

#[test]
fn a_meeting_moved_or_deleted_after_it_was_raised_is_not_reminded_at_the_old_time() {
    let mut world = World {
        upcoming: vec![shown("dentist", "Dentist", 1_000, 1_800)],
        ..World::empty()
    };
    let list = world.kept_at(&ReminderList::new(), 500);
    assert_eq!(world.shown_at(&list, 510), ["Dentist"]);

    world.upcoming = vec![shown("dentist", "Dentist", 20_000, 1_800)];
    assert!(world.shown_at(&list, 520).is_empty(), "gone at once, before any peer looks");
    let list = world.kept_at(&list, 530);
    let list = world.kept_at(&list, 19_500);
    assert_eq!(world.shown_at(&list, 19_510), ["Dentist"], "it comes at the new time");

    world.upcoming.clear();
    assert!(world.shown_at(&list, 19_520).is_empty());
    assert!(world.kept_at(&list, 20_001 + 86_400).is_empty(), "both are forgotten a day later");
}

#[test]
fn processing_the_capture_or_stopping_the_timer_takes_the_reminder_back() {
    let mut world = World {
        captures: captures(Some("2026-12-14")),
        timers: running_since(0, "Mixing", For::None),
        ..World::empty()
    };
    let now = 9 * 3600;
    let list = world.kept_at(&ReminderList::new(), now);
    assert_eq!(world.shown_at(&list, now).len(), 2);

    world.captures = world
        .captures
        .apply(&CaptureAction::Process {
            id: capture::CaptureId("c1".into()),
            into: None,
        })
        .expect("processed");
    assert_eq!(world.shown_at(&list, now + 1), ["Mixing"]);
    world.timers = world
        .timers
        .apply(&TimerAction::Stop {
            at: at(now + 5),
            id: None,
            on: None,
        })
        .expect("stopped");
    assert!(world.shown_at(&list, now + 10).is_empty());
    assert!(world.kept_at(&list, now + 30).is_empty());
}

#[test]
fn a_timer_left_running_twice_over_is_one_reminder_and_dismissing_it_dismisses_the_first() {
    let world = World {
        timers: running_since(0, "Mixing", For::None),
        ..World::empty()
    };
    let list = world.kept_at(&ReminderList::new(), 8 * 3600);
    let list = world.kept_at(&list, 16 * 3600);
    assert_eq!(list.len(), 2, "both are written");
    assert_eq!(world.shown_at(&list, 16 * 3600), ["Mixing"], "one is shown");
    let list = list
        .apply(&ReminderAction::Dismiss {
            id: ReminderId(format!("timer:e1:{}", at(16 * 3600).0)),
            at: at(16 * 3600 + 5),
        })
        .expect("dismissed");
    assert!(
        world.shown_at(&list, 16 * 3600 + 10).is_empty(),
        "the eight hour one doesn't come up behind it"
    );
}

#[test]
fn a_timer_with_no_words_is_called_after_the_to_do_it_is_for() {
    let world = World {
        timers: running_since(0, "", For::Todo("t1".into())),
        todos: placed("t1", "Restring the guitar", 900_000),
        ..World::empty()
    };
    assert_eq!(world.shown_at(&ReminderList::new(), 8 * 3600), ["Restring the guitar"]);
}

#[test]
fn a_capture_dismissed_and_left_in_the_inbox_is_not_raised_again_a_month_later() {
    let world = World {
        captures: captures(Some("2026-12-14")),
        ..World::empty()
    };
    let list = world.kept_at(&ReminderList::new(), 0);
    let mut list = list
        .apply(&ReminderAction::Dismiss {
            id: ReminderId("capture:c1:2026-12-14".into()),
            at: at(60),
        })
        .expect("dismissed");
    for later in 0..100 {
        let now = 31 * 86_400 + later * 30;
        assert!(world.shown_at(&list, now).is_empty());
        let next = world.kept_at(&list, now);
        assert_eq!(next, list, "nothing is written, however often the clock looks");
        list = next;
    }
    // Processed at last, its dismissal is forgotten too.
    let processed = World::empty();
    assert!(processed.kept_at(&list, 32 * 86_400).is_empty());
}

#[test]
fn a_meeting_nobody_dismissed_stops_showing_soon_after_it_began_and_is_forgotten_the_next_day() {
    let world = World {
        upcoming: vec![shown("band", "Band practice", 1_000, 7_200)],
        ..World::empty()
    };
    let list = world.kept_at(&ReminderList::new(), 500);
    assert!(world.shown_at(&list, 1_000 + 901).is_empty(), "a quarter hour in");
    // The calendar is not asked that far back any more.
    let later = World::empty();
    assert_eq!(later.kept_at(&list, 1_000 + 3 * 3600), list, "left as it is for now");
    assert!(later.kept_at(&list, 1_001 + 86_400).is_empty());
}

#[test]
fn a_peer_told_to_raise_earlier_is_believed_by_a_device_that_is_not() {
    let world = World {
        upcoming: vec![shown("flight", "Flight", 7_200, 7_200)],
        ..World::empty()
    };
    let two_hours = Rules {
        event_lead: Duration::hours(2),
        ..Rules::default()
    };
    let raised = upkeep(&ReminderList::new(), &world.inputs(10, "2026-12-14"), &two_hours);
    assert_eq!(raised.len(), 1);
    let list = ReminderList::new().apply(&raised[0]).expect("raised");
    assert_eq!(world.shown_at(&list, 20), ["Flight"]);
}

#[test]
fn a_reminder_reads_as_a_sentence() {
    let about = |about: About, title: &str| Reminder {
        about,
        title: title.into(),
        ..reminder("a", 0)
    };
    let band = about(
        About::Event {
            event: "band".into(),
            starts: at(600),
        },
        "Band practice",
    );
    for (now, words) in [
        (0, "Band practice starts in 10 minutes"),
        (541, "Band practice starts in 1 minute"),
        (600, "Band practice starts now"),
        (659, "Band practice starts now"),
        (780, "Band practice started 3 minutes ago"),
        (600 - 3 * 3600, "Band practice starts in 3 hours"),
        (600 - 9_000, "Band practice starts in 2 hours 30 minutes"),
    ] {
        assert_eq!(band.words(at(now)), words);
    }
    let bank = About::Todo {
        todo: "t1".into(),
        starts: at(300),
    };
    assert_eq!(
        about(bank.clone(), "Call the bank").words(at(0)),
        "Call the bank starts in 5 minutes"
    );
    assert_eq!(about(bank, " ").words(at(0)), "A to-do starts in 5 minutes");
    let capture = About::Capture { capture: "c1".into() };
    assert_eq!(about(capture, "call the venue").words(at(0)), "Back in the inbox: call the venue");
    let timer = About::Timer { entry: "e1".into() };
    assert_eq!(about(timer.clone(), "Mixing").words(at(0)), "Mixing is still running");
    assert_eq!(about(timer, "A timer is still running").words(at(0)), "A timer is still running");
}

#[test]
fn the_day_is_the_persons_and_began_at_their_midnight() {
    // 1_800_000_000 is 2027-01-15T08:00:00Z.
    let five_behind = Zone::fixed(Offset::hours_minutes(-5, 0));
    let (today, began) = day_of(at(-5 * 3600), &five_behind, &FixedZones).expect("a zone it knows");
    assert_eq!(today, day("2027-01-14"));
    assert_eq!(began, at(-27 * 3600));
    assert_eq!(day_of(at(0), &Zone::new("Mars/Olympus"), &FixedZones), None);
}

#[test]
fn an_action_is_json_a_front_end_can_send() {
    let action = raise("a", 5);
    let json = serde_json::to_string(&action).expect("json");
    assert_eq!(serde_json::from_str::<ReminderAction>(&json).expect("back"), action);
    assert!(json.contains("\"action\":\"raise\""));
    // What was sent before `keep` was there still reads.
    let old = serde_json::from_str::<ReminderAction>(r#"{"action":"prune","before":5}"#).expect("an old prune");
    assert_eq!(
        old,
        ReminderAction::Prune {
            before: Instant(5),
            keep: BTreeSet::new()
        }
    );
}

#[test]
fn a_moved_meetings_reminder_stays_written_so_a_dismissal_elsewhere_is_not_lost() {
    let mut world = World {
        upcoming: vec![shown("band", "Band practice", 1_000, 7_200)],
        ..World::empty()
    };
    let list = world.kept_at(&ReminderList::new(), 500);
    world.upcoming = vec![shown("band", "Band practice", 4_600, 7_200)];
    assert!(world.shown_at(&list, 560).is_empty(), "not shown");
    assert_eq!(world.kept_at(&list, 560), list, "and not deleted yet");
}

#[test]
fn a_peer_told_a_short_lead_leaves_alone_what_another_raised_ten_days_ahead() {
    let far = Rules {
        event_lead: Duration::days(10),
        ..Rules::default()
    };
    let world = World {
        upcoming: vec![shown("flight", "Flight", 9 * 86_400, 7_200)],
        ..World::empty()
    };
    let raised = upkeep(&ReminderList::new(), &world.inputs(0, "2026-12-14"), &far);
    let list = ReminderList::new().apply(&raised[0]).expect("raised");
    // The other peer looks seven days ahead: its calendar's answer doesn't hold the flight.
    assert_eq!(World::empty().kept_at(&list, 15), list);
}

#[test]
fn a_peer_told_a_long_grace_raises_nothing_another_would_take_back() {
    let three_days = Rules {
        event_grace: Duration::days(3),
        ..Rules::default()
    };
    let world = World {
        upcoming: vec![shown("band", "Band practice", 0, 7_200)],
        ..World::empty()
    };
    let raised_after = |hours: i64| upkeep(&ReminderList::new(), &world.inputs(hours * 3600, "2026-12-14"), &three_days).len();
    assert_eq!((raised_after(23), raised_after(25)), (1, 0));
}

#[test]
fn a_timer_dismissed_at_a_peers_four_hours_is_still_reminded_at_this_devices_eight() {
    let world = World {
        timers: running_since(0, "Mixing", For::None),
        ..World::empty()
    };
    let four = Rules {
        timer_limit: Duration::hours(4),
        ..Rules::default()
    };
    let raised = upkeep(&ReminderList::new(), &world.inputs(4 * 3600, "2026-12-14"), &four);
    let list = ReminderList::new().apply(&raised[0]).expect("raised");
    let id = list.iter().next().expect("one").id.clone();
    let list = list
        .apply(&ReminderAction::Dismiss { id, at: at(4 * 3600 + 60) })
        .expect("dismissed");
    assert!(world.shown_at(&list, 7 * 3600).is_empty());
    assert_eq!(world.shown_at(&list, 8 * 3600), ["Mixing"]);
}

#[test]
fn a_timer_dismissed_under_its_old_name_does_not_come_up_under_the_new_one() {
    let world = World {
        timers: running_since(0, "Mixing", For::None),
        ..World::empty()
    };
    let list = ReminderList::from_reminders([Reminder {
        id: ReminderId("timer:e1:1".into()),
        about: About::Timer { entry: "e1".into() },
        due: at(8 * 3600),
        seen: Some(at(8 * 3600 + 60)),
        ..reminder("timer", 0)
    }]);
    assert!(world.shown_at(&list, 9 * 3600).is_empty());
    assert_eq!(world.shown_at(&list, 16 * 3600), ["Mixing"]);
}

#[test]
fn a_capture_raised_where_its_day_has_come_waits_where_it_has_not() {
    let world = World {
        captures: captures(Some("2026-12-15")),
        ..World::empty()
    };
    let raised = upkeep(&ReminderList::new(), &world.inputs(0, "2026-12-15"), &Rules::default());
    let list = ReminderList::new().apply(&raised[0]).expect("raised");
    let shown_on = |today: &str| standing(&list, &world.inputs(10, today), &Rules::default()).len();
    assert_eq!((shown_on("2026-12-14"), shown_on("2026-12-15")), (0, 1));
}
