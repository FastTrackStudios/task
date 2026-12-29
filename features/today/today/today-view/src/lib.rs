//! Today: the one list of what is due now, in the one order `today` decides
//! (overdue loudest), the one thing most worth doing, what I am waiting on,
//! the clock that is running, and today's events; and how many captures wait
//! in the inbox.
//!
//! Ported from old Task's `home.rs`, `suggested.rs` and `now_block.rs`
//! (PARITY `ui.today.*`). The order, the sections, the counts and the
//! suggestion are `today`'s; [`shown`] turns them into rows, a pure function,
//! and what is here draws them. It is worked out again when a document
//! changes and every minute, so nothing on it is yesterday's.
//!
//! **Handed in:** [`TodayServices`], and `kit::KitProvider` above it. The
//! stores live in a hook outside reactive state; one signal holds what is
//! drawn and is set only when it changed.

use std::{cell::RefCell, rc::Rc};

use capture::CapturesRef;
use dioxus::prelude::*;
use event::EventsRef;
use kit::{
    check::CheckCircle,
    device::use_device,
    environment::{Environment, use_environment, use_minute, use_second_tick},
    format::fmt_hms,
    loaded::{Loaded, use_loaded},
    section_header::{More, SectionHeader},
    signals::{same_handle, set_if_changed, use_feed},
    states::LoadingState,
    toast::{Toasts, Undo, use_toasts},
};
use lucide_dioxus::{AlarmClock, ArrowRight, CalendarCheck, Check, Inbox as InboxIcon, Play, Sparkles, Square, X};
use time::{Date, Instant};
use timer::{EntryId, For, TimerAction, TimersRef};
use todo::{TodoAction, TodoId, TodosRef};

pub mod shown;

use shown::{EventRow, MAX_QUEUE, Phase, Row, Running, Shown, Step, Stores, Suggested, WaitingRow, Why, declined_on, declining, shown};

/// Where a device keeps the suggestions set aside today.
const DECLINED_KEY: &str = "task.suggested.declined";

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

/// What is behind the page: the stores as last heard, and what was set aside
/// (as the device keeps it).
struct Session {
    stores: Stores,
    declined: String,
}

impl Session {
    fn shown(&self, environment: &Environment) -> Shown {
        let declined = declined_on(&self.declined, environment.today());
        shown(&self.stores, &declined, environment.now(), &environment.zone(), environment)
    }
}

