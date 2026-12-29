//! The calendar: the planner (one day, top to bottom), a day, a week and a
//! month; events and to-dos placed in time; recurring edits (this one, this
//! and following, all); and a slot for other apps' items.
//!
//! Ported from old Task's `schedule.rs`, `planner.rs` and `view-calendar`
//! (PARITY `ui.calendar.*`). Where things go is [`grid`], what each gesture
//! means is [`plan`], and what is drawn is [`item::Item`], one value for an
//! event, a placed to-do or another app's item. The old calendar dropped
//! every event whose id was not a UUID; an id here is a plain string, and
//! [`item`] says why that cannot recur.
//!
//! **Dragging** is the page's: `drag.js` moves a copy under the pointer and
//! sends one [`drag::Gesture`] when it is let go, so nothing here is drawn
//! again while a finger moves. This file turns the gesture into an action.
//!
//! **Other apps' items.** The app hands in [`AppItem`]s (Season's meals);
//! they draw read-only, are never moved or deleted from here, and a tap
//! calls `on_open_app` with the item, whose `link` the app opens. Events the
//! store holds with a read-only [`event::AppLink`] are treated the same way.
//!
//! **Handed in:** [`CalendarServices`], `app_items`, `on_open_app`, and
//! `kit::KitProvider` above it; and by an app that has them, the timer and a
//! way to a to-do's own page. The stores live in a hook outside reactive
//! state; the signals are what is drawn.

mod dialog;
pub mod drag;
pub mod editor;
pub mod grid;
pub mod item;
mod look;
mod month;
pub mod plan;
mod planner;
mod time_grid;
mod toolbar;
pub mod tracked;
pub mod words;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use event::{Calendar, EventId, Events as _, EventsRef, Scope, Window};
use kit::{
    device::use_device,
    environment::{Environment, use_environment, use_minute},
    signals::{same_handle, set_if_changed, use_feed},
    toast::{Undo, use_toasts},
};
use time::{Date, When};
use timer::TimerLog;
use todo::{Todo, TodoList, Todos as _, TodosRef};

use dialog::{PlacedTodo, ScopeChoice};
use drag::{Gesture, SURFACE, use_gestures};
use editor::{Editing, EventEditor};
use grid::week_of;
pub use item::{AppItem, Item, Moment, Source};
use month::Month;
use plan::{
    Command, EditOf, Grab, NEW_LENGTH, View, days_of, delete_action, dropped, key_command, moves, needs_scope, new_day, new_start,
    place_back, place_todo, shifted, step, take_back, timed_when,
};
use planner::Planner;
use time_grid::TimeGrid;
use toolbar::{DeskBar, PhoneBar};
pub use tracked::Tracked;
use tracked::{FollowTimers, spans};
use words::placed_words;

/// The word the device store keeps the chosen view by.
const VIEW_KEY: &str = "task.schedule.view";

/// What the calendar reads and writes, handed in by the app.
#[derive(Clone)]
pub struct CalendarServices {
    pub events: EventsRef,
    pub todos: TodosRef,
}

impl PartialEq for CalendarServices {
    fn eq(&self, other: &CalendarServices) -> bool {
        same_handle(&self.events, &other.events) && same_handle(&self.todos, &other.todos)
    }
}

/// An open to-do with nowhere in time yet, to be carried onto the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct ToPlace {
    pub id: String,
    pub title: String,
    /// How long it is thought to take, and so how long it is on the grid.
    pub minutes: u32,
    /// It was due before today.
    pub late: bool,
}

/// Everything drawn for the window on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub items: Vec<Item>,
    /// The to-dos to place, the longest overdue first.
    pub tray: Vec<ToPlace>,
    /// The days of the week in view with something on them.
    pub busy: Vec<Date>,
}

/// How long a to-do is on the grid when it is put there: its estimate where
/// it has one, within what can be seen and still fits a day's work.
fn length_of(todo: &Todo) -> u32 {
    let minutes = todo.estimate.unwrap_or(item::DEFAULT_PLACED).as_seconds() / 60;
    u32::try_from(minutes.clamp(plan::SNAP, 8 * 60)).unwrap_or(30)
}

