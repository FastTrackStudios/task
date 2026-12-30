//! One project in full: its name (typed over in place), its state, its days
//! and its clock, how far it has come, a line that adds to it, and its
//! to-dos.
//!
//! It is drawn from the live stores ([`plan::one`]), and every gesture asks
//! the stores again before it sends anything, so nothing is done to a
//! project as it was a moment ago.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use event::Events as _;
use kit::{
    check::CheckCircle,
    environment::{Environment, use_environment, use_minute, use_second_tick},
    format::fmt_hms,
    loaded::{Loaded, use_loaded},
    signals::{set_if_changed, use_feed},
    states::LoadingState,
    toast::{Undo, use_toasts},
};
use lucide_dioxus::{CalendarDays, ChevronDown, ChevronLeft, Ellipsis, Play, Plus, Repeat, Square, Trash, X};
use project::{App, ProjectAction, ProjectId, Projects as _, State};
use time::{Date, Instant};
use timer::Timers as _;
use todo::{TodoAction, TodoId, Todos as _};

use crate::{
    ProjectServices,
    pieces::{CARD, Choice, FoldLabel, GroupLabel, Panel},
    plan::{self, Clocked, Coming, Day, Head, Line, Naming, Stores, Tally, Tint},
    use_shown,
};

/// How many rows a group draws at once; the rest are a press away.
const PAGE: usize = 80;

/// A button in the row under the name.
const CHIP: &str = "flex h-11 items-center gap-1.5 text-[15px] font-semibold transition-colors active:opacity-60 md:rounded-full md:active:bg-foreground/[0.12] md:active:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-9 md:px-3.5 md:text-[13px]";

