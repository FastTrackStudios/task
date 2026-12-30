//! The services built, and two devices of them on one fake Drive node: what
//! one does shows up on the other, for every kind of document.

use app_items::AppItems;
use capture::{Capture, CaptureAction, Captures, Source};
use drive_documents::{
    DriveDocuments,
    fake::{FakeNode, settle},
};
use event::{Event, EventAction, Events};
use futures_util::{FutureExt, StreamExt};
use people::Creator;
use project::{App, ProjectAction, ProjectId, Projects};
use reminder::{About, Reminder, ReminderAction, ReminderId, Reminders};
use time::{Date, Instant};
use timer::{EntryId, For, TimerAction, Timers};
use todo::{Todo, TodoAction, TodoId, Todos};

use super::*;

mod copies;

struct Device {
    drive: DriveDocuments,
    services: Services,
}

fn device(node: &FakeNode, org: &str, now: fn() -> Instant) -> Device {
    let (_, transport) = node.device();
    let drive = DriveDocuments::connect_via(org, transport, None);
    let services = build_with_clock(Arc::new(drive.clone()), FixedZones, now);
    Device { drive, services }
}

/// One folder for every test's copies, as the client's is process-wide; each
/// test uses an org or a server of its own.
fn keep_copies() {
    let dir = std::env::temp_dir().join(format!("task-assembly-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp folder can be made");
    drive_documents::keep_copies_in(&dir);
}

fn two_devices(org: &str) -> (FakeNode, Device, Device) {
    keep_copies();
    let node = FakeNode::new();
    let phone = device(&node, org, at_half_past);
    let laptop = device(&node, org, at_half_past);
    (node, phone, laptop)
}

fn settle_both(node: &FakeNode, a: &Device, b: &Device) {
    settle(node, &[&a.drive, &b.drive]);
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

todo_conformance::suite!(|| StopsClock {
    todos: TodoDocument::new(Document::local()),
    timers: Arc::new(TimerDocument::new(Document::local())),
    now: at_half_past,
});

/// What the devices' own clocks say: half an hour after `at(0)`.
fn at_half_past() -> Instant {
    at(1800)
}

#[test]
fn every_kind_of_document_reaches_the_other_device() {
    let (node, phone, laptop) = two_devices("kinds");
    settle_both(&node, &phone, &laptop);
    assert!(phone.drive.online() && laptop.drive.online());

    phone
        .services
        .captures
        .execute(CaptureAction::Add {
            capture: Capture::new("c1", "buy strings", Source::Ui, at(0), Creator::new("user:1", "Ana")),
        })
        .expect("added");
    phone
        .services
        .todos
        .execute(TodoAction::Add {
            todo: Todo::new("t1", "Restring the guitar", at(0)),
        })
        .expect("added");
    phone
        .services
        .timers
        .execute(TimerAction::Start {
            id: EntryId("e1".into()),
            at: at(10),
            description: "Restring".into(),
            on: For::Todo("t1".into()),
        })
        .expect("started");
    phone
        .services
        .projects
        .execute(
            App::Task,
            ProjectAction::Create {
                id: ProjectId("p1".into()),
                name: "Album".into(),
                kind: String::new(),
                created: 1_800_000_000,
            },
        )
        .expect("created");
    settle_both(&node, &phone, &laptop);

    assert_eq!(laptop.services.captures.list().len(), 1);
    assert!(laptop.services.todos.get(TodoId("t1".into())).is_some());
    assert!(laptop.services.timers.log().running().is_some());
    assert_eq!(
        laptop.services.projects.get(ProjectId("p1".into())).expect("the project").core.name,
        "Album"
    );
}

#[test]
fn an_event_added_on_one_device_is_in_the_other_devices_range() {
    let (node, phone, laptop) = two_devices("calendar");
    settle_both(&node, &phone, &laptop);
    let start = time::Zoned::utc(at(100_000));
    let when = time::When::Timed {
        end: start.plus(time::Duration::hours(1)),
        start,
    };
    phone
        .services
        .events
        .execute(EventAction::Add {
            event: Event::new("ev1", "Band practice", when),
        })
        .expect("added");
    settle_both(&node, &phone, &laptop);
    assert!(laptop.services.events.get(event::EventId("ev1".into())).is_some());
}

#[test]
fn the_same_todo_completed_on_both_devices_is_completed_once() {
    let (node, phone, laptop) = two_devices("twice");
    phone
        .services
        .todos
        .execute(TodoAction::Add {
            todo: Todo::new("t1", "Pay the bill", at(0)),
        })
        .expect("added");
    settle_both(&node, &phone, &laptop);

    // Both complete it before either hears of the other's.
    let complete = TodoAction::Complete {
        id: TodoId("t1".into()),
        on: day("2026-12-11"),
    };
    node.lose_next(1);
    phone.services.todos.execute(complete.clone()).expect("completed");
    laptop.services.todos.execute(complete).expect("completed");
    settle_both(&node, &phone, &laptop);
    assert_eq!(phone.services.todos.list(), laptop.services.todos.list(), "the devices agree");
    let todo = laptop.services.todos.get(TodoId("t1".into())).expect("it is there");
    assert_eq!(todo.status, todo::Status::Done);
    assert_eq!(todo.completed_on, Some(day("2026-12-11")), "completed on the day, once");
}

#[test]
fn a_subscriber_on_one_device_hears_the_other_devices_edit() {
    let (node, phone, laptop) = two_devices("heard");
    settle_both(&node, &phone, &laptop);
    let mut changes = laptop.services.todos.changes();
    // The list as it is, first.
    let first = changes.next().now_or_never().flatten().expect("the current list");
    assert_eq!(first.len(), 0);

    phone
        .services
        .todos
        .execute(TodoAction::Add {
            todo: Todo::new("t1", "Call back", at(0)),
        })
        .expect("added");
    settle_both(&node, &phone, &laptop);
    let mut latest = None;
    while let Some(Some(list)) = changes.next().now_or_never() {
        latest = Some(list);
    }
    assert_eq!(latest.expect("the laptop's subscription fired").len(), 1);
}

#[test]
fn a_project_made_on_the_phone_is_listed_on_the_laptop_without_opening_it() {
    let (node, phone, laptop) = two_devices("projects");
    settle_both(&node, &phone, &laptop);
    assert_eq!(laptop.services.projects.portfolio().len(), 0);
    phone
        .services
        .projects
        .execute(
            App::Task,
            ProjectAction::Create {
                id: ProjectId("p9".into()),
                name: "Tour".into(),
                kind: String::new(),
                created: 1_800_000_000,
            },
        )
        .expect("created");
    settle_both(&node, &phone, &laptop);
    assert_eq!(laptop.services.projects.portfolio().len(), 1);
}

#[test]
fn the_in_memory_services_work_with_no_drive() {
    let services = in_memory();
    services
        .todos
        .execute(TodoAction::Add {
            todo: Todo::new("t1", "Offline", at(0)),
        })
        .expect("added");
    assert!(services.todos.get(TodoId("t1".into())).is_some());
}

#[test]
fn a_dinner_planned_in_season_on_one_device_is_on_the_others_calendar() {
    let (node, phone, laptop) = two_devices("season");
    settle_both(&node, &phone, &laptop);
    let monday = day("2026-12-14");
    assert!(laptop.services.app_items.between(monday, monday).is_empty(), "nothing planned yet");

    // Season writes its household where Task reads it: `<org>/season:home`.
    let household = phone.drive.open(season_items::NAME);
    let meal = household.doc.get_map("meals").ensure_mergeable_map("m1").expect("a meal");
    meal.insert("name", "Teriyaki bowl").expect("a name");
    household.doc.get_map("plan").insert("2026-12-14:dinner", "m1").expect("a plan");
    household.commit();
    settle_both(&node, &phone, &laptop);

    let items = laptop.services.app_items.between(monday, monday);
    let dinner = items
        .iter()
        .find(|item| item.id == "season:meal:2026-12-14:dinner")
        .expect("the dinner arrived");
    assert_eq!(dinner.title, "Teriyaki bowl");
    assert_eq!(dinner.link, "season://plan/2026-12-14/dinner");
}

#[test]
fn the_in_memory_calendar_has_no_other_apps_items() {
    let services = in_memory();
    assert!(services.app_items.between(day("2026-01-01"), day("2026-12-31")).is_empty());
}

#[test]
fn a_reminder_dismissed_on_the_phone_is_dismissed_on_the_laptop_with_no_peer() {
    let (node, phone, laptop) = two_devices("reminders");
    settle_both(&node, &phone, &laptop);
    // Both work the same one out for themselves; nobody has written it.
    let reminder = Reminder {
        id: ReminderId(format!("event:band:{}", at(600).0)),
        about: About::Event {
            event: "band".into(),
            starts: at(600),
        },
        title: "Band practice".into(),
        due: at(600),
        raised: at(0),
        seen: None,
    };
    phone
        .services
        .reminders
        .execute(ReminderAction::DismissShown {
            reminder: reminder.clone(),
            at: at(5),
        })
        .expect("dismissed");
    settle_both(&node, &phone, &laptop);
    let there = laptop.services.reminders.get(reminder.id).expect("the dismissal arrived");
    assert!(there.is_seen());
}

// ── finishing a to-do stops its clock ───────────────────────────────────

fn add(services: &Services, todo: Todo) {
    services.todos.execute(TodoAction::Add { todo }).expect("added");
}

fn start_the_clock(services: &Services, entry: &str, todo: &str) {
    let start = TimerAction::Switch {
        id: EntryId(entry.into()),
        at: at(0),
        description: todo.into(),
        on: For::Todo(todo.into()),
    };
    services.timers.execute(start).expect("started");
}

/// Half an hour of clock on `mix`, then `action`.
fn after_half_an_hour_of_mixing(action: TodoAction) -> Services {
    let services = build_with_clock(Arc::new(MemoryDocuments::new()), FixedZones, at_half_past);
    add(&services, Todo::new("mix", "Mix the song", at(0)));
    add(&services, Todo::new("mail", "Answer the mail", at(0)));
    add(
        &services,
        Todo {
            parent: Some(TodoId("mix".into())),
            ..Todo::new("drums", "The drums", at(0))
        },
    );
    start_the_clock(&services, "e1", "mix");
    services.todos.execute(action).expect("allowed");
    services
}

fn end_of(services: &Services, entry: &str) -> Option<Instant> {
    services.timers.get(EntryId(entry.into())).expect("the entry").end
}

fn complete(todo: &str) -> TodoAction {
    TodoAction::Complete {
        id: TodoId(todo.into()),
        on: day("2026-12-11"),
    }
}

#[test]
fn a_todo_that_is_done_cancelled_or_deleted_has_no_clock_running() {
    let mix = || TodoId("mix".into());
    for action in [
        complete("mix"),
        TodoAction::Cancel { id: mix() },
        TodoAction::Delete { id: mix() },
        TodoAction::Replace {
            todo: Todo {
                status: todo::Status::Done,
                ..Todo::new("mix", "Mix the song", at(0))
            },
        },
        // The last subtask done finishes its parent.
        complete("drums"),
    ] {
        let services = after_half_an_hour_of_mixing(action.clone());
        assert!(services.timers.log().running().is_none(), "{action:?}");
        assert_eq!(end_of(&services, "e1"), Some(at(1800)), "{action:?}");
    }
}

#[test]
fn finishing_or_editing_another_todo_leaves_the_clock_running() {
    for action in [
        complete("mail"),
        TodoAction::SetTitle {
            id: TodoId("mix".into()),
            title: "Mix the single".into(),
        },
    ] {
        let services = after_half_an_hour_of_mixing(action);
        assert_eq!(end_of(&services, "e1"), None);
    }
}

#[test]
fn taking_a_completion_back_does_not_start_the_clock_again() {
    let services = after_half_an_hour_of_mixing(complete("mix"));
    services
        .todos
        .execute(TodoAction::Reopen { id: TodoId("mix".into()) })
        .expect("reopened");
    assert_eq!(end_of(&services, "e1"), Some(at(1800)));
    assert!(services.timers.log().running().is_none());
}

#[test]
fn a_repeating_todo_done_for_today_stops_its_clock_though_it_stays_open() {
    let services = build_with_clock(Arc::new(MemoryDocuments::new()), FixedZones, at_half_past);
    add(
        &services,
        Todo {
            due: Some(day("2026-12-11")),
            repeat: Some(todo::Repeat::new("FREQ=DAILY", todo::Anchor::Scheduled).expect("a rule")),
            ..Todo::new("scales", "Practise scales", at(0))
        },
    );
    start_the_clock(&services, "e1", "scales");
    services.todos.execute(complete("scales")).expect("completed");
    assert!(services.todos.get(TodoId("scales".into())).expect("it is there").is_open());
    assert_eq!(end_of(&services, "e1"), Some(at(1800)));
}

#[test]
fn completing_a_todo_from_the_command_line_stops_its_clock() {
    let services = after_half_an_hour_of_mixing(TodoAction::SetNotes {
        id: TodoId("mix".into()),
        notes: "from the top".into(),
        was: None,
    });
    let env = commands::Env {
        now: at(1800),
        zone: time::Zone::utc(),
        zones: Arc::new(zone_database::ZoneDatabase),
        creator: Creator::new("user:1", "Ana"),
    };
    commands::execute(
        &commands::Services::from(&services),
        &env,
        commands::Command::Complete { id: "mix".into() },
    )
    .expect("completed");
    assert_eq!(end_of(&services, "e1"), Some(at(1800)));
}

#[test]
fn a_todo_finished_offline_ends_the_clock_another_device_had_on_it() {
    let (node, phone, laptop) = two_devices("clocks");
    add(&phone.services, Todo::new("mix", "Mix the song", at(0)));
    settle_both(&node, &phone, &laptop);

    // The laptop starts its clock; the phone finishes the to-do before it
    // hears of that.
    start_the_clock(&laptop.services, "e1", "mix");
    phone.services.todos.execute(complete("mix")).expect("completed");
    settle_both(&node, &phone, &laptop);

    for device in [&phone, &laptop] {
        assert!(device.services.timers.log().running().is_none());
        assert_eq!(end_of(&device.services, "e1"), Some(at(1800)), "when it was finished");
    }
}

#[test]
fn deleting_a_finished_todo_keeps_its_time_in_its_project() {
    let services = build_with_clock(Arc::new(MemoryDocuments::new()), FixedZones, at_half_past);
    add(
        &services,
        Todo {
            project: Some(ProjectId("album".into())),
            ..Todo::new("mix", "Mix the bridge", at(0))
        },
    );
    start_the_clock(&services, "e1", "mix");
    services.todos.execute(complete("mix")).expect("completed");
    services
        .todos
        .execute(TodoAction::Delete { id: TodoId("mix".into()) })
        .expect("deleted");
    let entry = services.timers.get(EntryId("e1".into())).expect("the time stays");
    assert_eq!(entry.project.as_deref(), Some("album"));
    assert_eq!((entry.start, entry.end), (at(0), Some(at(1800))));
}

#[test]
fn a_completion_taken_back_does_not_end_a_clock_that_never_heard_of_it() {
    let (node, phone, laptop) = two_devices("taken-back");
    add(&phone.services, Todo::new("mix", "Mix the song", at(0)));
    settle_both(&node, &phone, &laptop);
    start_the_clock(&laptop.services, "e1", "mix");
    phone.services.todos.execute(complete("mix")).expect("completed");
    phone
        .services
        .todos
        .execute(TodoAction::Reopen { id: TodoId("mix".into()) })
        .expect("reopened");
    settle_both(&node, &phone, &laptop);
    assert_eq!(end_of(&laptop.services, "e1"), None, "the clock still runs");
}

#[test]
fn deleting_a_todo_writes_the_timer_a_fixed_number_of_times() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let source = Arc::new(MemoryDocuments::new());
    let services = build_with_clock(source.clone(), FixedZones, at_half_past);
    add(
        &services,
        Todo {
            project: Some(ProjectId("album".into())),
            ..Todo::new("mix", "Mix", at(0))
        },
    );
    for entry in 0..50 {
        services
            .timers
            .execute(TimerAction::Log {
                id: EntryId(format!("e{entry}")),
                start: at(entry * 10),
                end: at(entry * 10 + 5),
                description: String::new(),
                on: For::Todo("mix".into()),
            })
            .expect("logged");
    }
    let commits = Arc::new(AtomicUsize::new(0));
    let counting = commits.clone();
    let _told = source.open(timer_document::NAME).doc.subscribe_root(Arc::new(move |_| {
        counting.fetch_add(1, Ordering::Relaxed);
    }));
    services
        .todos
        .execute(TodoAction::Delete { id: TodoId("mix".into()) })
        .expect("deleted");
    assert!(commits.load(Ordering::Relaxed) <= 2, "the finish, and the project once");
    let entry = services.timers.get(EntryId("e7".into())).expect("the time stays");
    assert_eq!(entry.project.as_deref(), Some("album"));
}