/// Compute what to draw for `view` on `anchor`.
pub fn shown(calendar: &Calendar, todos: &TodoList, app_items: &[AppItem], view: View, anchor: Date, environment: &Environment) -> Shown {
    let (zone, today) = (environment.zone(), environment.today());
    let (first, last) = days_of(view, anchor);
    // A phone's strip shows the week around the day, and what is on in it.
    let week = week_of(anchor);
    let from = week.first().copied().unwrap_or(first).min(first);
    let until = week.last().copied().unwrap_or(last).max(last);
    let start = Moment::new(from, 0).instant(&zone, environment).map(|at| at.instant);
    let end = Moment::new(until.plus_days(1).unwrap_or(until), 0)
        .instant(&zone, environment)
        .map(|at| at.instant);
    let mut items = Vec::new();
    if let (Some(start), Some(end)) = (start, end) {
        let window = Window::new(start, end, zone.clone());
        items.extend(
            calendar
                .range(environment, &window, &[])
                .iter()
                .filter_map(|shown| item::from_shown(shown, &zone, environment)),
        );
    }
    items.extend(
        todos
            .iter()
            .filter(|todo| todo.is_open())
            .filter_map(|todo| item::from_todo(todo, &zone, environment)),
    );
    items.extend(app_items.iter().filter_map(|app| app.item(&zone, environment)));
    let busy = week.into_iter().filter(|day| items.iter().any(|item| item.on(*day))).collect();
    items.retain(|item| item.start.date <= last && item.last_day() >= first);
    let mut waiting: Vec<&Todo> = todos
        .iter()
        .filter(|todo| todo.is_open() && todo.placed.is_none() && todo.is_due_by(last))
        .collect();
    waiting.sort_by(|a, b| (a.due, &a.title, &a.id).cmp(&(b.due, &b.title, &b.id)));
    let tray = waiting
        .into_iter()
        .map(|todo| ToPlace {
            id: todo.id.0.clone(),
            title: todo.title.clone(),
            minutes: length_of(todo),
            late: todo.due.is_some_and(|due| due < today),
        })
        .collect();
    Shown { items, tray, busy }
}

#[derive(Default)]
struct Session {
    calendar: Calendar,
    todos: TodoList,
}

/// Do `edits`, and say how to take them back. The way back is written to the
/// stores and nothing else, so it works after the calendar has been left.
fn carry_out(services: &CalendarServices, edits: Vec<EditOf>) -> Result<Undo, String> {
    let (calendar, todos) = (services.events.calendar(), services.todos.list());
    let mut placed = Vec::new();
    for edit in edits {
        match edit {
            EditOf::Event(action) => services.events.execute(action).map_err(|why| why.to_string())?,
            EditOf::Todo(action) => {
                placed.extend(place_back(&todos, &action));
                services.todos.execute(action).map_err(|why| why.to_string())?;
            }
        }
    }
    let events = take_back(&calendar, &services.events.calendar());
    let services = services.clone();
    Ok(Undo::new(move || {
        for action in &events {
            let _ = services.events.execute(action.clone());
        }
        for action in &placed {
            let _ = services.todos.execute(action.clone());
        }
    }))
}

/// A move of a repeating event, waiting for which of its meetings are meant.
/// It is drawn where it was let go meanwhile.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    item: Item,
    range: (Moment, Moment),
}

