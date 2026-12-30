//! The calendar rendered against the fakes, and edits carried out against
//! them.

use std::sync::Arc;

use event::{AppLink, Color, Event, EventAction, Recurrence, Replaces};
use event_fake::MemoryEvents;
use kit::{Device, KitProvider};
use time::{Instant, Offset, Rules, When, Zone, ZoneTable, Zoned, Zones as _};
use todo::{Placed, Todo, TodoAction};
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
    assert!(html.contains("data-testid=\"now\"") && html.contains("10:15 AM"), "{html}");
    assert!(html.contains("New event at 9:30 AM"), "the gap is a button: {html}");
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

fn window(from: &str, to: &str, zone: &Zone) -> Window {
    Window::new(at(from), at(to), zone.clone())
}

/// Two walls: New York with its summer of 2026, and Tokyo.
fn new_york_and_tokyo() -> ZoneTable {
    let summer = Rules {
        initial: Offset(-5 * 3600),
        changes: vec![
            (at("2026-03-08T07:00:00Z"), Offset(-4 * 3600)),
            (at("2026-11-01T06:00:00Z"), Offset(-5 * 3600)),
        ],
    };
    let tokyo = Rules {
        initial: Offset(9 * 3600),
        changes: vec![],
    };
    ZoneTable::new().with("America/New_York", summer).with("Asia/Tokyo", tokyo)
}

#[test]
fn a_new_york_series_made_longer_from_tokyo_stays_on_new_yorks_days_and_clock() {
    let zones = new_york_and_tokyo();
    let (new_york, tokyo) = (Zone::new("America/New_York"), Zone::new("Asia/Tokyo"));
    // The first Tuesday, 19:00 to 20:00 in New York.
    let from = zones.zoned(&new_york, at("2026-06-02T23:00:00Z")).expect("known");
    let to = zones.zoned(&new_york, at("2026-06-03T00:00:00Z")).expect("known");
    let mut board = Event::new("board", "Board", When::timed(from, to).expect("a span"));
    board.recurrence = Some(Recurrence::new("FREQ=MONTHLY;BYDAY=1TU"));
    let calendar = Calendar::from_events([board]);
    let june = calendar.range(&zones, &window("2026-06-01T00:00:00Z", "2026-06-10T00:00:00Z", &tokyo), &[]);
    let item = item::from_shown(&june[0], &calendar, &tokyo, &zones).expect("an item");
    // Its end, 09:00 on Wednesday there, is dragged to 09:30.
    let range = dropped(&item, Grab::End, day("2026-06-03"), 8 * 60, 9 * 60 + 30);
    let Some(EditOf::Event(action)) = move_action(&item, range, Scope::All, "unused", &tokyo, &zones) else {
        panic!("an edit")
    };
    let after = calendar.apply(&zones, &action).expect("allowed");
    let spans = |from: &str, to: &str| -> Vec<(Instant, Instant)> {
        after
            .range(&zones, &window(from, to, &tokyo), &[])
            .iter()
            .map(|shown| shown.event.interval(&zones, &tokyo))
            .map(|span| (span.start, span.end))
            .collect()
    };
    assert_eq!(
        spans("2026-06-25T00:00:00Z", "2026-07-15T00:00:00Z"),
        [(at("2026-07-07T23:00:00Z"), at("2026-07-08T00:30:00Z"))]
    );
    assert_eq!(
        spans("2026-11-01T00:00:00Z", "2026-11-15T00:00:00Z"),
        [(at("2026-11-04T00:00:00Z"), at("2026-11-04T01:30:00Z"))],
        "still 19:00 there once the clocks went back"
    );
}