/// The project `id`. On a phone it is a page of its own while it is `open`,
/// and stands behind the list (unseen) while it is not; from md up it is
/// always beside the list.
#[component]
pub(crate) fn ProjectPane(
    services: ProjectServices,
    id: ProjectId,
    open: bool,
    on_back: EventHandler<()>,
    on_open_todo: EventHandler<TodoId>,
) -> Element {
    let environment = use_environment();
    let loaded = use_loaded();
    let mut toasts = use_toasts();
    let drawn = use_shown(&services, {
        let id = id.clone();
        move |stores: &Stores, environment: &Environment| plan::one(stores, &id, environment.today(), &environment.zone(), environment)
    });

    // An action on the project; whether it was taken.
    let act = use_callback({
        let services = services.clone();
        move |action: ProjectAction| -> bool {
            match services.projects.execute(App::Task, action) {
                Ok(()) => true,
                Err(why) => {
                    toasts.show("Could not do that", Some(&why.to_string()), None);
                    false
                }
            }
        }
    });
    let on_name = use_callback({
        let id = id.clone();
        move |name: String| act.call(ProjectAction::Rename { id: id.clone(), name })
    });
    let on_state = use_callback({
        let services = services.clone();
        move |state: State| {
            let Some(head) = drawn.peek().as_ref().map(|one| one.head.clone()) else {
                return;
            };
            let Some(action) = plan::stated(&head, state) else {
                return;
            };
            if !act.call(action) || !state.is_closed() {
                return;
            }
            let title = format!("{}: {}", plan::state_name(state), head.name);
            let projects = services.projects.clone();
            let back = ProjectAction::SetState {
                id: head.id.clone(),
                state: head.state,
            };
            let undo = Undo::new(move || {
                let _ = projects.execute(App::Task, back.clone());
            });
            toasts.show(&title, plan::left_open(&head, state).as_deref(), Some(undo));
        }
    });
    let on_date = use_callback(move |(which, day): (Day, Option<Date>)| -> bool {
        let action = drawn.peek().as_ref().and_then(|one| plan::dated(&one.head, which, day));
        action.is_none_or(|action| act.call(action))
    });
    let on_clock = use_callback({
        let (services, environment, id) = (services.clone(), environment.clone(), id.clone());
        move |()| {
            let name = drawn.peek().as_ref().map(|one| one.head.name.clone()).unwrap_or_default();
            let running = services.timers.log().running();
            let action = plan::clock_pressed(&id, &name, running.as_ref(), environment.new_id(), environment.now());
            if let Err(why) = services.timers.execute(action) {
                toasts.show("Could not do that", Some(&why.to_string()), None);
            }
        }
    });
    let on_add = use_callback({
        let (services, environment, id) = (services.clone(), environment.clone(), id.clone());
        move |words: String| -> bool {
            let wall = environment.zoned_now().local();
            let draft = plan::read(&words, wall);
            let made = draft.todo(&environment.new_id(), environment.now(), services.me.clone(), &[]);
            let placed = draft.placed(wall.date, &environment.zone(), &environment);
            let todo = plan::filed(made, &id, placed);
            match services.todos.execute(TodoAction::Add { todo }) {
                Ok(()) => true,
                Err(why) => {
                    toasts.show("Could not add that", Some(&why.to_string()), None);
                    false
                }
            }
        }
    });
    let on_tick = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |id: TodoId| {
            let running = services.timers.log().running();
            let (today, now) = (environment.today(), environment.now());
            let Some(ticked) = plan::ticked(&services.todos.list(), &id, running.as_ref(), today, now) else {
                return;
            };
            if let Some(stop) = ticked.stop {
                let _ = services.timers.execute(stop);
            }
            if let Err(why) = services.todos.execute(ticked.action) {
                toasts.show("Could not do that", Some(&why.to_string()), None);
                return;
            }
            let Some((title, detail)) = ticked.said else {
                return;
            };
            let (todos, back) = (services.todos.clone(), ticked.back);
            let undo = Undo::new(move || {
                if let Some(back) = &back {
                    let _ = todos.execute(todos.list().undo_over(back));
                }
            });
            toasts.show(&title, detail.as_deref(), Some(undo));
        }
    });
    let on_remove = use_callback({
        let (services, id) = (services.clone(), id.clone());
        move |()| {
            let name = drawn.peek().as_ref().map(|one| one.head.name.clone()).unwrap_or_default();
            if !act.call(ProjectAction::Remove { id: id.clone() }) {
                return;
            }
            for action in plan::unfiled(&services.todos.list(), &id) {
                let _ = services.todos.execute(action);
            }
            toasts.show(&format!("Removed: {name}"), None, None);
            on_back.call(());
        }
    });

    let shown = if open { "flex" } else { "hidden md:flex" };
    let Some(one) = drawn() else {
        return rsx! {
            section { class: "{shown} w-full min-w-0 flex-col px-5 md:min-h-0 md:flex-1 md:px-8 md:pt-5",
                div { class: "flex md:hidden", Back { on_back } }
                if loaded == Loaded::Loading {
                    div { class: "pt-3", LoadingState {} }
                } else {
                    p { class: "py-24 text-center text-[15px] text-muted-foreground", "There is no such project any more." }
                }
            }
        };
    };
    let head = one.head;
    let empty = one.next.is_empty() && one.anytime.is_empty() && one.done.is_empty();
    let todos = head.tally.all;
    rsx! {
        section {
            class: "{shown} w-full min-w-0 flex-col md:min-h-0 md:flex-1 md:overflow-y-auto",
            aria_label: "{head.name}",
            div { class: "mx-auto flex w-full max-w-3xl flex-col px-5 pb-10 md:px-8 md:pt-5",
                div { class: "-mx-1 flex items-center justify-between md:hidden",
                    Back { on_back }
                    More { name: head.name.clone(), todos, on_remove }
                }
                div { class: "flex items-start gap-3 pt-2 md:pt-0",
                    NameField { name: head.name.clone(), on_name }
                    div { class: "-mr-2 hidden md:block",
                        More { name: head.name.clone(), todos, on_remove }
                    }
                }
                Chips { head: head.clone(), on_state, on_date, on_clock }
                Progress { tint: head.tint, tally: head.tally, week: head.week }
                AddLine { name: head.name.clone(), on_add }
                if empty {
                    p { class: "py-16 text-center text-[15px] text-muted-foreground", "No to-dos yet" }
                }
                if !one.next.is_empty() {
                    section { class: "flex flex-col pt-6",
                        GroupLabel { label: "Next" }
                        Lines { lines: one.next, on_tick, on_open: on_open_todo }
                    }
                }
                InCalendar { services: services.clone(), id: id.clone() }
                if !one.anytime.is_empty() {
                    section { class: "flex flex-col pt-6",
                        GroupLabel { label: "Anytime", count: one.anytime.len() }
                        Lines { lines: one.anytime, on_tick, on_open: on_open_todo }
                    }
                }
                if !one.done.is_empty() {
                    DoneLines { lines: one.done, on_tick, on_open: on_open_todo }
                }
            }
        }
    }
}