/// The calendar screen.
#[component]
pub fn CalendarView(
    services: CalendarServices,
    #[props(default)] app_items: Vec<AppItem>,
    on_open_app: EventHandler<AppItem>,
    #[props(default)] view: View,
    /// The timer, for the time that was tracked beside the time planned.
    #[props(default)]
    timers: Option<Tracked>,
    /// Goes to a to-do's own page, by its id.
    #[props(default)]
    on_open_todo: Option<EventHandler<String>>,
) -> Element {
    let environment = use_environment();
    let device = use_device();
    let mut toasts = use_toasts();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let mut view = use_signal(|| device.get(VIEW_KEY).and_then(|key| View::from_key(&key)).unwrap_or(view));
    let mut anchor = use_signal(|| environment.today());
    let first = use_hook(|| {
        let mut held = session.borrow_mut();
        held.calendar = services.events.calendar();
        held.todos = services.todos.list();
        shown(&held.calendar, &held.todos, &app_items, view(), anchor(), &environment)
    });
    let mut drawn = use_signal(|| first.clone());
    let mut editing = use_signal(|| None::<Editing>);
    let mut pending = use_signal(|| None::<Pending>);
    let mut opened = use_signal(|| None::<Item>);
    let mut jump = use_signal(|| 0u32);
    let log = use_signal(TimerLog::new);
    let apps = use_signal(|| app_items.clone());
    let mut apps_now = apps;
    if *apps.peek() != app_items {
        apps_now.set(app_items.clone());
    }

    let redraw = use_callback({
        let (session, environment) = (session.clone(), environment.clone());
        move |()| {
            let held = session.borrow();
            set_if_changed(
                &mut drawn,
                shown(
                    &held.calendar,
                    &held.todos,
                    &apps.peek(),
                    *view.peek(),
                    *anchor.peek(),
                    &environment,
                ),
            );
        }
    });
    use_effect(move || {
        let _ = apps();
        redraw.call(());
    });
    // Read again from the stores at once, so what was just done is on screen
    // in the same frame and not when the feed comes round.
    let refresh = use_callback({
        let (session, services) = (session.clone(), services.clone());
        move |()| {
            {
                let mut held = session.borrow_mut();
                held.calendar = services.events.calendar();
                held.todos = services.todos.list();
            }
            redraw.call(());
        }
    });
    let (events_session, todos_session) = (session.clone(), session.clone());
    let (a, b) = (services.clone(), services.clone());
    use_feed(
        move || a.events.changes(),
        move |calendar| {
            events_session.borrow_mut().calendar = calendar;
            redraw.call(());
        },
    );
    use_feed(
        move || b.todos.changes(),
        move |list| {
            todos_session.borrow_mut().todos = list;
            redraw.call(());
        },
    );

    // The clock: it moves the now line, and left open over midnight on today
    // the calendar goes on to the new one.
    let minute = use_minute();
    let mut known = use_signal(|| environment.today());
    use_effect({
        let environment = environment.clone();
        move || {
            let _ = minute();
            let today = environment.today();
            let before = *known.peek();
            if today != before {
                known.set(today);
                if *anchor.peek() == before {
                    anchor.set(today);
                }
                redraw.call(());
            }
        }
    });

    // ── What is done to it ──
    let carry = use_callback({
        let services = services.clone();
        move |(edits, title, detail): (Vec<EditOf>, &'static str, String)| {
            if edits.is_empty() {
                return;
            }
            match carry_out(&services, edits) {
                Ok(undo) => toasts.show(title, Some(&detail), Some(undo)),
                Err(why) => toasts.show("Could not change that", Some(&why), None),
            }
            refresh.call(());
        }
    });
    let apply_move = use_callback({
        let (session, environment) = (session.clone(), environment.clone());
        move |(item, range, scope): (Item, (Moment, Moment), Scope)| {
            let edits = moves(
                &item,
                range,
                scope,
                &environment.new_id(),
                &session.borrow().calendar,
                &environment.zone(),
                &environment,
            );
            let to = placed_words(range.0, range.1, item.all_day);
            carry.call((edits, "Moved", format!("{}, {to}", item.title)));
        }
    });
    let put = use_callback(move |(item, range): (Item, (Moment, Moment))| {
        if range == (item.start, item.end) {
            return;
        }
        if needs_scope(&item) {
            pending.set(Some(Pending { item, range }));
        } else {
            apply_move.call((item, range, Scope::All));
        }
    });
    let on_screen = move |id: &str| drawn.peek().items.iter().find(|item| item.key == id).cloned();
    let begin = use_callback({
        let environment = environment.clone();
        move |(day, start, end): (Date, i64, i64)| {
            if let Some(when) = timed_when(day, start, end, &environment.zone(), &environment) {
                editing.set(Some(Editing::New {
                    when,
                    title: String::new(),
                }));
            }
        }
    });
    let place = use_callback({
        let environment = environment.clone();
        move |(id, day, start, end): (String, Date, i64, i64)| {
            let title = drawn.peek().tray.iter().find(|todo| todo.id == id).map(|todo| todo.title.clone());
            let action = place_todo(&id, day, start, end, &environment.zone(), &environment);
            if let (Some(title), Some(action)) = (title, action) {
                let from = Moment::new(day, 0).plus_minutes(start);
                let to = placed_words(from, from.plus_minutes(end - start), false);
                carry.call((vec![EditOf::Todo(action)], "Placed", format!("{title}, {to}")));
            }
        }
    });
    let command = use_callback({
        let environment = environment.clone();
        move |asked: Command| match asked {
            Command::Today => {
                anchor.set(environment.today());
                jump += 1;
                redraw.call(());
            }
            Command::See(chosen) => {
                device.set(VIEW_KEY, chosen.key());
                view.set(chosen);
                redraw.call(());
            }
            Command::Page(by) => {
                let to = step(*view.peek(), *anchor.peek(), by);
                anchor.set(to);
                redraw.call(());
            }
            Command::New => {
                let now = Moment::now(&environment);
                let day = new_day(*view.peek(), *anchor.peek(), now.date);
                let start = new_start(day, now);
                begin.call((day, start, start + NEW_LENGTH));
            }
        }
    });
    let go_to = use_callback(move |day: Date| {
        anchor.set(day);
        redraw.call(());
    });
    let see_day = use_callback(move |day: Date| {
        anchor.set(day);
        view.set(View::Day);
        redraw.call(());
    });
    let gesture = use_callback(move |gesture: Gesture| match gesture {
        Gesture::Move { id, day, start, end } => {
            if let Some(item) = on_screen(&id) {
                let range = dropped(&item, Grab::Move, day, start, end);
                put.call((item, range));
            }
        }
        Gesture::Start { id, day, start, end } => {
            if let Some(item) = on_screen(&id) {
                let range = dropped(&item, Grab::Start, day, start, end);
                put.call((item, range));
            }
        }
        Gesture::End { id, day, start, end } => {
            if let Some(item) = on_screen(&id) {
                let range = dropped(&item, Grab::End, day, start, end);
                put.call((item, range));
            }
        }
        Gesture::Day { id, from, day } => {
            if let Some(item) = on_screen(&id) {
                let range = shifted(&item, from, day);
                put.call((item, range));
            }
        }
        Gesture::New { day, start, end } => begin.call((day, start, end)),
        Gesture::Todo { id, day, start, end } => place.call((id, day, start, end)),
        Gesture::Page { by, week } => {
            let paged = if week { View::Week } else { *view.peek() };
            let to = step(paged, *anchor.peek(), by);
            go_to.call(to);
        }
        Gesture::Key { key } => {
            if let Some(asked) = key_command(&key) {
                command.call(asked);
            }
        }
    });
    use_gestures(gesture);

    let open_item = use_callback(move |item: Item| match &item.source {
        Source::App { app, link } => {
            let tapped = apps.peek().iter().find(|app| app.id == item.key).cloned();
            on_open_app.call(tapped.unwrap_or_else(|| AppItem {
                id: item.key.clone(),
                app: app.clone(),
                title: item.title.clone(),
                when: When::all_day(item.start.date),
                color: item.color,
                link: link.clone(),
            }));
        }
        Source::Todo => opened.set(Some(item)),
        Source::Event { series, occurrence } => editing.set(Some(Editing::Existing {
            id: EventId(series.clone().unwrap_or_else(|| item.key.clone())),
            date: *occurrence,
        })),
    });
    let open_todo = use_callback(move |id: String| {
        if let Some(open) = on_open_todo {
            open.call(id);
        }
    });

    // ── What is drawn ──
    let _ = minute();
    let now = Moment::now(&environment);
    let (viewed, anchored) = (view(), anchor());
    let Shown { mut items, tray, busy } = drawn.read().clone();
    if let Some(waiting) = &*pending.read()
        && let Some(item) = items.iter_mut().find(|item| item.key == waiting.item.key)
    {
        (item.start, item.end) = waiting.range;
    }
    if let Some(Editing::New { when, .. }) = &*editing.read() {
        items.extend(item::draft(when, &environment.zone(), &environment));
    }
    let days = if viewed == View::Week { week_of(anchored) } else { vec![anchored] };
    let tracked = match (viewed, days.first(), days.last()) {
        (View::Day | View::Week, Some(first), Some(last)) => {
            spans(&log.read(), *first, *last, environment.now(), &environment.zone(), &environment)
        }
        _ => Vec::new(),
    };
    let start_of = move |day: Date| new_start(day, now);
    rsx! {
        if let Some(timers) = timers {
            FollowTimers { timers, log }
        }
        // On a phone it is as tall as the screen, and goes on under the tab
        // bar through the room the shell leaves for it there: a grid that
        // scrolls by itself needs an edge to scroll within.
        div {
            id: SURFACE,
            "data-view": "{viewed.key()}",
            class: "-mb-[calc(6.5rem+env(safe-area-inset-bottom,0px))] flex h-[calc(100dvh-max(0.75rem,env(safe-area-inset-top,0px)))] select-none flex-col overflow-hidden [-webkit-touch-callout:none] md:mb-0 md:h-full",
            PhoneBar { view: viewed, anchor: anchored, today: now.date, busy, on_command: command, on_day: go_to }
            DeskBar { view: viewed, anchor: anchored, on_command: command }
            div { "data-page": "true", class: "flex min-h-0 flex-1 flex-col",
                match viewed {
                    View::Planner => rsx! {
                        Planner {
                            items,
                            day: anchored,
                            now,
                            on_open: open_item,
                            on_gap: move |(start, end): (i64, i64)| begin.call((anchored, start, end)),
                            on_new: move |()| command.call(Command::New),
                        }
                    },
                    View::Day | View::Week => rsx! {
                        TimeGrid {
                            items,
                            days,
                            tray,
                            spans: tracked,
                            now,
                            jump,
                            on_open: open_item,
                            on_open_todo: open_todo,
                            on_day: see_day,
                            on_new_day: move |day: Date| {
                                editing
                                    .set(
                                        Some(Editing::New {
                                            when: When::all_day(day),
                                            title: String::new(),
                                        }),
                                    );
                            },
                        }
                    },
                    View::Month => rsx! {
                        Month {
                            items,
                            anchor: anchored,
                            today: now.date,
                            on_open: open_item,
                            on_day: see_day,
                            on_new: move |day: Date| begin.call((day, start_of(day), start_of(day) + NEW_LENGTH)),
                        }
                    },
                }
            }
        }
        if let Some(open) = editing() {
            EventEditor {
                services: services.clone(),
                editing: open,
                on_close: move |()| {
                    editing.set(None);
                    refresh.call(());
                },
            }
        }
        if let Some(waiting) = pending() {
            ScopeChoice {
                on_close: move |()| pending.set(None),
                on_choose: move |scope: Scope| {
                    pending.set(None);
                    apply_move.call((waiting.item.clone(), waiting.range, scope));
                },
            }
        }
        if let Some(item) = opened() {
            PlacedTodo {
                item: item.clone(),
                can_open: on_open_todo.is_some(),
                on_open: {
                    let id = item.key.clone();
                    move |()| open_todo.call(id.clone())
                },
                on_take_out: {
                    let item = item.clone();
                    move |()| {
                        opened.set(None);
                        let edits = delete_action(&item, Scope::All).into_iter().collect();
                        carry.call((edits, "Taken out of the calendar", item.title.clone()));
                    }
                },
                on_close: move |()| opened.set(None),
            }
        }
    }
}

#[cfg(test)]
mod tests;
