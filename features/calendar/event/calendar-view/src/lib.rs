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
//! **Other apps' items.** The app hands in [`AppItem`]s (Season's meals);
//! they draw read-only, are never moved or deleted from here, and a tap
//! calls `on_open_app` with the item, whose `link` the app opens. Events the
//! store holds with a read-only [`event::AppLink`] are treated the same way.
//!
//! **Handed in:** [`CalendarServices`], `app_items`, `on_open_app`, and
//! `kit::KitProvider` above it. The stores live in a hook outside reactive
//! state; the signals are what is drawn.

pub mod grid;
pub mod item;
pub mod plan;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use event::{Calendar, EventsRef, Scope, Window};
use kit::{
    environment::{Environment, use_environment},
    format::{clock12, duration_short, month_long, weekday_short},
    signals::{same_handle, set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::{ChevronLeft, ChevronRight};
use time::Date;
use todo::{TodoList, TodosRef};

use grid::{Slot, blocks, chips, month_weeks, plan_day};
pub use item::{AppItem, Item, Moment, Source};
use plan::{EditOf, Grab, SCOPES, View, days_of, delete_action, dropped, minute_at, move_action, needs_scope, place_todo, step};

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

/// Everything drawn for the window on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub items: Vec<Item>,
    /// Open to-dos with nowhere in time yet: dragged onto the grid to place.
    pub tray: Vec<(String, String)>,
}

/// Compute what to draw for `view` on `anchor`.
pub fn shown(calendar: &Calendar, todos: &TodoList, app_items: &[AppItem], view: View, anchor: Date, environment: &Environment) -> Shown {
    let zone = environment.zone();
    let (first, last) = days_of(view, anchor);
    let start = Moment::new(first, 0).instant(&zone, environment).map(|at| at.instant);
    let end = Moment::new(last.plus_days(1).unwrap_or(last), 0)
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
    items.retain(|item| item.start.date <= last && item.last_day() >= first);
    let mut tray: Vec<(String, String)> = todos
        .iter()
        .filter(|todo| todo.is_open() && todo.placed.is_none() && todo.is_due_by(anchor))
        .map(|todo| (todo.id.0.clone(), todo.title.clone()))
        .collect();
    tray.sort();
    Shown { items, tray }
}

#[derive(Default)]
struct Session {
    calendar: Calendar,
    todos: TodoList,
}

/// What the pointer is holding.
#[derive(Debug, Clone, PartialEq)]
enum Held {
    Item { key: String, grab: Grab },
    Tray { todo: String },
}

/// A change waiting for the scope of a recurring edit to be chosen.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Move { item: Item, range: (Moment, Moment) },
    Delete { item: Item },
}

fn tone(color: event::Color) -> &'static str {
    match color {
        event::Color::Neutral => "bg-slate-500/25 border-slate-400 text-slate-100",
        event::Color::Primary => "bg-indigo-500/25 border-indigo-400 text-indigo-100",
        event::Color::Success => "bg-emerald-500/25 border-emerald-400 text-emerald-100",
        event::Color::Warning => "bg-amber-500/25 border-amber-400 text-amber-100",
        event::Color::Danger => "bg-rose-500/25 border-rose-400 text-rose-100",
        event::Color::Info => "bg-sky-500/25 border-sky-400 text-sky-100",
    }
}