/// The way back to the list, on a phone.
#[component]
fn Back(on_back: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-11 items-center gap-0.5 rounded-full pr-3 text-[16px] font-medium text-muted-foreground active:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
            onclick: move |_| on_back.call(()),
            ChevronLeft { size: 22 }
            "Projects"
        }
    }
}

/// The small menu: taking the project away, which is asked once.
#[component]
fn More(name: String, todos: usize, on_remove: EventHandler<()>) -> Element {
    let mut open = use_signal(|| false);
    let mut asking = use_signal(|| false);
    rsx! {
        div { class: "md:relative",
            button {
                r#type: "button",
                class: "flex size-11 items-center justify-center rounded-full text-muted-foreground transition-colors active:bg-foreground/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:size-9 md:hover:bg-accent md:hover:text-foreground",
                aria_label: "More",
                aria_haspopup: "dialog",
                aria_expanded: "{open}",
                onclick: move |_| {
                    asking.set(false);
                    open.toggle();
                },
                Ellipsis { size: 20 }
            }
            if open() {
                Panel { title: name, right: true, on_close: move |()| open.set(false),
                    if asking() {
                        p { class: "px-3 pb-3 pt-1 text-[15px] leading-snug text-foreground md:px-2.5 md:text-[13px]",
                            "{plan::removal_words(todos)}"
                        }
                        div { class: "flex gap-2 px-2 pb-1 md:px-1.5",
                            button {
                                r#type: "button",
                                class: "h-11 flex-1 rounded-xl bg-foreground/[0.07] text-[15px] font-semibold text-foreground active:bg-foreground/[0.12] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-8 md:rounded-lg md:text-[13px]",
                                onclick: move |_| open.set(false),
                                "Keep"
                            }
                            button {
                                r#type: "button",
                                class: "h-11 flex-1 rounded-xl bg-rose-500/15 text-[15px] font-semibold text-rose-400 active:bg-rose-500/25 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-8 md:rounded-lg md:text-[13px]",
                                onclick: move |_| {
                                    open.set(false);
                                    on_remove.call(());
                                },
                                "Remove"
                            }
                        }
                    } else {
                        Choice {
                            label: "Remove project",
                            loud: true,
                            icon: rsx! {
                                Trash { size: 16 }
                            },
                            on_pick: move |()| asking.set(true),
                        }
                    }
                }
            }
        }
    }
}

const NAME_LOOK: &str = "text-[28px] font-bold leading-[34px] tracking-[-0.02em] md:text-2xl md:leading-8";

