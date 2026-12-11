//! The calendar rendered against the fakes, and edits carried out against
//! them.

use std::sync::Arc;

use event::{AppLink, Color, Event, EventAction, Events as _, Recurrence};
use event_fake::MemoryEvents;
use kit::{Device, KitProvider};
use time::{Instant, When, Zone, Zoned};
use todo::{Placed, Todo, TodoAction, Todos as _};
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T10:15:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn timed(from: &str, to: &str) -> When {
    When::timed(Zoned::utc(at(from)), Zoned::utc(at(to))).expect("a span")
}

struct Fakes {
    events: Arc<MemoryEvents>,
    todos: Arc<MemoryTodos>,
}

impl Fakes {
    fn new() -> Fakes {
        Fakes {
            events: Arc::new(MemoryEvents::new()),
            todos: Arc::new(MemoryTodos::new()),
        }
    }

    fn add(&self, event: Event) {
        self.events.execute(EventAction::Add { event }).expect("added");
    }

    fn services(&self) -> CalendarServices {
        CalendarServices {
            events: self.events.clone(),
            todos: self.todos.clone(),
        }
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: CalendarServices,
    app_items: Vec<AppItem>,
    view: View,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            CalendarView { services: props.services.clone(), app_items: props.app_items.clone(), on_open_app: |_| {}, view: props.view }
        }
    }
}

fn render(fakes: &Fakes, view: View, app_items: Vec<AppItem>) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: fakes.services(),
            app_items,
            view,
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn environment() -> Environment {
    Environment::fixed(at(NOW))
}

#[test]
fn an_event_whose_id_is_not_a_uuid_is_shown() {
    let fakes = Fakes::new();
    fakes.add(Event::new(
        "studio:set:cya_2026-11-19",
        "Mix session",
        timed("2026-12-11T14:00:00Z", "2026-12-11T15:30:00Z"),
    ));
    fakes.add(Event::new(
        "a1b2c3d4-0000-4000-8000-000000000000",
        "Dentist",
        timed("2026-12-11T16:00:00Z", "2026-12-11T16:30:00Z"),
    ));
    let html = render(&fakes, View::Planner, vec![]);
    assert!(html.contains("Mix session"), "an id that is not a UUID is not dropped: {html}");
    assert!(html.contains("Dentist"));
    for view in [View::Day, View::Week, View::Month] {
        assert!(render(&fakes, view, vec![]).contains("Mix session"), "{view:?}");
    }
}

#[test]
fn the_planner_names_free_time_and_now() {
    let fakes = Fakes::new();
    fakes.add(Event::new("a", "Standup", timed("2026-12-11T09:00:00Z", "2026-12-11T09:30:00Z")));
    fakes.add(Event::new(
        "b",
        "Mix session",
        timed("2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z"),
    ));
    let html = render(&fakes, View::Planner, vec![]);
    assert!(html.contains("Now 10:15 AM"), "{html}");
    assert!(html.contains("free"), "{html}");
    assert!(html.find("Standup") < html.find("Mix session"));
}

#[test]
fn a_clear_day_says_so() {
    assert!(render(&Fakes::new(), View::Planner, vec![]).contains("Nothing planned"));
}

#[test]
fn a_recurring_event_shows_each_meeting_and_a_placed_todo_shows_in_time() {
    let fakes = Fakes::new();
    let mut weekly = Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
    weekly.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    fakes.add(weekly);
    let mut todo = Todo::new("t", "Write the mix notes", at(NOW));
    todo.placed = Some(Placed {
        start: Zoned::utc(at("2026-12-11T13:00:00Z")),
        length: time::Duration::minutes(60),
    });
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    let html = render(&fakes, View::Planner, vec![]);
    assert!(html.contains("Standup") && html.contains("Write the mix notes"), "{html}");
}

#[test]
fn another_apps_item_is_read_only_and_reaches_its_app() {
    let meal = AppItem {
        id: "season:meal:2026-12-11-dinner".into(),
        app: "season".into(),
        title: "Dinner: stew".into(),
        when: timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"),
        color: Color::Success,
        link: "/season/meal/2026-12-11-dinner".into(),
    };
    let html = render(&Fakes::new(), View::Planner, vec![meal.clone()]);
    assert!(html.contains("Dinner: stew") && html.contains("read-only"), "{html}");
    let items = shown(
        &Calendar::new(),
        &TodoList::new(),
        std::slice::from_ref(&meal),
        View::Planner,
        day("2026-12-11"),
        &environment(),
    )
    .items;
    assert_eq!(items.len(), 1);
    assert!(!plan::can_edit(&items[0]));
    assert_eq!(
        items[0].source,
        Source::App {
            app: "season".into(),
            link: "/season/meal/2026-12-11-dinner".into()
        }
    );
}

