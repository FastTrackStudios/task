//! Today: the one list of what is due now, in the one order `today` decides
//! (overdue loudest), what I am waiting on, the clock that is running, and
//! today's events; and how many captures wait in the inbox.
//!
//! Ported from old Task's `home.rs` and `now_block.rs` (PARITY `ui.today.*`).
//! The order, the sections and the counts are `today`'s; this crate only
//! turns them into rows ([`shown`], a pure function) and draws them.
//!
//! **Handed in:** [`TodayServices`], and `kit::KitProvider` above it. The
//! stores live in a hook outside reactive state; one signal holds what is
//! drawn and is set only when it changed.

use std::{cell::RefCell, rc::Rc};

use capture::{CaptureList, CapturesRef};
use dioxus::prelude::*;
use event::{Calendar, EventsRef};
use kit::{
    environment::{Environment, use_environment, use_second_tick},
    format::{clock12, fmt_hms},
    signals::{same_handle, set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::{Check, Circle, Inbox as InboxIcon};
use time::{Date, Instant, Zone, Zones};
use timer::{For, TimerLog, TimersRef};
use todo::{TodoAction, TodoId, TodoList, TodosRef};

/// What Today reads and writes, handed in by the app.
#[derive(Clone)]
pub struct TodayServices {
    pub todos: TodosRef,
    pub timers: TimersRef,
    pub captures: CapturesRef,
    pub events: EventsRef,
}

impl PartialEq for TodayServices {
    fn eq(&self, other: &TodayServices) -> bool {
        same_handle(&self.todos, &other.todos)
            && same_handle(&self.timers, &other.timers)
            && same_handle(&self.captures, &other.captures)
            && same_handle(&self.events, &other.events)
    }
}

/// One to-do in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// "3d late" for overdue work, which is drawn loudest.
    pub late: Option<String>,
    pub moving: bool,
    pub high: bool,
}

/// One event today.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub id: String,
    pub title: String,
    /// "9:30 AM", or "All day".
    pub at: String,
    /// The app that owns it, when it is another app's.
    pub app: Option<String>,
}

/// The running clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub title: String,
    pub started: Instant,
}

/// Everything Today draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub badge: usize,
    pub overdue: usize,
    pub queue: Vec<Row>,
    pub waiting: Vec<(String, i64)>,
    pub running: Option<Running>,
    pub events: Vec<EventRow>,
}

/// "3d late", "2w late".
pub fn late_words(days: i64) -> String {
    match days {
        ..=0 => "late".to_string(),
        1..=13 => format!("{days}d late"),
        _ => format!("{}w late", days / 7),
    }
}

/// Today as rows, from the stores.
pub fn shown(
    todos: &TodoList,
    captures: &CaptureList,
    log: &TimerLog,
    calendar: &Calendar,
    now: Instant,
    zone: &Zone,
    zones: &impl Zones,
) -> Shown {
    let day = now
        .utc()
        .map_or_else(|| Date::from_days(0).expect("the epoch"), |_| zoned_date(now, zone, zones));
    let clock = today::Clock {
        today: day,
        now,
        zone: zone.clone(),
        zones,
    };
    let today = today::today(todos, captures, log, calendar, &clock);
    let title_of = |on: &For| match on {
        For::Todo(id) => todos.get(&TodoId(id.clone())).map(|todo| todo.title.clone()),
        _ => None,
    };
    Shown {
        badge: today.badge,
        overdue: today.overdue,
        queue: today
            .queue
            .iter()
            .map(|todo| Row {
                id: todo.id.0.clone(),
                title: todo.title.clone(),
                late: todo.due.filter(|due| *due < day).map(|due| late_words(day.days_after(due))),
                moving: log.in_progress(&For::Todo(todo.id.0.clone())),
                high: todo.priority.rank() <= todo::Priority::High.rank(),
            })
            .collect(),
        waiting: today.waiting.iter().map(|(todo, days)| (todo.title.clone(), *days)).collect(),
        running: today.running.as_ref().map(|entry| Running {
            title: if entry.description.is_empty() {
                title_of(&entry.on).unwrap_or_default()
            } else {
                entry.description.clone()
            },
            started: entry.start,
        }),
        events: today
            .events
            .iter()
            .map(|shown| EventRow {
                id: shown.id.0.clone(),
                title: shown.event.title.clone(),
                at: match &shown.event.when {
                    time::When::AllDay { .. } => "All day".to_string(),
                    time::When::Timed { start, .. } => {
                        let at = start.local().time;
                        clock12(u16::try_from(at.seconds_since_midnight() / 60).unwrap_or(0))
                    }
                },
                app: shown.event.app.as_ref().map(|app| app.app.clone()),
            })
            .collect(),
    }
}

fn zoned_date(now: Instant, zone: &Zone, zones: &impl Zones) -> Date {
    zones
        .offset_at(zone, now)
        .map(|offset| time::Zoned::new(now, zone.clone(), offset).date())
        .unwrap_or_else(|| now.utc().map(|at| at.date).expect("a date"))
}

#[derive(Default)]
struct Session {
    todos: TodoList,
    captures: CaptureList,
    log: TimerLog,
    calendar: Calendar,
}

impl Session {
    fn shown(&self, environment: &Environment) -> Shown {
        shown(
            &self.todos,
            &self.captures,
            &self.log,
            &self.calendar,
            environment.now(),
            &environment.zone(),
            environment,
        )
    }
}