/// The name, typed over in place: Enter or leaving it saves, Escape puts the
/// old one back, and no name at all is no name. It takes as many lines as it
/// needs. The field is not drawn again while it is typed in (a phone would
/// lose letters); what grows with the words is [`Mirror`], behind it.
#[component]
fn NameField(name: String, on_name: Callback<String, bool>) -> Element {
    let naming = use_hook(|| Rc::new(RefCell::new(Naming::new(&name))));
    let mut mirror = use_signal(|| name.clone());
    let mut again = use_signal(|| 0u32);
    let mut field = use_signal(|| None::<Rc<MountedData>>);
    // Drawn again when the words were put right on leaving.
    let _ = again();
    if naming.borrow_mut().hear(&name) {
        set_if_changed(&mut mirror, name.clone());
    }
    let mut settle = move |text: String| {
        set_if_changed(&mut mirror, text);
        again += 1;
    };
    let mut save = {
        let naming = naming.clone();
        move || {
            let new = naming.borrow_mut().take();
            if let Some(new) = new
                && !on_name.call(new)
            {
                naming.borrow_mut().put_back(&name);
            }
            let now = naming.borrow().text().to_string();
            settle(now);
        }
    };
    let mut on_enter = save.clone();
    let mut give_up = {
        let naming = naming.clone();
        move || {
            let old = naming.borrow().saved().to_string();
            naming.borrow_mut().put_back(&old);
            settle(old);
        }
    };
    let text = naming.borrow().text().to_string();
    rsx! {
        div { class: "grid min-w-0 flex-1 grid-cols-1",
            Mirror { text: mirror }
            textarea {
                class: "col-start-1 row-start-1 w-full min-w-0 resize-none overflow-hidden whitespace-pre-wrap break-words bg-transparent text-foreground outline-none {NAME_LOOK}",
                rows: "1",
                aria_label: "Name",
                autocomplete: "off",
                enterkeyhint: "done",
                value: "{text}",
                onmounted: move |mounted: Event<MountedData>| field.set(Some(mounted.data())),
                oninput: move |event: FormEvent| {
                    naming.borrow_mut().write(event.value());
                    mirror.set(event.value());
                },
                onfocusout: move |_| save(),
                onkeydown: move |event: KeyboardEvent| {
                    // Letters typed here are words, not the page's keys.
                    event.stop_propagation();
                    let key = event.key();
                    if key == Key::Named(NamedKey::Enter) && !event.is_composing() {
                        event.prevent_default();
                        on_enter();
                        leave(&field);
                    } else if key == Key::Named(NamedKey::Escape) {
                        event.prevent_default();
                        give_up();
                        leave(&field);
                    }
                },
            }
        }
    }
}

/// The same words, unseen, in the same place: they give the field its height,
/// in every browser.
#[component]
fn Mirror(text: Signal<String>) -> Element {
    rsx! {
        div {
            class: "invisible col-start-1 row-start-1 min-w-0 whitespace-pre-wrap break-words {NAME_LOOK}",
            aria_hidden: "true",
            "{text} "
        }
    }
}

/// Take the keyboard from a field.
fn leave(field: &Signal<Option<Rc<MountedData>>>) {
    if let Some(field) = field.peek().clone() {
        spawn(async move {
            let _ = field.set_focus(false).await;
        });
    }
}

/// The state, the days and the clock, each a press away from being changed.
#[component]
fn Chips(head: Head, on_state: EventHandler<State>, on_date: Callback<(Day, Option<Date>), bool>, on_clock: EventHandler<()>) -> Element {
    let closed = head.state.is_closed();
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-6 pt-1 md:gap-2 md:pt-3",
            StateChip { state: head.state, on_state }
            DatesChip { start: head.start, target: head.target, closed, on_date }
            if !closed || head.clock.is_some() {
                button {
                    r#type: "button",
                    class: if head.clock.is_some() { "{CHIP} md:bg-sky-500/15 text-sky-400" } else { "{CHIP} md:bg-foreground/[0.07] text-sky-400 md:hover:bg-foreground/[0.1]" },
                    aria_label: if head.clock.is_some() { "Stop the timer" } else { "Start a timer" },
                    onclick: move |_| on_clock.call(()),
                    if let Some(since) = head.clock {
                        Square { size: 13, fill: "currentColor" }
                        Running { since }
                    } else {
                        Play { size: 14, fill: "currentColor" }
                        "Start"
                    }
                }
            }
        }
    }
}

/// The clock, counting. Only this is drawn again each second.
#[component]
fn Running(since: Instant) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let seconds = since.until(environment.now()).as_seconds();
    rsx! {
        span { class: "tabular-nums", "{fmt_hms(seconds)}" }
    }
}

