//! Today: the one list of what is due now, in the one order `today` decides
//! (overdue loudest), the one thing most worth doing, what I am waiting on,
//! the clock that is running, and today's events; and how many captures wait
//! in the inbox.
//!
//! Ported from old Task's `home.rs`, `suggested.rs` and `now_block.rs`
//! (PARITY `ui.today.*`). The order, the sections, the counts and the
//! suggestion are `today`'s; [`shown`] turns them into rows, a pure function,
//! and what is here draws them. It is worked out again when a document
//! changes and every minute, so nothing on it is yesterday's. What a tick on
//! a to-do means, its clock and its Undo included, is [`mod@finish`]'s.
//!
//! **A phone and a desk are one markup.** Below 768 px it is one list of rows
//! with hairlines: the inbox, what is late, now and next, what is to do. What
//! a phone leaves out is not hidden news: events that are over, the running
//! clock (the frame's own row has it) and a suggestion that its lists show
//! already. From there up it is the page with its blocks, in two columns
//! where there is room.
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
use lucide_dioxus::{AlarmClock, ArrowRight, CalendarCheck, Check, ChevronRight, Inbox as InboxIcon, Play, Sparkles, Square, Sun, X};
use time::Instant;
use timer::{EntryId, For, TimerAction, TimersRef};
use todo::{TodoId, TodosRef};

pub mod finish;
pub mod shown;

use finish::{Finish, finish};
use shown::{
    EventRow, Fact, MAX_LATE, MAX_QUEUE, Phase, Row, Running, Shown, Step, Stores, Suggested, WaitingRow, Why, declined_on, declining,
    left_out, parted, shown,
};

/// Where a device keeps the suggestions set aside today.
const DECLINED_KEY: &str = "task.suggested.declined";

/// What a row is pressed by. On a phone its words stand in one column over a
/// hairline that starts where they do; on a desk they stand side by side.
const ROW: &str = "flex min-h-[54px] min-w-0 flex-1 flex-col justify-center border-b border-foreground/7 py-2 pr-5 text-left md:min-h-12 md:flex-row md:items-center md:justify-start md:gap-3 md:border-0 md:pr-0";

/// A row's title: one line on a phone, up to two on a desk.
const TITLE: &str = "min-w-0 truncate text-[17px] leading-[22px] text-foreground md:line-clamp-2 md:whitespace-normal md:text-[15px] md:leading-5 md:[overflow-wrap:anywhere]";