#[test]
fn a_night_shift_dragged_onto_the_night_the_clocks_change_keeps_its_length() {
    let zones = new_york_and_tokyo();
    let zone = Zone::new("America/New_York");
    // Friday 22:00 to Saturday 06:00.
    let from = zones.zoned(&zone, at("2026-02-21T03:00:00Z")).expect("known");
    let to = zones.zoned(&zone, at("2026-02-21T11:00:00Z")).expect("known");
    let mut shift = Event::new("shift", "Night shift", When::timed(from, to).expect("a span"));
    shift.recurrence = Some(Recurrence::new("FREQ=WEEKLY;BYDAY=FR"));
    let calendar = Calendar::from_events([shift]);
    let friday = calendar.range(&zones, &window("2026-03-06T12:00:00Z", "2026-03-07T04:00:00Z", &zone), &[]);
    let item = item::from_shown(&friday[0], &calendar, &zone, &zones).expect("an item");
    let range = dropped(&item, Grab::Move, day("2026-03-07"), 22 * 60, 30 * 60);
    let Some(EditOf::Event(action)) = move_action(&item, range, Scope::All, "unused", &zone, &zones) else {
        panic!("an edit")
    };
    let after = calendar.apply(&zones, &action).expect("allowed");
    let later = after.range(&zones, &window("2026-03-10T00:00:00Z", "2026-03-20T00:00:00Z", &zone), &[]);
    let spans: Vec<_> = later
        .iter()
        .map(|shown| shown.event.interval(&zones, &zone))
        .map(|span| (span.start, span.end))
        .collect();
    assert_eq!(
        spans,
        [(at("2026-03-15T02:00:00Z"), at("2026-03-15T10:00:00Z"))],
        "Saturday 22:00 to 06:00"
    );
}

#[test]
fn dropping_a_todo_on_the_grid_places_it_and_undo_puts_it_back() {
    let fakes = Fakes::new();
    let mut todo = Todo::new("t", "Master the single", at(NOW));
    todo.due = Some(day("2026-12-11"));
    todo.estimate = Some(time::Duration::minutes(45));
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    let env = environment();
    let look = || shown(&Calendar::new(), &fakes.todos.list(), &[], View::Day, day("2026-12-11"), &env);
    let waiting = look().tray;
    assert_eq!(
        waiting,
        [ToPlace {
            id: "t".into(),
            title: "Master the single".into(),
            minutes: 45,
            late: false
        }]
    );
    let action = place_todo("t", day("2026-12-11"), 15 * 60, 15 * 60 + 45, &env.zone(), &env).expect("a place");
    let undo = carry_out(&fakes.services(), vec![EditOf::Todo(action)]).expect("placed");
    let after = look();
    assert!(after.tray.is_empty());
    assert_eq!((after.items[0].start.minute, after.items[0].minutes()), (15 * 60, 45));
    undo.run();
    assert_eq!(look().tray, waiting);
}

#[test]
fn the_longest_overdue_is_first_to_be_placed() {
    let fakes = Fakes::new();
    for (id, due) in [("a", "2026-12-11"), ("b", "2026-12-01"), ("c", "2026-12-09"), ("d", "2026-12-20")] {
        let mut todo = Todo::new(id, id, at(NOW));
        todo.due = Some(day(due));
        fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    }
    let tray = shown(
        &Calendar::new(),
        &fakes.todos.list(),
        &[],
        View::Day,
        day("2026-12-11"),
        &environment(),
    )
    .tray;
    let order: Vec<_> = tray.iter().map(|todo| (todo.id.as_str(), todo.late)).collect();
    assert_eq!(
        order,
        [("b", true), ("c", true), ("a", false)],
        "and what is due later waits for its day"
    );
}

#[test]
fn a_move_of_a_whole_series_is_taken_back_whole() {
    let fakes = Fakes::new();
    let mut weekly = Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
    weekly.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    fakes.add(weekly);
    let env = environment();
    let before = fakes.events.calendar();
    let look = |calendar: &Calendar| shown(calendar, &TodoList::new(), &[], View::Week, day("2026-12-11"), &env).items;
    for scope in [Scope::This, Scope::ThisAndFollowing, Scope::All] {
        let meeting = look(&before).into_iter().next().expect("this week's meeting");
        let range = dropped(&meeting, Grab::Move, day("2026-12-10"), 14 * 60, 14 * 60 + 30);
        let edit = move_action(&meeting, range, scope, "standup-later", &env.zone(), &env);
        let undo = carry_out(&fakes.services(), edit.into_iter().collect()).expect("moved");
        let moved = look(&fakes.events.calendar());
        assert_eq!(
            (moved[0].start.date, moved[0].start.minute),
            (day("2026-12-10"), 14 * 60),
            "{scope:?}"
        );
        undo.run();
        assert_eq!(fakes.events.calendar(), before, "{scope:?}");
    }
}