/// The Today screen. `on_open_inbox` goes to the inbox's deck; `on_open`
/// opens a to-do.
#[component]
pub fn TodayView(services: TodayServices, on_open_inbox: EventHandler<()>, on_open: EventHandler<String>) -> Element {
    use capture::Captures as _;
    use event::Events as _;
    use timer::Timers as _;
    use todo::Todos as _;
    let environment = use_environment();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let first = use_hook(|| {
        let mut held = session.borrow_mut();
        held.todos = services.todos.list();
        held.captures = services.captures.list();
        held.log = services.timers.log();
        held.calendar = services.events.calendar();
        held.shown(&environment)
    });
    let mut drawn = use_signal(|| first.clone());
    let redraw = {
        let (session, environment) = (session.clone(), environment.clone());
        move || {
            let next = session.borrow().shown(&environment);
            set_if_changed(&mut drawn, next);
        }
    };
    let (mut r1, mut r2, mut r3, mut r4) = (redraw.clone(), redraw.clone(), redraw.clone(), redraw);
    let (s1, s2, s3, s4) = (session.clone(), session.clone(), session.clone(), session.clone());
    let (a, b, c, d) = (services.clone(), services.clone(), services.clone(), services.clone());
    use_feed(
        move || a.todos.changes(),
        move |list| {
            s1.borrow_mut().todos = list;
            r1();
        },
    );
    use_feed(
        move || b.timers.changes(),
        move |log| {
            s2.borrow_mut().log = log;
            r2();
        },
    );
    use_feed(
        move || c.captures.changes(),
        move |list| {
            s3.borrow_mut().captures = list;
            r3();
        },
    );
    use_feed(
        move || d.events.changes(),
        move |calendar| {
            s4.borrow_mut().calendar = calendar;
            r4();
        },
    );

    let now = drawn.read().clone();
    rsx! {
        div { class: "mx-auto flex w-full max-w-3xl flex-col gap-4 px-4 pt-5 pb-8 sm:px-8",
            h1 { class: "text-xl font-semibold", "Today" }
            if now.badge > 0 {
                button {
                    class: "flex items-center gap-2 rounded-xl border border-border bg-card px-3 py-2 text-left text-sm",
                    onclick: move |_| on_open_inbox.call(()),
                    InboxIcon { size: 16 }
                    "{now.badge} to process in the inbox"
                }
            }
            if let Some(running) = now.running.clone() {
                NowBlock { running }
            }
            if now.overdue > 0 {
                p { class: "text-sm font-semibold text-rose-400", "{now.overdue} overdue" }
            }
            if now.queue.is_empty() {
                p { class: "py-12 text-center text-[15px] text-muted-foreground", "Nothing due. Enjoy it." }
            }
            ul { class: "flex flex-col",
                for row in now.queue.clone() {
                    QueueRow { key: "{row.id}", services: services.clone(), row, on_open }
                }
            }
            if !now.events.is_empty() {
                section { class: "flex flex-col gap-1",
                    h2 { class: "text-xs font-medium uppercase tracking-wide text-muted-foreground", "Events" }
                    for event in now.events.clone() {
                        div { key: "{event.id}", class: "flex items-center gap-3 text-sm",
                            span { class: "w-20 text-muted-foreground", "{event.at}" }
                            span { "{event.title}" }
                            if let Some(app) = event.app.clone() {
                                span { class: "text-xs text-muted-foreground", "{app}" }
                            }
                        }
                    }
                }
            }
            if !now.waiting.is_empty() {
                section { class: "flex flex-col gap-1",
                    h2 { class: "text-xs font-medium uppercase tracking-wide text-muted-foreground", "Waiting" }
                    for (title , days) in now.waiting.clone() {
                        div { key: "{title}", class: "flex items-center gap-3 text-sm",
                            span { "{title}" }
                            span { class: "text-xs text-amber-400", "{days}d" }
                        }
                    }
                }
            }
        }
    }
}

/// The running clock, counting.
#[component]
fn NowBlock(running: Running) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let elapsed = environment.now().0 - running.started.0;
    rsx! {
        div { class: "flex items-center justify-between rounded-xl border border-sky-500/40 bg-sky-500/10 px-3 py-2",
            span { class: "text-sm", "{running.title}" }
            span { class: "font-mono text-sm", "{fmt_hms(elapsed)}" }
        }
    }
}

#[component]
fn QueueRow(services: TodayServices, row: Row, on_open: EventHandler<String>) -> Element {
    use todo::Todos as _;
    let environment = use_environment();
    let mut toasts = use_toasts();
    let id = row.id.clone();
    let tone = if row.late.is_some() { "text-rose-400 font-medium" } else { "" };
    rsx! {
        li { class: "flex items-center gap-3 rounded-lg px-2 py-2 hover:bg-muted/50",
            button {
                "aria-label": "Complete",
                onclick: {
                    let id = id.clone();
                    move |_| {
                        let Some(before) = services.todos.get(TodoId(id.clone())) else { return };
                        let action = TodoAction::Complete { id: before.id.clone(), on: environment.today() };
                        let undo = services.todos.list().undo_of(&action);
                        match services.todos.execute(action) {
                            Ok(()) => {
                                let back = services.clone();
                                let title = format!("Completed: {}", before.title);
                                // The row is gone by the time it is tapped.
                                toasts.show(&title, None, Some(Callback::leak(move |()| {
                                    if let Some(undo) = &undo {
                                        let _ = back.todos.execute(back.todos.list().undo_over(undo));
                                    }
                                })));
                            }
                            Err(why) => toasts.show("Could not do that", Some(&why.to_string()), None),
                        }
                    }
                },
                if row.moving { Check { size: 18 } } else { Circle { size: 18 } }
            }
            button { class: "min-w-0 flex-1 truncate text-left text-[15px] {tone}", onclick: move |_| on_open.call(id.clone()), "{row.title}" }
            if let Some(late) = row.late.clone() {
                span { class: "text-xs font-semibold text-rose-400", "{late}" }
            }
        }
    }
}

#[cfg(test)]
mod tests;