/// The calendar screen.
#[component]
pub fn CalendarView(
    services: CalendarServices,
    #[props(default)] app_items: Vec<AppItem>,
    on_open_app: EventHandler<AppItem>,
    #[props(default)] view: View,
) -> Element {
    use event::Events as _;
    use todo::Todos as _;
    let environment = use_environment();
    let device = kit::device::use_device();
    let mut toasts = use_toasts();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let mut view = use_signal(|| {
        device
            .get("task.schedule.view")
            .and_then(|key| View::from_key(&key))
            .unwrap_or(view)
    });
    let mut anchor = use_signal(|| environment.today());
    let first = use_hook(|| {
        let mut held = session.borrow_mut();
        held.calendar = services.events.calendar();
        held.todos = services.todos.list();
        shown(&held.calendar, &held.todos, &app_items, view(), anchor(), &environment)
    });
    let mut drawn = use_signal(|| first.clone());
    let mut held = use_signal(|| None::<Held>);
    let mut pending = use_signal(|| None::<Pending>);
    let mut opened = use_signal(|| None::<Item>);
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

    let run = {
        let services = services.clone();
        use_callback(move |edit: EditOf| {
            let result = match edit {
                EditOf::Event(action) => services.events.execute(action).map_err(|why| why.to_string()),
                EditOf::Todo(action) => services.todos.execute(action).map_err(|why| why.to_string()),
            };
            if let Err(why) = result {
                toasts.show("Could not change that", Some(&why), None);
            }
        })
    };
    let zone = environment.zone();
    let apply_move = {
        let (environment, zone) = (environment.clone(), zone.clone());
        use_callback(move |(item, range, scope): (Item, (Moment, Moment), Scope)| {
            let new_id = environment.new_id();
            if let Some(edit) = move_action(&item, range, scope, &new_id, &zone, &environment) {
                run.call(edit);
            }
        })
    };
    // The pointer let go over a day's column.
    let released = {
        let (environment, zone) = (environment.clone(), zone.clone());
        use_callback(move |(day, y): (Date, f64)| {
            let Some(grabbed) = held.peek().clone() else { return };
            held.set(None);
            let minute = minute_at(y);
            match grabbed {
                Held::Tray { todo } => {
                    if let Some(action) = place_todo(&todo, day, minute, item::DEFAULT_PLACED, &zone, &environment) {
                        run.call(EditOf::Todo(action));
                    }
                }
                Held::Item { key, grab } => {
                    let Some(found) = drawn.peek().items.iter().find(|item| item.key == key).cloned() else {
                        return;
                    };
                    let range = dropped(&found, grab, day, minute);
                    if range == (found.start, found.end) {
                        opened.set(Some(found));
                    } else if needs_scope(&found) {
                        pending.set(Some(Pending::Move { item: found, range }));
                    } else {
                        apply_move.call((found, range, Scope::All));
                    }
                }
            }
        })
    };
    let open_item = use_callback(move |item: Item| match &item.source {
        Source::App { .. } => {
            let tapped = apps.peek().iter().find(|app| app.id == item.key).cloned();
            if let Some(app) = tapped {
                on_open_app.call(app);
            } else if let Source::App { app, link } = &item.source {
                on_open_app.call(AppItem {
                    id: item.key.clone(),
                    app: app.clone(),
                    title: item.title.clone(),
                    when: time::When::all_day(item.start.date),
                    color: item.color,
                    link: link.clone(),
                });
            }
        }
        _ => opened.set(Some(item)),
    });

    let today = environment.today();
    let anchored = anchor();
    let now_minute = u16::try_from(environment.zoned_now().local().time.seconds_since_midnight() / 60).unwrap_or(0);
    let title = match view() {
        View::Month => format!("{} {}", month_long(anchored.month()), anchored.year()),
        _ => format!("{} {}", weekday_short(anchored.weekday()), kit::format::date_short(anchored)),
    };
    let shown_now = drawn.read().clone();
    let reading = Reading {
        items: shown_now.items.clone(),
        zone_today: today,
    };
    rsx! {
        div { class: "mx-auto flex w-full max-w-6xl flex-col gap-3 px-4 pt-5 pb-8 sm:px-8", "data-view": "{view().key()}",
            div { class: "flex flex-wrap items-center gap-2",
                h1 { class: "text-xl font-semibold", "{title}" }
                span { class: "flex-1" }
                button { class: "rounded-md border border-border p-1", "aria-label": "Previous", onclick: move |_| { anchor.set(step(view(), anchor(), -1)); redraw.call(()); }, ChevronLeft { size: 16 } }
                button { class: "rounded-md border border-border px-2 py-1 text-xs", onclick: move |_| { anchor.set(environment.today()); redraw.call(()); }, "Today" }
                button { class: "rounded-md border border-border p-1", "aria-label": "Next", onclick: move |_| { anchor.set(step(view(), anchor(), 1)); redraw.call(()); }, ChevronRight { size: 16 } }
                for option in View::ALL {
                    button {
                        key: "{option.key()}",
                        class: if view() == option { "rounded-full border border-primary/40 bg-primary/15 px-3 py-1 text-xs text-primary" } else { "rounded-full border border-border px-3 py-1 text-xs text-muted-foreground" },
                        onclick: {
                            let device = device.clone();
                            move |_| {
                                device.set("task.schedule.view", option.key());
                                view.set(option);
                                redraw.call(());
                            }
                        },
                        "{option.label()}"
                    }
                }
            }
            match view() {
                View::Planner => rsx! { Planner { reading: reading.clone(), day: anchored, now: (anchored == today).then_some(now_minute), on_open: open_item } },
                View::Day => rsx! {
                    TimeGrid { reading: reading.clone(), days: vec![anchored], tray: shown_now.tray.clone(), now: (anchored == today).then_some(now_minute), held, on_release: released, on_open: open_item }
                },
                View::Week => rsx! {
                    TimeGrid { reading: reading.clone(), days: week_of(anchored), tray: shown_now.tray.clone(), now: week_of(anchored).contains(&today).then_some(now_minute), held, on_release: released, on_open: open_item }
                },
                View::Month => rsx! {
                    Month {
                        reading: reading.clone(),
                        anchor: anchored,
                        on_open: open_item,
                        on_day: move |day: Date| { anchor.set(day); view.set(View::Day); redraw.call(()); },
                    }
                },
            }
            if let Some(item) = opened() {
                Editor {
                    item: item.clone(),
                    on_close: move |()| opened.set(None),
                    on_delete: move |()| {
                        opened.set(None);
                        if needs_scope(&item) {
                            pending.set(Some(Pending::Delete { item: item.clone() }));
                        } else if let Some(edit) = delete_action(&item, Scope::All) {
                            run.call(edit);
                        }
                    },
                }
            }
            if let Some(waiting) = pending() {
                ScopeChoice {
                    deleting: matches!(waiting, Pending::Delete { .. }),
                    on_close: move |()| pending.set(None),
                    on_choose: move |scope: Scope| {
                        pending.set(None);
                        match waiting.clone() {
                            Pending::Move { item, range } => apply_move.call((item, range, scope)),
                            Pending::Delete { item } => {
                                if let Some(edit) = delete_action(&item, scope) {
                                    run.call(edit);
                                }
                            }
                        }
                    },
                }
            }
        }
    }
}