/// The Today screen. `on_open_inbox` goes to the inbox; `on_open` opens a
/// to-do. The others lead to the calendar, the timer and the whole list; a
/// row whose way is not given is not a button.
#[component]
pub fn TodayView(
    services: TodayServices,
    on_open_inbox: EventHandler<()>,
    on_open: EventHandler<String>,
    #[props(default)] on_open_calendar: Option<EventHandler<()>>,
    #[props(default)] on_open_timer: Option<EventHandler<()>>,
    /// To all the to-dos, from "N more". Without it the rest unfolds here.
    #[props(default)]
    on_open_todos: Option<EventHandler<()>>,
) -> Element {
    use capture::Captures as _;
    use event::Events as _;
    use timer::Timers as _;
    use todo::Todos as _;
    let environment = use_environment();
    let device = use_device();
    let toasts = use_toasts();
    let loaded = use_loaded();
    let session = use_hook(|| {
        Rc::new(RefCell::new(Session {
            stores: Stores {
                todos: services.todos.list(),
                captures: services.captures.list(),
                log: services.timers.log(),
                calendar: services.events.calendar(),
            },
            declined: device.get(DECLINED_KEY).unwrap_or_default(),
        }))
    });
    let mut drawn = use_signal(|| session.borrow().shown(&environment));
    let redraw = {
        let (session, environment) = (session.clone(), environment.clone());
        use_callback(move |()| {
            let next = session.borrow().shown(&environment);
            set_if_changed(&mut drawn, next);
        })
    };
    // A minute passes: an event begins, a to-do is due, it is tomorrow.
    let minute = use_minute();
    use_effect(move || {
        let _ = minute();
        redraw.call(());
    });
    let (s1, s2, s3, s4) = (session.clone(), session.clone(), session.clone(), session.clone());
    let (a, b, c, d) = (services.clone(), services.clone(), services.clone(), services.clone());
    use_feed(
        move || a.todos.changes(),
        move |list| {
            s1.borrow_mut().stores.todos = list;
            redraw.call(());
        },
    );
    use_feed(
        move || b.timers.changes(),
        move |log| {
            s2.borrow_mut().stores.log = log;
            redraw.call(());
        },
    );
    use_feed(
        move || c.captures.changes(),
        move |list| {
            s3.borrow_mut().stores.captures = list;
            redraw.call(());
        },
    );
    use_feed(
        move || d.events.changes(),
        move |calendar| {
            s4.borrow_mut().stores.calendar = calendar;
            redraw.call(());
        },
    );

    let not_now = {
        let (session, environment) = (session.clone(), environment.clone());
        move |key: String| {
            let kept = declining(&session.borrow().declined, environment.today(), &key);
            device.set(DECLINED_KEY, &kept);
            session.borrow_mut().declined = kept;
            redraw.call(());
        }
    };
    let take = {
        let (services, environment) = (services.clone(), environment.clone());
        move |suggested: Suggested| match suggested.step {
            Step::Start(id) => start(&services, &environment, toasts, id, suggested.title),
            Step::Done(id) => complete(&services, environment.today(), toasts, id),
            Step::Process => on_open_inbox.call(()),
        }
    };
    let stop = {
        let (services, environment) = (services.clone(), environment.clone());
        move |()| stop(&services, environment.now(), toasts)
    };
    let done = {
        let (services, environment) = (services.clone(), environment.clone());
        move |id: String| complete(&services, environment.today(), toasts, id)
    };

    let now = drawn.read().clone();
    let to_process = now.to_process();
    let loading = loaded == Loaded::Loading;
    if now.is_bare() {
        return rsx! {
            div { class: "mx-auto flex w-full max-w-3xl flex-col pt-1 pb-8 md:pt-6", "data-testid": "today",
                TodayHeader { date: now.date }
                div { class: "px-4",
                    if loading {
                        LoadingState { rows: 3 }
                    } else {
                        p { class: "py-24 text-center text-[15px] text-muted-foreground", "Nothing due. Enjoy it." }
                    }
                }
            }
        };
    }
    // Two columns where there is room for them and something for each: what to
    // do, and the day beside it.
    let wide = !now.events.is_empty();
    let page = if wide { "max-w-3xl lg:max-w-6xl" } else { "max-w-3xl" };
    let grid = if wide {
        "lg:grid lg:grid-cols-[minmax(0,1fr)_21rem] lg:grid-rows-[auto_1fr] lg:gap-x-10"
    } else {
        ""
    };
    let first = now.running.is_some() || now.suggested.is_some() || to_process.is_some();
    rsx! {
        div { class: "mx-auto flex w-full flex-col pt-1 pb-8 md:pt-6 {page}", "data-testid": "today",
            TodayHeader { date: now.date }
            div { class: "flex flex-col items-stretch gap-6 px-4 lg:items-start {grid}",
                if first {
                    div { class: "flex w-full min-w-0 flex-col gap-4 lg:col-start-1",
                        if let Some(running) = now.running {
                            NowBlock { running, on_open: on_open_timer, on_stop: stop }
                        }
                        if let Some(suggested) = now.suggested {
                            SuggestedCard { suggested, on_open, on_take: take, on_not_now: not_now }
                        }
                        if let Some(count) = to_process {
                            ToProcess { count, on_open: on_open_inbox }
                        }
                    }
                }
                if wide {
                    div { class: "w-full min-w-0 lg:col-start-2 lg:row-span-2 lg:row-start-1",
                        Events { events: now.events, on_open: on_open_calendar }
                    }
                }
                div { class: "flex w-full min-w-0 flex-col gap-6 lg:col-start-1",
                    Queue { rows: now.queue, overdue: now.overdue, loading, on_done: done, on_open, on_more: on_open_todos }
                    if !now.waiting.is_empty() {
                        Waiting { rows: now.waiting, on_open }
                    }
                }
            }
        }
    }
}

/// Complete the to-do, and offer to take it back.
fn complete(services: &TodayServices, today: Date, mut toasts: Toasts, id: String) {
    use todo::Todos as _;
    let Some(before) = services.todos.get(TodoId(id)) else {
        return;
    };
    let action = TodoAction::Complete {
        id: before.id.clone(),
        on: today,
    };
    match services.todos.execute(action) {
        Ok(()) => {
            let title = format!("Completed: {}", before.title);
            let todos = services.todos.clone();
            let undo = Undo::new(move || {
                let _ = todos.execute(TodoAction::Replace { todo: before.clone() });
            });
            toasts.show(&title, None, Some(undo));
        }
        Err(why) => toasts.show("Could not do that", Some(&why.to_string()), None),
    }
}