#[component]
fn StateChip(state: State, on_state: EventHandler<State>) -> Element {
    let mut open = use_signal(|| false);
    let look = if state == State::Active {
        "text-lilac md:bg-primary/15 md:text-primary"
    } else {
        "md:bg-foreground/[0.07] text-foreground"
    };
    rsx! {
        div { class: "md:relative",
            button {
                r#type: "button",
                class: "{CHIP} {look}",
                aria_haspopup: "dialog",
                aria_expanded: "{open}",
                onclick: move |_| open.toggle(),
                "{plan::state_name(state)}"
                ChevronDown { size: 15 }
            }
            if open() {
                Panel { title: "State", on_close: move |()| open.set(false),
                    for choice in plan::STATES {
                        Choice {
                            key: "{plan::state_name(choice)}",
                            label: plan::state_name(choice),
                            on: choice == state,
                            on_pick: move |()| {
                                open.set(false);
                                on_state.call(choice);
                            },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DatesChip(start: Option<Date>, target: Option<Date>, closed: bool, on_date: Callback<(Day, Option<Date>), bool>) -> Element {
    let environment = use_environment();
    let mut open = use_signal(|| false);
    let (words, passed) = plan::dates_words(start, target, environment.today());
    let look = if passed && !closed {
        "text-rose-400 md:bg-rose-500/15"
    } else if start.or(target).is_some() {
        "md:bg-foreground/[0.07] text-foreground md:hover:bg-foreground/[0.1]"
    } else {
        "md:bg-foreground/[0.07] text-muted-foreground md:hover:bg-foreground/[0.1]"
    };
    rsx! {
        div { class: "md:relative",
            button {
                r#type: "button",
                class: "{CHIP} {look}",
                aria_label: "Dates: {words}",
                aria_haspopup: "dialog",
                aria_expanded: "{open}",
                onclick: move |_| open.toggle(),
                CalendarDays { size: 15 }
                "{words}"
            }
            if open() {
                Panel { title: "Dates", on_close: move |()| open.set(false),
                    DateRow { label: "Target", day: target, on_pick: move |day: Option<Date>| on_date.call((Day::Target, day)) }
                    DateRow { label: "Start", day: start, on_pick: move |day: Option<Date>| on_date.call((Day::Start, day)) }
                }
            }
        }
    }
}

/// One day, in the device's own date field, and a cross that clears it.
#[component]
fn DateRow(label: String, day: Option<Date>, on_pick: Callback<Option<Date>, bool>) -> Element {
    let mut again = use_signal(|| 0u32);
    // Drawn again when a day was refused, so the field says what is kept.
    let _ = again();
    let iso = day.map(|day| day.to_string()).unwrap_or_default();
    rsx! {
        div { class: "flex min-h-14 items-center gap-1 pl-3 md:min-h-11 md:pl-2.5",
            label { class: "flex min-w-0 flex-1 items-center justify-between gap-3 text-[16px] md:text-[13px]",
                "{label}"
                input {
                    r#type: "date",
                    class: "h-11 min-w-0 rounded-lg border border-border bg-background px-2.5 text-[16px] text-foreground outline-none focus-visible:border-primary/60 md:h-8 md:text-[13px]",
                    value: "{iso}",
                    onchange: move |event: FormEvent| {
                        if let Some(picked) = plan::picked_day(&event.value())
                            && !on_pick.call(picked)
                        {
                            again += 1;
                        }
                    },
                }
            }
            button {
                r#type: "button",
                class: if day.is_some() { "flex size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground active:bg-foreground/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:size-8 md:hover:bg-accent" } else { "invisible size-11 shrink-0 md:size-8" },
                aria_label: "Clear {label}",
                onclick: move |_| {
                    let _ = on_pick.call(None);
                },
                X { size: 16 }
            }
        }
    }
}

/// How much of it is done, what is late, and the time it took this week,
/// which moves with the minute while a clock in it runs.
#[component]
fn Progress(tint: Tint, tally: Tally, week: Clocked) -> Element {
    let environment = use_environment();
    let minute = use_minute();
    let _ = minute();
    let words = plan::progress_words(tally, plan::week_words(week.seconds(environment.now())));
    if words.is_empty() {
        return rsx! {};
    }
    let percent = tally.percent();
    rsx! {
        div { class: "flex flex-col gap-2 pt-4",
            if tally.all > 0 {
                div {
                    class: "h-1 w-full overflow-hidden rounded-full bg-foreground/[0.08]",
                    role: "progressbar",
                    aria_label: "Done",
                    aria_valuemin: "0",
                    aria_valuemax: "100",
                    aria_valuenow: "{percent}",
                    div {
                        class: "h-full rounded-full transition-[width] duration-300 {tint.fill()}",
                        style: "width: {percent}%;",
                    }
                }
            }
            div { class: "flex items-baseline justify-between gap-3 text-[13px] tabular-nums text-muted-foreground",
                span { class: "min-w-0", "{words}" }
                if tally.late > 0 {
                    span { class: "shrink-0 font-semibold text-rose-400", "{tally.late} late" }
                }
            }
        }
    }
}

/// The line that adds to the project. Enter hands the words over and leaves
/// the line empty and still in hand, for the next one; words refused stay.
/// Like the name, it is not drawn again while it is typed in.
#[component]
fn AddLine(name: String, on_add: Callback<String, bool>) -> Element {
    let mut text = use_signal(String::new);
    let mut again = use_signal(|| 0u32);
    let _ = again();
    let label = format!("Add to {name}");
    rsx! {
        div { class: "flex flex-col pt-4",
            label { class: "flex min-h-[54px] items-center gap-3 text-foreground/45 transition-colors md:min-h-11 md:rounded-2xl md:border md:border-border md:bg-card md:px-3.5 md:text-muted-foreground md:focus-within:border-primary/50",
                span { class: "flex w-[22px] shrink-0 justify-center", Plus { size: 18 } }
                input {
                    r#type: "text",
                    class: "h-12 min-w-0 flex-1 bg-transparent text-[17px] text-foreground outline-none placeholder:text-foreground/35 md:h-11 md:placeholder:text-muted-foreground md:text-[14px]",
                    placeholder: "{label}",
                    aria_label: "{label}",
                    autocomplete: "off",
                    enterkeyhint: "done",
                    value: "{text.peek()}",
                    oninput: move |event: FormEvent| text.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key() != Key::Named(NamedKey::Enter) || event.is_composing() {
                            return;
                        }
                        event.prevent_default();
                        let words = text.peek().trim().to_string();
                        if !words.is_empty() && on_add.call(words) {
                            text.set(String::new());
                            again += 1;
                        }
                    },
                }
            }
            Understood { text }
        }
    }
}

/// What the words on the add line were understood as, before they are added.
#[component]
fn Understood(text: Signal<String>) -> Element {
    let environment = use_environment();
    let wall = environment.zoned_now().local();
    let words = text();
    let chips = if words.trim().is_empty() {
        Vec::new()
    } else {
        plan::understood(&plan::read(&words, wall), wall.date)
    };
    if chips.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "flex flex-wrap gap-x-3 gap-y-1 pl-[34px] md:gap-1.5 md:px-1 md:pt-2",
            for chip in chips {
                span { key: "{chip}", class: "max-w-full truncate text-[14px] leading-5 text-lilac md:rounded-full md:bg-primary/15 md:px-2.5 md:py-1 md:text-xs md:leading-4 md:text-primary", "{chip}" }
            }
        }
    }
}

/// The finished ones, folded away until they are wanted.
#[component]
fn DoneLines(lines: Vec<Line>, on_tick: EventHandler<TodoId>, on_open: EventHandler<TodoId>) -> Element {
    let mut folded = use_signal(|| true);
    rsx! {
        section { class: "flex flex-col pt-6",
            FoldLabel { label: "Done", count: lines.len(), folded: folded(), on_toggle: move |()| folded.toggle() }
            if !folded() {
                Lines { lines, on_tick, on_open }
            }
        }
    }
}

/// Some to-dos on one surface.
#[component]
fn Lines(lines: Vec<Line>, on_tick: EventHandler<TodoId>, on_open: EventHandler<TodoId>) -> Element {
    let mut most = use_signal(|| PAGE);
    let more = lines.len().saturating_sub(most()).min(PAGE);
    rsx! {
        div { class: CARD,
            for line in lines.into_iter().take(most()) {
                TodoLine { key: "{line.id}", line, on_tick, on_open }
            }
            if more > 0 {
                button {
                    r#type: "button",
                    class: "min-h-[54px] px-5 text-left text-[15px] font-medium text-foreground/50 active:bg-foreground/5 md:px-4 md:text-primary md:min-h-10 md:text-[13px] md:hover:bg-accent/50",
                    onclick: move |_| most += PAGE,
                    "Show {more} more"
                }
            }
        }
    }
}

/// How far in a row starts, by how deep under its parent it stands.
fn indent(depth: u8) -> &'static str {
    match depth {
        0 => "pl-5 md:pl-3.5",
        1 => "pl-14 md:pl-11",
        2 => "pl-[5.75rem] md:pl-[4.625rem]",
        _ => "pl-32 md:pl-[6.5rem]",
    }
}

/// One to-do: its circle ticks it, the rest of it opens it.
#[component]
fn TodoLine(line: Line, on_tick: EventHandler<TodoId>, on_open: EventHandler<TodoId>) -> Element {
    let (ticking, opening) = (line.id.clone(), line.id.clone());
    let label = format!("{} {}", if line.done { "Reopen" } else { "Complete" }, line.title);
    let tone = if line.done {
        "text-muted-foreground line-through"
    } else {
        "text-foreground"
    };
    rsx! {
        div { class: "flex items-center gap-3 transition-colors md:hover:bg-accent/50 {indent(line.depth)}",
            CheckCircle {
                label,
                done: line.done,
                running: line.running,
                edge: line.edge,
                on_click: move |()| on_tick.call(ticking.clone()),
            }
            button {
                r#type: "button",
                class: "flex min-h-[54px] min-w-0 flex-1 items-center gap-3 py-2 pr-5 md:pr-3.5 text-left active:opacity-70 focus-visible:underline focus-visible:outline-none md:min-h-11",
                onclick: move |_| on_open.call(opening.clone()),
                span { class: "flex min-w-0 flex-1 flex-col",
                    span { class: "line-clamp-2 break-words text-[17px] leading-snug md:text-[14px] {tone}", "{line.title}" }
                    if let Some(waiting) = line.waiting {
                        span { class: "truncate text-[13px] text-amber-400 md:text-xs", "{waiting}" }
                    }
                }
                if line.repeats {
                    span { class: "shrink-0 text-muted-foreground/70", Repeat { size: 13 } }
                }
                if let Some((due, late)) = line.due {
                    span {
                        class: if late { "shrink-0 text-[14px] font-semibold text-rose-400 md:text-[13px]" } else { "shrink-0 text-[14px] text-muted-foreground md:text-[13px]" },
                        "{due}"
                    }
                }
            }
        }
    }
}

/// The project's next events; nothing at all when it has none. It follows the
/// calendar itself, so a change in it draws only this again.
#[component]
fn InCalendar(services: ProjectServices, id: ProjectId) -> Element {
    let environment = use_environment();
    let minute = use_minute();
    let calendar = use_hook(|| Rc::new(RefCell::new(services.events.calendar())));
    let look = {
        let calendar = calendar.clone();
        move || plan::coming(&calendar.borrow(), &id, environment.now(), &environment.zone(), &environment)
    };
    let mut drawn = use_signal(&look);
    let again = look.clone();
    use_feed(
        move || services.events.changes(),
        move |heard| {
            *calendar.borrow_mut() = heard;
            set_if_changed(&mut drawn, look());
        },
    );
    // An event that is over goes.
    use_effect(move || {
        let _ = minute();
        set_if_changed(&mut drawn, again());
    });
    let events: Vec<Coming> = drawn();
    if events.is_empty() {
        return rsx! {};
    }
    rsx! {
        section { class: "flex flex-col pt-6",
            GroupLabel { label: "In the calendar" }
            div { class: CARD,
                for event in events {
                    div { key: "{event.id}", class: "flex min-h-14 items-center gap-3 px-5 py-2 md:min-h-12 md:px-3.5",
                        span { class: "h-[30px] w-[3px] shrink-0 rounded-full bg-sky-400 md:h-auto md:w-1 md:self-stretch" }
                        div { class: "flex min-w-0 flex-col",
                            span { class: "truncate text-[17px] leading-snug text-foreground md:text-[14px]", "{event.title}" }
                            span { class: "truncate text-[13px] text-muted-foreground md:text-xs", "{event.at}" }
                        }
                    }
                }
            }
        }
    }
}