/// The one line of facts under a title, on a phone.
const FACTS: &str = "min-w-0 truncate text-[14px] leading-5 tabular-nums text-foreground/45 md:hidden";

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
            Step::Done(id) => complete(&services, &environment, toasts, id),
            Step::Process => on_open_inbox.call(()),
        }
    };
    let stop = {
        let (services, environment) = (services.clone(), environment.clone());
        move |()| stop(&services, environment.now(), toasts)
    };
    let done = {
        let (services, environment) = (services.clone(), environment.clone());
        move |id: String| complete(&services, &environment, toasts, id)
    };

    let now = drawn.read().clone();
    let loading = loaded == Loaded::Loading;
    if now.is_bare() {
        return rsx! {
            div { class: "mx-auto flex w-full max-w-3xl flex-col pb-8 md:pt-6", "data-testid": "today",
                TodayHeader { date: now.date }
                if loading {
                    div { class: "px-5 pt-2 md:px-4 md:pt-0", LoadingState { rows: 3 } }
                } else {
                    NothingDue { alone: true, room: "md:py-24", on_open_todos }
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
    let first = now.running.is_some() || now.suggested.is_some() || now.badge > 0;
    let alone = now.is_bare_on_a_phone();
    // The day stands between what is late and what is to do on a phone
    // (`order-*`, and `contents` for what holds those two), and above or
    // beside them both on a desk.
    let day = if now.is_more_to_come() {
        "order-2 md:order-none"
    } else {
        "hidden md:block"
    };
    let suggests_inbox = now.suggests_inbox();
    rsx! {
        div { class: "mx-auto flex w-full flex-col pb-8 md:pt-6 {page}", "data-testid": "today",
            TodayHeader { date: now.date }
            div { class: "flex flex-col items-stretch md:gap-6 md:px-4 lg:items-start {grid}",
                if first {
                    div { class: "flex w-full min-w-0 flex-col md:gap-4 lg:col-start-1",
                        if let Some(running) = now.running {
                            NowBlock { running, on_open: on_open_timer, on_stop: stop }
                        }
                        if let Some(suggested) = now.suggested {
                            SuggestedCard { suggested, on_open, on_take: take, on_not_now: not_now }
                        }
                        if now.badge > 0 {
                            ToProcess { count: now.badge, said: suggests_inbox, on_open: on_open_inbox }
                        }
                    }
                }
                if wide {
                    div { class: "w-full min-w-0 lg:col-start-2 lg:row-span-2 lg:row-start-1 {day}",
                        Events { events: now.events, on_open: on_open_calendar }
                    }
                }
                div { class: "contents md:flex md:w-full md:min-w-0 md:flex-col md:gap-6 lg:col-start-1",
                    Queue {
                        rows: now.queue,
                        overdue: now.overdue,
                        loading,
                        alone,
                        on_done: done,
                        on_open,
                        on_open_todos,
                    }
                    if !now.waiting.is_empty() {
                        Waiting { rows: now.waiting, on_open, on_open_todos }
                    }
                }
            }
        }
    }
}

/// Complete the to-do, stop the clock if it ran on it, and offer to take both
/// back.
fn complete(services: &TodayServices, environment: &Environment, mut toasts: Toasts, id: String) {
    use timer::Timers as _;
    use todo::Todos as _;
    let refused = "Could not do that";
    let meant = finish(
        &services.todos.list(),
        &services.timers.log(),
        &TodoId(id),
        environment.now(),
        environment.today(),
    );
    let Finish {
        said,
        next,
        action,
        stop,
        back,
        resume,
    } = match meant {
        Ok(meant) => meant,
        Err(why) => return toasts.show(refused, Some(&why.to_string()), None),
    };
    if let Err(why) = services.todos.execute(action) {
        return toasts.show(refused, Some(&why.to_string()), None);
    }
    if let Some(stop) = stop {
        let _ = services.timers.execute(stop);
    }
    let (todos, timers) = (services.todos.clone(), services.timers.clone());
    let undo = Undo::new(move || {
        if let Some(back) = &back {
            let _ = todos.execute(todos.list().undo_over(back));
        }
        if let Some(resume) = &resume {
            let _ = timers.execute(resume.clone());
        }
    });
    toasts.show(&said, next.as_deref(), Some(undo));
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
    if let Err(why) = services.timers.execute(TimerAction::Stop { at, id: None, on: None }) {
        toasts.show("Could not stop the timer", Some(&why.to_string()), None);
    }
}

/// The page's name, and on a desk the day it is about.
#[component]
fn TodayHeader(date: String) -> Element {
    rsx! {
        SectionHeader { title: "Today", more: More::Settings }
        p { class: "-mt-2 hidden px-5 pb-4 text-[15px] text-muted-foreground md:block", "{date}" }
    }
}

/// A heading over a phone's rows.
#[component]
fn PhoneName(name: &'static str) -> Element {
    rsx! {
        h2 { class: "px-5 pt-5 pb-1 text-[15px] font-semibold text-foreground/50 md:hidden", "{name}" }
    }
}

/// A heading over a desk's list, with how many are in it.
#[component]
fn DeskName(name: &'static str, #[props(default)] count: usize, #[props(default)] alarm: Option<String>) -> Element {
    rsx! {
        div { class: "hidden items-center gap-2 px-2 pb-1 md:flex",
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

/// Nothing is due. On a phone with nothing else to show it is the page: one
/// symbol, one line, one way on. `room` is the air a desk gives it.
#[component]
fn NothingDue(alone: bool, room: &'static str, on_open_todos: Option<EventHandler<()>>) -> Element {
    let (place, words) = if alone {
        ("pt-[20vh] pb-10", "text-xl font-semibold text-foreground")
    } else {
        ("px-5 py-10", "text-[17px] text-foreground/45")
    };
    rsx! {
        div { class: "order-3 flex flex-col items-center gap-4 text-center md:order-none md:block md:px-4 {place} {room}",
            if alone {
                span { class: "text-foreground/35 md:hidden", Sun { size: 40, stroke_width: 1 } }
            }
            p { class: "md:text-[15px] md:font-normal md:text-muted-foreground {words}", "Nothing due. Enjoy it." }
            if let Some(open) = on_open_todos.filter(|_| alone) {
                button {
                    r#type: "button",
                    class: "mt-2 h-12 rounded-full bg-foreground/10 px-6 text-base font-semibold text-foreground active:opacity-60 md:hidden",
                    onclick: move |_| open.call(()),
                    "Go to to-dos"
                }
            }
        }
    }
}

/// The way to what a list leaves out.
#[component]
fn MoreRow(words: String, #[props(default)] inset: bool, on_press: EventHandler<()>) -> Element {
    // Where the words of the rows above it start, on a phone.
    let from = if inset { "pl-14" } else { "pl-5" };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-11 items-center gap-1.5 pr-5 text-[15px] font-medium text-foreground/60 active:opacity-60 md:px-2 md:text-[14px] md:text-muted-foreground md:hover:text-foreground md:active:text-foreground md:active:opacity-100 {from}",
            onclick: move |_| on_press.call(()),
            "{words}"
            ArrowRight { size: 14 }
        }
    }
}

/// The running clock on a desk, counting, with Stop. A tap on it opens the
/// timer. On a phone the frame shows it, on every page.
#[component]
fn NowBlock(running: Running, on_open: Option<EventHandler<()>>, on_stop: EventHandler<()>) -> Element {
    rsx! {
        div { class: "hidden min-h-14 items-center gap-3 rounded-2xl border border-sky-500/40 bg-sky-500/10 pl-4 pr-2 md:flex", "data-testid": "now",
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

/// The one thing most worth doing now, with its one action and "Not now" out
/// of the thumb's way. A desk lifts it, under a line that says why; a phone
/// has a row for it, and only when its lists do not show it already.
#[component]
fn SuggestedCard(
    suggested: Suggested,
    on_open: EventHandler<String>,
    on_take: EventHandler<Suggested>,
    on_not_now: EventHandler<String>,
) -> Element {
    let icon = match suggested.why {
        Why::Planned | Why::InHand => rsx! { Play { size: 20, class: "size-[22px] md:size-5" } },
        Why::Overdue => rsx! { AlarmClock { size: 20, class: "size-[22px] md:size-5" } },
        Why::Inbox => rsx! { InboxIcon { size: 20, class: "size-[22px] md:size-5" } },
        Why::DueToday => rsx! { CalendarCheck { size: 20, class: "size-[22px] md:size-5" } },
    };
    let (action_icon, opens) = match &suggested.step {
        Step::Start(id) => (rsx! { Play { size: 14 } }, Some(id.clone())),
        Step::Done(id) => (rsx! { Check { size: 14 } }, Some(id.clone())),
        Step::Process => (rsx! { ArrowRight { size: 14 } }, None),
    };
    let place = if suggested.listed { "hidden md:flex" } else { "flex" };
    let (key, same_key) = (suggested.key.clone(), suggested.key.clone());
    let taken = suggested.clone();
    let pressed = suggested.clone();
    rsx! {
        section { class: "flex-col md:gap-2 {place}", "aria-label": "Suggested", "data-testid": "suggested",
            div { class: "hidden items-center gap-1.5 px-1 text-[13px] leading-5 md:flex",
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
            div { class: "flex min-h-16 items-center gap-3.5 py-1.5 pl-5 pr-2 md:relative md:isolate md:min-h-0 md:overflow-hidden md:rounded-2xl md:bg-gradient-to-br md:from-primary/[0.16] md:via-primary/[0.05] md:to-foreground/[0.02] md:p-4 md:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.06),0_10px_30px_-18px_rgb(0_0_0/0.8)]",
                // A soft glow behind the icon: depth without a border.
                span { class: "pointer-events-none absolute -left-10 -top-12 -z-10 hidden size-36 rounded-full bg-primary/25 blur-3xl md:block" }
                span { class: "flex shrink-0 items-center justify-center text-lilac md:size-10 md:rounded-xl md:bg-primary/15 md:text-primary md:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.08)]",
                    {icon}
                }
                button {
                    r#type: "button",
                    class: "flex min-h-11 min-w-0 flex-1 flex-col justify-center text-left active:opacity-60 md:active:opacity-100",
                    onclick: move |_| match opens.clone() {
                        Some(id) => on_open.call(id),
                        None => on_take.call(pressed.clone()),
                    },
                    span { class: "line-clamp-2 text-[17px] leading-[22px] text-foreground md:text-[16px] md:font-semibold md:tracking-[-0.011em]", "{suggested.title}" }
                    span { class: FACTS, "{suggested.eyebrow}" }
                    if !suggested.detail.is_empty() {
                        span { class: "mt-0.5 hidden max-w-full truncate text-[13px] leading-[18px] text-muted-foreground md:block", "{suggested.detail}" }
                    }
                }
                button {
                    r#type: "button",
                    class: "tap flex h-9 shrink-0 items-center gap-1.5 rounded-full bg-foreground/10 pl-3 pr-3.5 text-[15px] font-semibold text-foreground active:opacity-60 md:bg-primary md:text-[13px] md:text-primary-foreground md:shadow-[inset_0_1px_0_rgb(255_255_255/0.2),0_6px_16px_-6px_var(--primary)] md:transition-transform md:duration-150 md:active:scale-95 md:active:opacity-100",
                    onclick: move |_| on_take.call(taken.clone()),
                    {action_icon}
                    "{suggested.action}"
                }
                button {
                    r#type: "button",
                    class: "-ml-2 flex size-11 shrink-0 items-center justify-center text-foreground/45 active:opacity-60 md:hidden",
                    "aria-label": "Not now",
                    onclick: move |_| on_not_now.call(same_key.clone()),
                    X { size: 20 }
                }
            }
        }
    }
}

/// Captures not decided yet: a row on a phone, a block on a desk, where it
/// stays away while the suggestion above it says the same (`said`).
#[component]
fn ToProcess(count: usize, said: bool, on_open: EventHandler<()>) -> Element {
    let words = if count == 1 {
        "1 capture to process".to_string()
    } else {
        format!("{count} captures to process")
    };
    let on_a_desk = if said { "md:hidden" } else { "" };
    rsx! {
        button {
            r#type: "button",
            "data-testid": "to-process",
            class: "flex min-h-14 w-full items-center gap-3.5 pl-5 pr-4 text-left active:bg-foreground/5 md:gap-3 md:rounded-2xl md:border md:border-primary/40 md:bg-primary/10 md:px-4 md:py-2 md:transition-colors md:hover:bg-primary/15 md:active:bg-primary/20 {on_a_desk}",
            onclick: move |_| on_open.call(()),
            span { class: "flex shrink-0 items-center justify-center text-lilac md:size-9 md:rounded-xl md:bg-primary/20 md:text-primary",
                InboxIcon { size: 18, class: "size-[22px] md:size-[18px]" }
            }
            span { class: "min-w-0 flex-1 truncate text-[17px] font-semibold tabular-nums text-foreground md:text-[15px]",
                span { class: "md:hidden", "{count} to process" }
                span { class: "hidden md:inline", "{words}" }
            }
            span { class: "text-foreground/35 md:hidden", ChevronRight { size: 20 } }
            span { class: "hidden text-muted-foreground md:block", ArrowRight { size: 16 } }
        }
    }
}

/// What is due: on a phone what is late and what is to do, each under its
/// name with the day between them; on a desk one list under one name.
#[component]
fn Queue(
    rows: Vec<Row>,
    overdue: usize,
    /// The to-dos may only not have arrived, though something else has.
    loading: bool,
    /// A phone has nothing else to show.
    alone: bool,
    on_done: EventHandler<String>,
    on_open: EventHandler<String>,
    on_open_todos: Option<EventHandler<()>>,
) -> Element {
    if rows.is_empty() && loading {
        return rsx! {
            div { class: "order-3 px-5 pt-5 md:order-none md:p-0", LoadingState { rows: 3 } }
        };
    }
    if rows.is_empty() {
        return rsx! {
            NothingDue { alone, room: "md:py-8", on_open_todos }
        };
    }
    let count = rows.len();
    let (late, due) = parted(rows);
    rsx! {
        section { class: "contents md:block", "data-testid": "queue",
            DeskName { name: "Due", count, alarm: (overdue > 0).then(|| format!("{overdue} overdue")) }
            if !late.is_empty() {
                Part { name: "Overdue", rows: late, on_done, on_open, on_open_todos }
            }
            if !due.is_empty() {
                Part { name: "To do", rows: due, on_done, on_open, on_open_todos }
            }
        }
    }
}

/// One part of what is due, the first few of it. The rest is on the page of
/// all the to-dos; where nothing leads there it unfolds here.
#[component]
fn Part(
    name: &'static str,
    rows: Vec<Row>,
    on_done: EventHandler<String>,
    on_open: EventHandler<String>,
    on_open_todos: Option<EventHandler<()>>,
) -> Element {
    let mut all = use_signal(|| false);
    let late = rows.first().is_some_and(|row| row.late.is_some());
    let (place, most) = if late {
        ("order-1 md:order-none", MAX_LATE)
    } else {
        ("order-3 md:order-none", MAX_QUEUE)
    };
    let count = rows.len();
    let more = if all() { 0 } else { left_out(count, most) };
    let words = if late {
        format!("{more} more overdue")
    } else {
        format!("{more} more")
    };
    rsx! {
        div { class: "flex flex-col {place}",
            PhoneName { name }
            ul { class: "flex flex-col",
                for row in rows.into_iter().take(count - more) {
                    QueueRow { key: "{row.id}", row, on_done, on_open }
                }
            }
            if more > 0 {
                MoreRow {
                    words,
                    inset: true,
                    on_press: move |()| match on_open_todos {
                        Some(open) => open.call(()),
                        None => all.set(true),
                    },
                }
            }
        }
    }
}

/// One to-do: its circle, its title, and how late it is or, on a phone, a
/// line of facts.
#[component]
fn QueueRow(row: Row, on_done: EventHandler<String>, on_open: EventHandler<String>) -> Element {
    let (id, opened) = (row.id.clone(), row.id.clone());
    rsx! {
        li { class: "flex items-center gap-3.5 pl-5 active:bg-foreground/5 md:gap-3 md:rounded-xl md:px-2 md:transition-colors md:hover:bg-accent/40",
            CheckCircle {
                label: "Complete {row.title}",
                running: row.moving,
                edge: row.edge,
                on_click: move |()| on_done.call(id.clone()),
            }
            button {
                r#type: "button",
                class: ROW,
                onclick: move |_| on_open.call(opened.clone()),
                span { class: "md:flex-1 {TITLE}", "{row.title}" }
                Facts { facts: row.facts }
                if let Some(late) = row.late {
                    span { class: "hidden shrink-0 text-xs font-semibold tabular-nums text-rose-400 md:block", "{late}" }
                }
            }
        }
    }
}

/// A phone's line under a title. What is late or urgent is the only colour.
#[component]
fn Facts(facts: Vec<Fact>) -> Element {
    if facts.is_empty() {
        return rsx! {};
    }
    rsx! {
        span { class: FACTS,
            for (at, fact) in facts.into_iter().enumerate() {
                span { key: "{at}",
                    if at > 0 {
                        " · "
                    }
                    span { class: if fact.loud { "text-destructive" }, "{fact.words}" }
                }
            }
        }
    }
}

/// Today's events, by the clock. A phone shows the one that is on and what is
/// still ahead.
#[component]
fn Events(events: Vec<EventRow>, on_open: Option<EventHandler<()>>) -> Element {
    let rows = events.into_iter().map(|event| {
        let place = if event.phase == Phase::Past { "hidden md:block" } else { "" };
        (place, event)
    });
    rsx! {
        section { "data-testid": "events",
            PhoneName { name: "Now and next" }
            DeskName { name: "Events" }
            ul { class: "flex flex-col md:gap-1",
                for (place, event) in rows {
                    li { key: "{event.id}", class: place,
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
        Phase::Past => ("md:opacity-50", None),
        Phase::Now => ("md:bg-foreground/[0.06]", Some("time")),
        Phase::Ahead => ("", None),
    };
    // Words ("All day", "Dec 28") are wider than a time.
    let clock = if event.clock.contains(':') { "text-[15px]" } else { "text-[13px]" };
    // Where it is, or whose it is.
    let about = if event.place.is_empty() { event.app } else { Some(event.place) };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[54px] w-full items-center gap-3.5 pl-2.5 text-left active:bg-foreground/5 md:min-h-12 md:items-stretch md:gap-3 md:rounded-xl md:px-2 md:py-1.5 md:transition-colors md:enabled:hover:bg-accent/40 {look}",
            disabled: on_open.is_none(),
            "aria-current": current,
            onclick: move |_| {
                if let Some(open) = on_open {
                    open.call(());
                }
            },
            span { class: "w-[46px] shrink-0 whitespace-nowrap text-right tabular-nums text-foreground/50 md:hidden {clock}", "{event.clock}" }
            span { class: "hidden w-[4.25rem] shrink-0 flex-col justify-center text-right text-[13px] leading-[18px] tabular-nums md:flex",
                span { class: "text-foreground", "{event.starts}" }
                if let Some(ends) = event.ends {
                    span { class: "text-muted-foreground", "{ends}" }
                }
            }
            span { class: "h-[30px] w-[3px] shrink-0 rounded-full md:h-auto md:w-1 {event.bar}" }
            span { class: "flex min-w-0 flex-1 flex-col justify-center self-stretch border-b border-foreground/7 py-2 pr-5 md:border-0 md:p-0",
                span { class: TITLE, "{event.title}" }
                if let Some(fact) = event.fact {
                    span { class: FACTS, "{fact}" }
                }
                if let Some(about) = about {
                    span { class: "hidden truncate text-[13px] leading-[18px] text-muted-foreground md:block", "{about}" }
                }
            }
            if event.phase == Phase::Now {
                span { class: "hidden shrink-0 self-center rounded-full bg-primary px-2 py-0.5 text-[11px] font-semibold text-primary-foreground md:block", "Now" }
            }
        }
    }
}

/// What someone else has to do first, and for how long already.
#[component]
fn Waiting(rows: Vec<WaitingRow>, on_open: EventHandler<String>, on_open_todos: Option<EventHandler<()>>) -> Element {
    let mut all = use_signal(|| false);
    let count = rows.len();
    let more = if all() { 0 } else { left_out(count, MAX_QUEUE) };
    rsx! {
        section { class: "order-4 md:order-none", "data-testid": "waiting",
            PhoneName { name: "Waiting" }
            DeskName { name: "Waiting", count }
            ul { class: "flex flex-col",
                for row in rows.into_iter().take(count - more) {
                    WaitingLine { key: "{row.id}", row, on_open }
                }
            }
            if more > 0 {
                MoreRow {
                    words: "{more} more",
                    on_press: move |()| match on_open_todos {
                        Some(open) => open.call(()),
                        None => all.set(true),
                    },
                }
            }
        }
    }
}

/// One of them: what it is, and on a phone who has it.
#[component]
fn WaitingLine(row: WaitingRow, on_open: EventHandler<String>) -> Element {
    let id = row.id.clone();
    rsx! {
        li { class: "flex pl-5 active:bg-foreground/5 md:rounded-xl md:px-2 md:transition-colors md:hover:bg-accent/40",
            button {
                r#type: "button",
                class: ROW,
                onclick: move |_| on_open.call(id.clone()),
                span { class: "md:flex-1 {TITLE}", "{row.title}" }
                span { class: FACTS, "{row.fact}" }
                span { class: "hidden shrink-0 text-xs font-medium tabular-nums text-amber-400 md:block", "{row.days}d" }
            }
        }
    }
}

#[cfg(test)]
mod tests;