/// Start the clock on the to-do, in place of the one that runs.
fn start(services: &TodayServices, environment: &Environment, mut toasts: Toasts, id: String, title: String) {
    use timer::Timers as _;
    let action = TimerAction::Switch {
        id: EntryId(environment.new_id()),
        at: environment.now(),
        description: title,
        on: For::Todo(id),
    };
    if let Err(why) = services.timers.execute(action) {
        toasts.show("Could not start a timer", Some(&why.to_string()), None);
    }
}

/// Stop the clock that runs.
fn stop(services: &TodayServices, at: Instant, mut toasts: Toasts) {
    use timer::Timers as _;
    if let Err(why) = services.timers.execute(TimerAction::Stop { at }) {
        toasts.show("Could not stop the timer", Some(&why.to_string()), None);
    }
}

/// The page's name, and the day it is about.
#[component]
fn TodayHeader(date: String) -> Element {
    rsx! {
        SectionHeader { title: "Today", more: More::Settings }
        p { class: "-mt-2 px-5 pb-4 text-[15px] text-muted-foreground", "{date}" }
    }
}

/// A heading over a list.
#[component]
fn ListName(name: String, #[props(default)] count: usize, #[props(default)] alarm: Option<String>) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 px-2 pb-1",
            h2 { class: "text-xs font-semibold uppercase tracking-wider text-muted-foreground", "{name}" }
            if count > 0 {
                span { class: "rounded-full bg-foreground/[0.08] px-1.5 text-[11px] font-medium tabular-nums text-muted-foreground", "{count}" }
            }
            if let Some(alarm) = alarm {
                span { class: "ml-auto text-xs font-semibold text-rose-400", "{alarm}" }
            }
        }
    }
}

/// The running clock, counting, with Stop. A tap on it opens the timer.
#[component]
fn NowBlock(running: Running, on_open: Option<EventHandler<()>>, on_stop: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex min-h-14 items-center gap-3 rounded-2xl border border-sky-500/40 bg-sky-500/10 pl-4 pr-2", "data-testid": "now",
            button {
                r#type: "button",
                class: "flex min-h-14 min-w-0 flex-1 items-center gap-3 text-left",
                disabled: on_open.is_none(),
                onclick: move |_| {
                    if let Some(open) = on_open {
                        open.call(());
                    }
                },
                span { class: "relative flex size-2 shrink-0",
                    span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
                    span { class: "relative inline-flex size-2 rounded-full bg-sky-400" }
                }
                span { class: "min-w-0 flex-1 truncate text-[15px] font-medium text-foreground", "{running.title}" }
                Counting { started: running.started }
            }
            button {
                r#type: "button",
                class: "flex size-11 shrink-0 items-center justify-center rounded-full text-foreground/80 transition-colors hover:bg-rose-500/15 hover:text-rose-400 active:bg-rose-500/20",
                "aria-label": "Stop the timer",
                title: "Stop the timer",
                onclick: move |_| on_stop.call(()),
                Square { size: 16 }
            }
        }
    }
}

/// The digits: the only thing on the page drawn every second.
#[component]
fn Counting(started: Instant) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let seconds = (environment.now().0 - started.0).max(0);
    rsx! {
        span { class: "shrink-0 font-mono text-[15px] font-semibold tabular-nums text-sky-400", "{fmt_hms(seconds)}" }
    }
}