#[test]
fn a_stored_event_with_a_read_only_app_link_is_treated_the_same() {
    let fakes = Fakes::new();
    let mut event = Event::new(
        "season:meal:1",
        "Lunch: soup",
        timed("2026-12-11T12:00:00Z", "2026-12-11T13:00:00Z"),
    );
    event.app = Some(AppLink {
        app: "season".into(),
        link: "/season/meal/1".into(),
        read_only: true,
    });
    fakes.add(event);
    let items = shown(
        &fakes.events.calendar(),
        &TodoList::new(),
        &[],
        View::Day,
        day("2026-12-11"),
        &environment(),
    )
    .items;
    assert!(items[0].is_read_only());
}

#[test]
fn moving_one_meeting_of_a_series_leaves_the_others() {
    let fakes = Fakes::new();
    let mut weekly = Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
    weekly.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    fakes.add(weekly);
    let env = environment();
    let items = shown(&fakes.events.calendar(), &TodoList::new(), &[], View::Week, day("2026-12-11"), &env).items;
    let meeting = items
        .iter()
        .find(|item| item.start.date == day("2026-12-11"))
        .expect("this week's meeting");
    assert!(plan::needs_scope(meeting));
    let range = (
        Moment::new(day("2026-12-11"), 14 * 60),
        Moment::new(day("2026-12-11"), 14 * 60 + 30),
    );
    let Some(EditOf::Event(action)) = move_action(meeting, range, Scope::This, "unused", &env.zone(), &env) else {
        panic!("an edit")
    };
    fakes.events.execute(action).expect("moved");
    let after = shown(
        &fakes.events.calendar(),
        &TodoList::new(),
        &[],
        View::Month,
        day("2026-12-11"),
        &env,
    )
    .items;
    let starts: Vec<(Date, u16)> = after.iter().map(|item| (item.start.date, item.start.minute)).collect();
    assert!(starts.contains(&(day("2026-12-11"), 14 * 60)), "{starts:?}");
    assert!(
        starts.contains(&(day("2026-12-18"), 9 * 60)),
        "next week is where it was: {starts:?}"
    );
    assert!(!starts.contains(&(day("2026-12-11"), 9 * 60)), "{starts:?}");
}

#[test]
fn moving_this_and_following_splits_the_series() {
    let fakes = Fakes::new();
    let mut weekly = Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
    weekly.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    fakes.add(weekly);
    let env = environment();
    let items = shown(&fakes.events.calendar(), &TodoList::new(), &[], View::Week, day("2026-12-11"), &env).items;
    let meeting = items.iter().find(|item| item.start.date == day("2026-12-11")).expect("a meeting");
    let range = (
        Moment::new(day("2026-12-11"), 14 * 60),
        Moment::new(day("2026-12-11"), 14 * 60 + 30),
    );
    let Some(EditOf::Event(action)) = move_action(meeting, range, Scope::ThisAndFollowing, "standup-later", &env.zone(), &env) else {
        panic!("an edit")
    };
    fakes.events.execute(action).expect("split");
    let after = shown(
        &fakes.events.calendar(),
        &TodoList::new(),
        &[],
        View::Month,
        day("2026-12-11"),
        &env,
    )
    .items;
    let starts: Vec<(Date, u16)> = after.iter().map(|item| (item.start.date, item.start.minute)).collect();
    assert!(
        starts.contains(&(day("2026-12-04"), 9 * 60)),
        "before the split is untouched: {starts:?}"
    );
    assert!(starts.contains(&(day("2026-12-18"), 14 * 60)), "after the split moves: {starts:?}");
}

#[test]
fn dropping_a_todo_on_the_grid_places_it_and_it_appears() {
    let fakes = Fakes::new();
    let mut todo = Todo::new("t", "Master the single", at(NOW));
    todo.due = Some(day("2026-12-11"));
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    let env = environment();
    assert_eq!(
        shown(&Calendar::new(), &fakes.todos.list(), &[], View::Day, day("2026-12-11"), &env)
            .tray
            .len(),
        1,
        "waiting to be placed"
    );
    let action = place_todo("t", day("2026-12-11"), 15 * 60, item::DEFAULT_PLACED, &env.zone(), &env).expect("a place");
    fakes.todos.execute(action).expect("placed");
    let after = shown(&Calendar::new(), &fakes.todos.list(), &[], View::Day, day("2026-12-11"), &env);
    assert!(after.tray.is_empty());
    assert_eq!((after.items[0].start.minute, after.items[0].minutes()), (15 * 60, 30));
    let _ = Zone::utc();
}