#[test]
fn a_series_carried_by_a_meeting_with_a_time_of_its_own_takes_it_along() {
    let fakes = Fakes::new();
    let mut weekly = Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
    weekly.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    fakes.add(weekly);
    let env = environment();
    let look = || {
        shown(
            &fakes.events.calendar(),
            &TodoList::new(),
            &[],
            View::Month,
            day("2026-12-11"),
            &env,
        )
        .items
    };
    let carry = |from: &str, to: &str, hour: i64, scope: Scope| {
        let meeting = look().into_iter().find(|item| item.start.date == day(from)).expect("a meeting");
        let range = dropped(&meeting, Grab::Move, day(to), hour * 60, hour * 60 + 30);
        let edit = move_action(&meeting, range, scope, "unused", &env.zone(), &env);
        carry_out(&fakes.services(), edit.into_iter().collect()).expect("moved")
    };
    carry("2026-12-11", "2026-12-11", 14, Scope::This);
    let before = fakes.events.calendar();
    let undo = carry("2026-12-11", "2026-12-10", 15, Scope::All);
    let starts: Vec<(Date, u16)> = look().iter().map(|item| (item.start.date, item.start.minute)).collect();
    assert!(
        starts.contains(&(day("2026-12-10"), 15 * 60)),
        "the one that was carried: {starts:?}"
    );
    assert!(starts.contains(&(day("2026-12-17"), 15 * 60)), "and the others with it: {starts:?}");
    undo.run();
    assert_eq!(fakes.events.calendar(), before);
}

#[test]
fn a_meeting_that_is_here_without_its_series_moves_by_itself() {
    let fakes = Fakes::new();
    let mut alone = Event::new(
        "council@2026-12-11",
        "Council",
        timed("2026-12-11T09:00:00Z", "2026-12-11T10:00:00Z"),
    );
    alone.of = Some(Replaces {
        series: EventId("council".into()),
        occurrence: day("2026-12-11"),
    });
    fakes.add(alone);
    let env = environment();
    let look = || shown(&fakes.events.calendar(), &TodoList::new(), &[], View::Day, day("2026-12-11"), &env).items;
    let council = look().remove(0);
    assert!(!plan::needs_scope(&council), "there is no series to ask about");
    let range = dropped(&council, Grab::Move, day("2026-12-11"), 14 * 60, 15 * 60);
    let edit = move_action(&council, range, Scope::All, "unused", &env.zone(), &env);
    carry_out(&fakes.services(), edit.into_iter().collect()).expect("moved");
    assert_eq!(look()[0].start.minute, 14 * 60);
}

#[test]
fn a_phones_strip_knows_which_days_have_something_on() {
    let fakes = Fakes::new();
    fakes.add(Event::new("a", "Standup", timed("2026-12-09T09:00:00Z", "2026-12-09T09:30:00Z")));
    let shown = shown(
        &fakes.events.calendar(),
        &TodoList::new(),
        &[],
        View::Day,
        day("2026-12-11"),
        &environment(),
    );
    assert_eq!((shown.busy, shown.items.len()), (vec![day("2026-12-09")], 0));
}

/// What `drag.js` reads is on the page: without it nothing can be picked up.
#[test]
fn a_block_says_what_the_page_script_needs() {
    let fakes = Fakes::new();
    fakes.add(Event::new(
        "late",
        "Load out",
        timed("2026-12-11T23:00:00Z", "2026-12-12T01:00:00Z"),
    ));
    let html = render(&fakes, View::Week, vec![]);
    for needed in [
        "id=\"calendar-surface\"",
        "data-scroller=",
        "data-head=",
        "data-page=",
        "data-column=",
        "data-day=\"2026-12-11\"",
        "data-pattern=\"new\"",
        "data-key=\"late\"",
        // The evening of one day, and the night of the next.
        "data-start=\"1380\"",
        "data-end=\"1500\"",
        "data-start=\"-60\"",
        "data-end=\"60\"",
    ] {
        assert!(html.contains(needed), "{needed}: {html}");
    }
    let month = render(&fakes, View::Month, vec![]);
    assert!(month.contains("data-bar=") && month.contains("data-cell="), "{month}");
}

#[test]
fn a_full_day_of_the_month_counts_what_it_leaves_out() {
    let fakes = Fakes::new();
    for hour in 10..15 {
        let (from, to) = (format!("2026-12-16T{hour}:00:00Z"), format!("2026-12-16T{hour}:30:00Z"));
        fakes.add(Event::new(&from, "Take", timed(&from, &to)));
    }
    let html = render(&fakes, View::Month, vec![]);
    assert!(html.contains("2 more on Dec 16"), "{html}");
}