/// The one thing most worth doing now: a line saying why, one lifted surface
/// with the thing and its one action, and "Not now" out of the thumb's way.
#[component]
fn SuggestedCard(
    suggested: Suggested,
    on_open: EventHandler<String>,
    on_take: EventHandler<Suggested>,
    on_not_now: EventHandler<String>,
) -> Element {
    let icon = match suggested.why {
        Why::Planned | Why::InHand => rsx! { Play { size: 20 } },
        Why::Overdue => rsx! { AlarmClock { size: 20 } },
        Why::Inbox => rsx! { InboxIcon { size: 20 } },
        Why::DueToday => rsx! { CalendarCheck { size: 20 } },
    };
    let (action_icon, opens) = match &suggested.step {
        Step::Start(id) => (rsx! { Play { size: 14 } }, Some(id.clone())),
        Step::Done(id) => (rsx! { Check { size: 14 } }, Some(id.clone())),
        Step::Process => (rsx! { ArrowRight { size: 14 } }, None),
    };
    let key = suggested.key.clone();
    let taken = suggested.clone();
    let pressed = suggested.clone();
    rsx! {
        section { class: "flex flex-col gap-2", "aria-label": "Suggested", "data-testid": "suggested",
            div { class: "flex items-center gap-1.5 px-1 text-[13px] leading-5",
                span { class: "text-primary", Sparkles { size: 14 } }
                span { class: "font-medium text-foreground/90", "Suggested" }
                span { class: "text-muted-foreground/60", "·" }
                span { class: "min-w-0 flex-1 truncate text-muted-foreground", "{suggested.eyebrow}" }
                button {
                    r#type: "button",
                    class: "tap -mr-1 flex size-7 shrink-0 items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground active:bg-foreground/10",
                    "aria-label": "Not now",
                    title: "Not now",
                    onclick: move |_| on_not_now.call(key.clone()),
                    X { size: 15 }
                }
            }
            div { class: "relative isolate flex items-center gap-3.5 overflow-hidden rounded-2xl bg-gradient-to-br from-primary/[0.16] via-primary/[0.05] to-foreground/[0.02] p-4 shadow-[inset_0_0_0_1px_rgb(255_255_255/0.06),0_10px_30px_-18px_rgb(0_0_0/0.8)]",
                // A soft glow behind the icon: depth without a border.
                span { class: "pointer-events-none absolute -left-10 -top-12 -z-10 size-36 rounded-full bg-primary/25 blur-3xl" }
                span { class: "flex size-10 shrink-0 items-center justify-center rounded-xl bg-primary/15 text-primary shadow-[inset_0_0_0_1px_rgb(255_255_255/0.08)]",
                    {icon}
                }
                button {
                    r#type: "button",
                    class: "flex min-h-11 min-w-0 flex-1 flex-col justify-center text-left",
                    onclick: move |_| match opens.clone() {
                        Some(id) => on_open.call(id),
                        None => on_take.call(pressed.clone()),
                    },
                    span { class: "line-clamp-2 text-[16px] font-semibold leading-[22px] tracking-[-0.011em] text-foreground", "{suggested.title}" }
                    if !suggested.detail.is_empty() {
                        span { class: "mt-0.5 max-w-full truncate text-[13px] leading-[18px] text-muted-foreground", "{suggested.detail}" }
                    }
                }
                button {
                    r#type: "button",
                    class: "tap flex h-9 shrink-0 items-center gap-1.5 rounded-full bg-primary pl-3 pr-3.5 text-[13px] font-semibold text-primary-foreground shadow-[inset_0_1px_0_rgb(255_255_255/0.2),0_6px_16px_-6px_var(--primary)] transition-transform duration-150 active:scale-95",
                    onclick: move |_| on_take.call(taken.clone()),
                    {action_icon}
                    "{suggested.action}"
                }
            }
        }
    }
}

/// Captures not decided yet.
#[component]
fn ToProcess(count: usize, on_open: EventHandler<()>) -> Element {
    let words = if count == 1 {
        "1 capture to process".to_string()
    } else {
        format!("{count} captures to process")
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-14 items-center gap-3 rounded-2xl border border-primary/40 bg-primary/10 px-4 py-2 text-left transition-colors hover:bg-primary/15 active:bg-primary/20",
            onclick: move |_| on_open.call(()),
            span { class: "flex size-9 shrink-0 items-center justify-center rounded-xl bg-primary/20 text-primary", InboxIcon { size: 18 } }
            span { class: "min-w-0 flex-1 truncate text-[15px] font-semibold text-foreground", "{words}" }
            span { class: "text-muted-foreground", ArrowRight { size: 16 } }
        }
    }
}

/// What is due, the first [`MAX_QUEUE`] of it.
#[component]
fn Queue(
    rows: Vec<Row>,
    overdue: usize,
    /// The to-dos may only not have arrived, though something else has.
    loading: bool,
    on_done: EventHandler<String>,
    on_open: EventHandler<String>,
    on_more: Option<EventHandler<()>>,
) -> Element {
    let mut all = use_signal(|| false);
    if rows.is_empty() && loading {
        return rsx! { LoadingState { rows: 3 } };
    }
    if rows.is_empty() {
        return rsx! {
            p { class: "py-8 text-center text-[15px] text-muted-foreground", "Nothing due. Enjoy it." }
        };
    }
    let count = rows.len();
    let more = if all() { 0 } else { count.saturating_sub(MAX_QUEUE) };
    rsx! {
        section { "data-testid": "queue",
            ListName { name: "Due", count, alarm: (overdue > 0).then(|| format!("{overdue} overdue")) }
            ul { class: "flex flex-col",
                for row in rows.into_iter().take(count - more) {
                    QueueRow { key: "{row.id}", row, on_done, on_open }
                }
            }
            if more > 0 {
                button {
                    r#type: "button",
                    class: "flex min-h-11 items-center gap-1.5 px-2 text-[14px] font-medium text-muted-foreground hover:text-foreground active:text-foreground",
                    onclick: move |_| match on_more {
                        Some(on_more) => on_more.call(()),
                        None => all.set(true),
                    },
                    "{more} more"
                    ArrowRight { size: 14 }
                }
            }
        }
    }
}