/// The items on screen, and today, for the views to read.
#[derive(Debug, Clone, PartialEq)]
struct Reading {
    items: Vec<Item>,
    zone_today: Date,
}

impl Reading {
    fn find(&self, key: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.key == key)
    }
}

fn week_of(anchor: Date) -> Vec<Date> {
    let first = grid::week_start(anchor);
    (0..7).filter_map(|offset| first.plus_days(offset)).collect()
}

#[component]
fn Planner(reading: Reading, day: Date, now: Option<u16>, on_open: EventHandler<Item>) -> Element {
    let plan = plan_day(day, now, &reading.items);
    rsx! {
        div { class: "flex flex-col gap-1",
            p { class: "text-sm text-muted-foreground", "{duration_short(u32::try_from(plan.planned).unwrap_or(0))} planned · {duration_short(plan.free)} free" }
            for title in plan.all_day.clone() {
                div { key: "{title}", class: "rounded-lg bg-muted px-3 py-1 text-sm", "{title}" }
            }
            if plan.all_day.is_empty() && !plan.timeline.iter().any(|slot| matches!(slot, Slot::Item { .. })) {
                p { class: "py-16 text-center text-[15px] text-muted-foreground", "Nothing planned. A clear day." }
            }
            for (at , slot) in plan.timeline.clone().into_iter().enumerate() {
                match slot {
                    Slot::Item { key, start, end } => {
                        let item = reading.find(&key).cloned();
                        let across = grid::DayPlan::now_within(now, start, end);
                        rsx! {
                            if let Some(item) = item {
                                button {
                                    key: "{at}-{key}",
                                    class: "relative flex items-center gap-3 rounded-lg border-l-4 px-3 py-2 text-left {tone(item.color)}",
                                    onclick: {
                                        let item = item.clone();
                                        move |_| on_open.call(item.clone())
                                    },
                                    span { class: "w-24 text-xs", "{clock12(start)} - {clock12(end)}" }
                                    span { class: "flex-1 text-[15px]", "{item.title}" }
                                    if item.is_read_only() {
                                        span { class: "text-xs opacity-70", "read-only" }
                                    }
                                    // Now, inside this item: a rose bar along its bottom edge, as far
                                    // along as the item is. (A line across the block read as a
                                    // strikethrough of its title.)
                                    if let Some(fraction) = across {
                                        span { class: "pointer-events-none absolute bottom-0 left-0 h-0.5 rounded-full bg-rose-400", title: "Now", style: "width: {fraction * 100.0}%" }
                                    }
                                }
                            }
                        }
                    }
                    Slot::Free { start, end } => rsx! {
                        div { key: "{at}-free", class: "px-3 py-1 text-xs text-muted-foreground", "{clock12(start)} - {clock12(end)} · {duration_short(u32::from(end - start))} free" }
                    },
                    Slot::Now(at_minute) => rsx! {
                        div { key: "{at}-now", class: "flex items-center gap-2 text-xs text-rose-400",
                            span { class: "h-px flex-1 bg-rose-400" }
                            "Now {clock12(at_minute)}"
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn TimeGrid(
    reading: Reading,
    days: Vec<Date>,
    tray: Vec<(String, String)>,
    now: Option<u16>,
    held: Signal<Option<Held>>,
    on_release: EventHandler<(Date, f64)>,
    on_open: EventHandler<Item>,
) -> Element {
    let dragging = held.read().is_some();
    let first = days.first().copied().unwrap_or(reading.zone_today);
    let bars = chips(
        first,
        u8::try_from(days.len()).unwrap_or(1),
        &reading.items.iter().filter(|item| item.all_day).cloned().collect::<Vec<_>>(),
    );
    rsx! {
        div { class: "flex flex-col gap-2",
            if !bars.is_empty() {
                div { class: "flex flex-col gap-1",
                    for bar in bars {
                        if let Some(item) = reading.find(&bar.key).cloned() {
                            button {
                                key: "{bar.key}",
                                class: "truncate rounded border-l-4 px-2 py-0.5 text-left text-xs {tone(item.color)}",
                                style: "margin-left: calc({bar.start_col} * 100% / {days.len()}); width: calc({bar.span} * 100% / {days.len()})",
                                onclick: { let item = item.clone(); move |_| on_open.call(item.clone()) },
                                "{item.title}"
                            }
                        }
                    }
                }
            }
            if !tray.is_empty() {
                div { class: "flex flex-wrap items-center gap-2 text-xs",
                    span { class: "text-muted-foreground", "To place" }
                    for (id , title) in tray.clone() {
                        span {
                            key: "{id}",
                            class: "cursor-grab rounded-full border border-border px-2 py-0.5",
                            onmousedown: move |_| held.set(Some(Held::Tray { todo: id.clone() })),
                            "{title}"
                        }
                    }
                }
            }
            div { class: "flex overflow-x-auto rounded-xl border border-border", onmouseleave: move |_| held.set(None),
                div { class: "w-12 shrink-0 text-right text-[10px] text-muted-foreground",
                    div { class: "h-6" }
                    for hour in 0..24u16 {
                        div { key: "{hour}", style: "height: 60px", "{clock12(hour * 60)}" }
                    }
                }
                for day in days.clone() {
                    div { key: "{day}", class: "min-w-32 flex-1 border-l border-border",
                        div { class: "h-6 text-center text-xs text-muted-foreground", "{weekday_short(day.weekday())} {day.day()}" }
                        div {
                            class: "relative",
                            style: "height: 1440px",
                            "data-day": "{day}",
                            onmouseup: move |event| on_release.call((day, event.element_coordinates().y)),
                            for hour in 1..24u16 {
                                div { key: "{hour}", class: "absolute inset-x-0 border-t border-border/40", style: "top: {hour * 60}px" }
                            }
                            for block in blocks(day, &reading.items) {
                                if let Some(item) = reading.find(&block.key).cloned() {
                                    div {
                                        key: "{block.key}",
                                        class: "absolute overflow-hidden rounded border-l-4 px-1 text-xs {tone(item.color)}",
                                        class: if dragging { "pointer-events-none" } else { "cursor-grab" },
                                        style: "top: {block.top}px; height: {block.height}px; left: calc({block.column} * 100% / {block.cluster}); width: calc(100% / {block.cluster})",
                                        onmousedown: {
                                            let (key, editable) = (item.key.clone(), plan::can_edit(&item));
                                            // From its start, also where this is a later day's part of it.
                                            let above = Moment::new(day, block.top).minutes_after(item.start);
                                            move |event| {
                                                if editable {
                                                    held.set(Some(Held::Item { key: key.clone(), grab: Grab::Move { offset: above + event.element_coordinates().y.round() as i64 } }));
                                                }
                                            }
                                        },
                                        onclick: { let item = item.clone(); move |_| if item.is_read_only() { on_open.call(item.clone()) } },
                                        span { class: "block truncate", "{item.title}" }
                                        if plan::can_resize(&item, day) {
                                            span {
                                                class: "absolute inset-x-0 bottom-0 h-1.5 cursor-ns-resize",
                                                "aria-label": "Resize",
                                                onmousedown: {
                                                    let key = item.key.clone();
                                                    move |event| {
                                                        event.stop_propagation();
                                                        held.set(Some(Held::Item { key: key.clone(), grab: Grab::Resize }));
                                                    }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(minute) = now {
                                if day == reading.zone_today {
                                    div { class: "absolute inset-x-0 h-px bg-rose-400", style: "top: {minute}px" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Month(reading: Reading, anchor: Date, on_open: EventHandler<Item>, on_day: EventHandler<Date>) -> Element {
    rsx! {
        div { class: "flex flex-col rounded-xl border border-border",
            for week in month_weeks(anchor) {
                div { key: "{week}", class: "relative grid grid-cols-7 border-b border-border last:border-b-0", style: "min-height: 6.5rem",
                    for offset in 0..7i64 {
                        if let Some(day) = week.plus_days(offset) {
                            button {
                                key: "{day}",
                                class: if day.month() == anchor.month() { "border-l border-border p-1 text-left text-xs first:border-l-0" } else { "border-l border-border p-1 text-left text-xs text-muted-foreground/50 first:border-l-0" },
                                onclick: move |_| on_day.call(day),
                                span { class: if day == reading.zone_today { "rounded-full bg-primary px-1.5 text-primary-foreground" } else { "" }, "{day.day()}" }
                            }
                        }
                    }
                    div { class: "pointer-events-none absolute inset-x-0 top-6 flex flex-col gap-0.5",
                        for bar in chips(week, 7, &reading.items) {
                            if let Some(item) = reading.find(&bar.key).cloned() {
                                button {
                                    key: "{bar.key}",
                                    class: "pointer-events-auto absolute truncate rounded px-1 text-left text-[11px] {tone(item.color)}",
                                    style: "top: calc({bar.track} * 1.1rem); left: calc({bar.start_col} * 100% / 7); width: calc({bar.span} * 100% / 7)",
                                    onclick: { let item = item.clone(); move |_| on_open.call(item.clone()) },
                                    "{item.title}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Editor(item: Item, on_close: EventHandler<()>, on_delete: EventHandler<()>) -> Element {
    let span = if item.all_day {
        "All day".to_string()
    } else {
        format!("{} - {}", clock12(item.start.minute), clock12(item.end.minute))
    };
    let what = match &item.source {
        Source::Todo => "A to-do in time",
        Source::Event { series: Some(_), .. } => "Repeats",
        _ => "",
    };
    rsx! {
        Dialog { title: item.title.clone(), on_close,
            p { class: "text-sm text-muted-foreground", "{kit::format::date_short(item.start.date)} · {span}" }
            if !what.is_empty() {
                p { class: "text-sm text-muted-foreground", "{what}" }
            }
            button { class: "mt-3 text-sm text-rose-400", onclick: move |_| on_delete.call(()), if item.source == Source::Todo { "Take out of the calendar" } else { "Delete" } }
        }
    }
}

#[component]
fn ScopeChoice(deleting: bool, on_close: EventHandler<()>, on_choose: EventHandler<Scope>) -> Element {
    let title = if deleting { "Delete which events?" } else { "Change which events?" };
    rsx! {
        Dialog { title: title.to_string(), on_close,
            div { class: "flex flex-col gap-2",
                for (scope , label) in SCOPES {
                    button { key: "{label}", class: "rounded-lg border border-border px-3 py-2 text-left text-sm", onclick: move |_| on_choose.call(scope), "{label}" }
                }
            }
        }
    }
}

#[component]
fn Dialog(title: String, on_close: EventHandler<()>, children: Element) -> Element {
    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4", onclick: move |_| on_close.call(()),
            div { class: "w-full max-w-sm rounded-2xl bg-popover p-4 text-foreground shadow-xl", onclick: move |event| event.stop_propagation(),
                h2 { class: "pb-2 text-[17px] font-semibold", "{title}" }
                {children}
            }
        }
    }
}

#[cfg(test)]
mod tests;
