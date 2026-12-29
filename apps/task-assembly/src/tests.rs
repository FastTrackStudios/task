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

struct Device {
    drive: DriveDocuments,
    services: Services,
}

fn device(node: &FakeNode, org: &str) -> Device {
    let (_, transport) = node.device();
    let drive = DriveDocuments::connect_via(org, transport, None);
    let services = build(Arc::new(drive.clone()));
    Device { drive, services }
}

fn two_devices(org: &str) -> (FakeNode, Device, Device) {
    let dir = std::env::temp_dir().join(format!("task-assembly-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp folder can be made");
    drive_documents::keep_copies_in(&dir);
    let node = FakeNode::new();
    let phone = device(&node, org);
    let laptop = device(&node, org);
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