#[component]
fn QueueRow(row: Row, on_done: EventHandler<String>, on_open: EventHandler<String>) -> Element {
    let (id, opened) = (row.id.clone(), row.id.clone());
    rsx! {
        li { class: "flex items-center gap-3 rounded-xl px-2 transition-colors hover:bg-accent/40",
            CheckCircle {
                label: "Complete {row.title}",
                running: row.moving,
                edge: row.edge,
                on_click: move |()| on_done.call(id.clone()),
            }
            button {
                r#type: "button",
                class: "flex min-h-12 min-w-0 flex-1 items-center gap-3 py-2 text-left",
                onclick: move |_| on_open.call(opened.clone()),
                span { class: "line-clamp-2 min-w-0 flex-1 text-[15px] leading-5 text-foreground [overflow-wrap:anywhere]", "{row.title}" }
                if let Some(late) = row.late {
                    span { class: "shrink-0 text-xs font-semibold tabular-nums text-rose-400", "{late}" }
                }
            }
        }
    }
}

/// Today's events, by the clock.
#[component]
fn Events(events: Vec<EventRow>, on_open: Option<EventHandler<()>>) -> Element {
    rsx! {
        section { "data-testid": "events",
            ListName { name: "Events" }
            ul { class: "flex flex-col gap-1",
                for event in events {
                    li { key: "{event.id}",
                        EventLine { event, on_open }
                    }
                }
            }
        }
    }
}

/// One event: its times, its colour, its name. One that is over steps back;
/// the one that is on is marked.
#[component]
fn EventLine(event: EventRow, on_open: Option<EventHandler<()>>) -> Element {
    let (look, current) = match event.phase {
        Phase::Past => ("opacity-50", None),
        Phase::Now => ("bg-foreground/[0.06]", Some("time")),
        Phase::Ahead => ("", None),
    };
    // Where it is, or whose it is.
    let about = if event.place.is_empty() { event.app } else { Some(event.place) };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-12 w-full items-stretch gap-3 rounded-xl px-2 py-1.5 text-left transition-colors enabled:hover:bg-accent/40 {look}",
            disabled: on_open.is_none(),
            "aria-current": current,
            onclick: move |_| {
                if let Some(open) = on_open {
                    open.call(());
                }
            },
            span { class: "flex w-[4.25rem] shrink-0 flex-col justify-center text-right text-[13px] leading-[18px] tabular-nums",
                span { class: "text-foreground", "{event.starts}" }
                if let Some(ends) = event.ends {
                    span { class: "text-muted-foreground", "{ends}" }
                }
            }
            span { class: "w-1 shrink-0 rounded-full {event.bar}" }
            span { class: "flex min-w-0 flex-1 flex-col justify-center",
                span { class: "line-clamp-2 text-[15px] leading-5 text-foreground [overflow-wrap:anywhere]", "{event.title}" }
                if let Some(about) = about {
                    span { class: "truncate text-[13px] leading-[18px] text-muted-foreground", "{about}" }
                }
            }
            if event.phase == Phase::Now {
                span { class: "shrink-0 self-center rounded-full bg-primary px-2 py-0.5 text-[11px] font-semibold text-primary-foreground", "Now" }
            }
        }
    }
}

/// What someone else has to do first, and for how long already.
#[component]
fn Waiting(rows: Vec<WaitingRow>, on_open: EventHandler<String>) -> Element {
    rsx! {
        section { "data-testid": "waiting",
            ListName { name: "Waiting", count: rows.len() }
            ul { class: "flex flex-col",
                for row in rows {
                    WaitingLine { key: "{row.id}", row, on_open }
                }
            }
        }
    }
}

#[component]
fn WaitingLine(row: WaitingRow, on_open: EventHandler<String>) -> Element {
    let id = row.id.clone();
    rsx! {
        li {
            button {
                r#type: "button",
                class: "flex min-h-12 w-full items-center gap-3 rounded-xl px-2 py-2 text-left transition-colors hover:bg-accent/40",
                onclick: move |_| on_open.call(id.clone()),
                span { class: "line-clamp-2 min-w-0 flex-1 text-[15px] leading-5 text-foreground [overflow-wrap:anywhere]", "{row.title}" }
                span { class: "shrink-0 text-xs font-medium tabular-nums text-amber-400", "{row.days}d" }
            }
        }
    }
}

#[cfg(test)]
mod tests;
