//! What opens over the timer: the fields of an entry (one there is, or past
//! time to log), and the list that files it under a to-do or a project. A
//! sheet from the bottom on a phone, a dialog from a tablet up, as the
//! calendar's editor is.
//!
//! What the fields say and what is wrong with them is [`plan`]'s; here they
//! are drawn and sent. As with an event, an entry that exists is saved by
//! closing it, whichever way; a new one by Log.

use dioxus::prelude::*;
use kit::{
    environment::use_environment,
    format::date_short,
    sheet::{SheetClose, SheetGroup, SheetRow, SheetSearch},
};
use lucide_dioxus::{Check, ChevronRight, Trash2};
use time::{Date, Interval};
use timer::{Entry, For, TimerAction};

use crate::{
    Held, TimerServices,
    clock::Length,
    find::{Choice, choices},
    hands::use_hands,
    plan::{self, Draft, Live, Refused},
    start::ChoiceLine,
};

/// How many to-dos and projects the list holds; typing finds the others.
const LISTED: usize = 40;

/// What is open over the timer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sheet {
    /// Log past time on a day.
    Log(Date),
    Edit(Entry),
    /// File an entry under a to-do or a project.
    File(Entry),
}

const BODY: &str =
    "min-h-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain px-3 pt-1 pb-[max(0.75rem,env(safe-area-inset-bottom,0px))]";

/// A field as the value at a row's right edge.
const FIELD: &str = "min-h-11 appearance-none rounded-[12px] bg-foreground/[0.07] px-2.5 text-center text-[16px] tabular-nums text-foreground outline-none focus-visible:ring-2 focus-visible:ring-primary/60 md:min-h-9 md:text-[15px]";

const ROW: &str =
    "flex min-h-[54px] w-full items-center gap-3 rounded-[20px] px-4 text-left text-[16px] text-foreground active:bg-foreground/[0.04]";

/// Draws what is open. `on_close` is called once it is done with.
#[component]
pub(crate) fn TimerSheet(services: TimerServices, sheet: Sheet, on_close: EventHandler<()>) -> Element {
    match sheet {
        Sheet::Log(day) => rsx! {
            EntrySheet { services, day, on_close }
        },
        Sheet::Edit(entry) => rsx! {
            EntrySheet { services, entry, on_close }
        },
        Sheet::File(entry) => rsx! {
            FileSheet { services, entry, on_close }
        },
    }
}

/// The sheet itself, over the page and above the keyboard.
#[component]
fn Panel(
    label: String,
    /// Take the keyboard on opening, so Escape is heard; not when a field
    /// inside takes it.
    #[props(default = true)]
    focused: bool,
    on_close: EventHandler<()>,
    children: Element,
) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/55 supports-[backdrop-filter]:backdrop-blur-[2px]",
            onclick: move |_| on_close.call(()),
        }
        // What the keyboard leaves of the screen; the sheet stands at its foot.
        div { class: "pointer-events-none fixed inset-x-0 top-[var(--vv-top,0px)] z-50 flex h-[var(--vv-h,100dvh)] flex-col justify-end pt-[calc(env(safe-area-inset-top,0px)+1.5rem)] md:items-center md:justify-center md:p-6",
            div {
                class: "pointer-events-auto relative flex max-h-full min-h-0 w-full flex-col overflow-hidden rounded-t-[30px] bg-popover text-foreground shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:w-[26rem] md:rounded-[24px]",
                role: "dialog",
                aria_modal: "true",
                aria_label: "{label}",
                tabindex: "-1",
                onmounted: move |mounted: Event<MountedData>| {
                    if focused {
                        spawn(async move {
                            let _ = mounted.data().set_focus(true).await;
                        });
                    }
                },
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    // The app's own keys are not for what is typed here.
                    event.stop_propagation();
                    if event.key() == Key::Named(NamedKey::Escape) {
                        on_close.call(());
                    }
                },
                div { class: "mx-auto mt-2 h-[5px] w-9 shrink-0 rounded-full bg-foreground/20 md:hidden" }
                {children}
            }
        }
    }
}

/// The fields of `entry`, or of past time to log on `day`.
#[component]
fn EntrySheet(
    services: TimerServices,
    #[props(default)] entry: Option<Entry>,
    #[props(default)] day: Option<Date>,
    on_close: EventHandler<()>,
) -> Element {
    let hands = use_hands(&services);
    let environment = use_environment();
    let held = use_context::<Held>();
    let (zone, now) = (environment.zone(), environment.now());
    let is_new = entry.is_none();
    let first = use_hook(|| match &entry {
        Some(entry) => Draft::of(entry, &zone, &environment),
        None => {
            let day = day.unwrap_or_else(|| environment.today());
            let free = plan::open_slot(&held.0.borrow().log, day, now, &zone, &environment);
            Draft::past(free, &zone, &environment)
        }
    });
    let mut draft = use_signal(|| first.clone());
    // Apart from the rest: typing it redraws nothing.
    let mut what = use_signal(|| first.what.clone());
    let mut picking = use_signal(|| false);
    // The description takes the keyboard when the sheet opens, and not again
    // on the way back from the list.
    let mut greeted = use_signal(|| !is_new);
    // How often the length field was left: it is made anew then, with the
    // length the clocks say.
    let mut epoch = use_signal(|| 0u32);
    // Drawn again when a clock is left, so one left half typed shows what is set.
    let mut left = use_signal(|| 0u32);
    let _ = left();

    // What the fields say to send; nothing when nothing was changed.
    let action = {
        let (environment, entry) = (environment.clone(), entry.clone());
        use_callback(move |()| -> Result<Option<TimerAction>, Refused> {
            let said = Draft {
                what: what.peek().clone(),
                ..draft.peek().clone()
            };
            let (zone, now) = (environment.zone(), environment.now());
            match &entry {
                Some(entry) => {
                    let change = plan::changed(entry, &said, now, &zone, &environment)?;
                    Ok(change.map(|change| TimerAction::Edit {
                        id: entry.id.clone(),
                        change,
                    }))
                }
                None => plan::logged(environment.new_id(), &said, now, &zone, &environment).map(Some),
            }
        })
    };
    let save = {
        let hands = hands.clone();
        use_callback(move |()| match action.call(()) {
            Ok(Some(action)) => {
                if hands.send(action) {
                    on_close.call(());
                }
            }
            Ok(None) => on_close.call(()),
            // The sheet says why already.
            Err(_) => {}
        })
    };
    // Escape or a tap beside it. While the times are wrong it stays, with all
    // that was typed; the cross is there to leave without them.
    let dismiss = {
        let (hands, first) = (hands.clone(), first.clone());
        use_callback(move |()| {
            if *picking.peek() {
                picking.set(false);
                return;
            }
            let touched = *draft.peek() != first || *what.peek() != first.what;
            match action.call(()) {
                Ok(Some(action)) if is_new && touched => hands.left(action),
                Ok(Some(action)) if !is_new => {
                    hands.send(action);
                }
                Err(why) if touched => {
                    hands.refuse(why.words());
                    return;
                }
                _ => {}
            }
            on_close.call(());
        })
    };

    let said = draft.read().clone();
    if picking() {
        return rsx! {
            Panel { label: "To-do or project", on_close: dismiss,
                Picker {
                    current: said.on,
                    on_pick: move |on: For| {
                        draft.write().on = on;
                        picking.set(false);
                    },
                    on_close: move |()| picking.set(false),
                }
            }
        };
    }

    let times = plan::times(entry.as_ref(), &said, now, &zone, &environment);
    let cross = if times.is_err() { on_close } else { dismiss };
    // How long it is, while it runs since when, and the day it ends on when
    // that is another one.
    let (length, runs, ends_on) = match &times {
        Err(_) => (String::new(), None, None),
        Ok((start, None)) => (
            String::new(),
            Some(Live {
                banked: 0,
                since: Some(*start),
            }),
            None,
        ),
        Ok((start, Some(end))) => {
            let last = plan::local(*end, &zone, &environment).date;
            let other = plan::parse_day(&said.day) != Some(last);
            (plan::short(start.until(*end).as_seconds()), None, other.then(|| date_short(last)))
        }
    };
    let (name, note, fit) = {
        let stores = held.0.borrow();
        let (note, fit) = match &times {
            Err(why) => (Some(why.words().to_string()), None),
            Ok((start, end)) => {
                let range = Interval {
                    start: *start,
                    end: end.unwrap_or(now).max(*start),
                };
                let but = entry.as_ref().map(|entry| &entry.id);
                match plan::clash(&stores.log, range, but, now) {
                    None => (None, None),
                    Some(other) => {
                        let what = stores.what(other).unwrap_or_else(|| "another entry".to_string());
                        let free = plan::fitted(&stores.log, range, but, now);
                        (
                            Some(format!("Overlaps {what}")),
                            // One that runs cannot be cut at its end.
                            free.map(|free| said.over(free, &zone, &environment)).filter(|fit| *fit != said),
                        )
                    }
                }
            }
        };
        (stores.name_of(&said.on), note, fit)
    };
    let hint = name.clone().unwrap_or_else(|| "What did you work on?".to_string());
    let place = name.unwrap_or_else(|| "No project".to_string());
    let gone = entry.as_ref().map(|entry| entry.id.clone());
    let words = what.peek().clone();
    let settled = *greeted.peek();
    let may_run = entry.as_ref().is_some_and(Entry::is_running);
    rsx! {
        Panel { label: if is_new { "Log past time" } else { "Entry" }, focused: settled, on_close: dismiss,
            div { class: "flex shrink-0 items-start gap-2 pb-2 pl-5 pr-3 pt-2 md:pt-4",
                textarea {
                    rows: "1",
                    class: "max-h-40 min-w-0 flex-1 resize-none bg-transparent py-2 text-[20px] font-semibold leading-7 tracking-[-0.01em] text-foreground outline-none [field-sizing:content] placeholder:text-muted-foreground",
                    aria_label: "Description",
                    placeholder: "{hint}",
                    enterkeyhint: "done",
                    initial_value: "{words}",
                    onmounted: move |mounted: Event<MountedData>| {
                        if !settled {
                            greeted.set(true);
                            spawn(async move {
                                let _ = mounted.data().set_focus(true).await;
                            });
                        }
                    },
                    // A pasted line break is a space.
                    oninput: move |event| what.set(event.value().replace('\n', " ")),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                            event.prevent_default();
                            save.call(());
                        }
                    },
                }
                if is_new || times.is_err() {
                    SheetClose { on_close: cross }
                }
                button {
                    r#type: "button",
                    class: "h-11 shrink-0 rounded-full bg-primary px-5 text-[15px] font-semibold text-primary-foreground transition-transform duration-150 active:scale-95 disabled:opacity-40",
                    disabled: times.is_err(),
                    onclick: move |_| save.call(()),
                    if is_new { "Log" } else { "Done" }
                }
            }
            div { class: BODY,
                SheetGroup {
                    button {
                        r#type: "button",
                        class: "{ROW} justify-between",
                        onclick: move |_| picking.set(true),
                        span { class: "shrink-0", "For" }
                        span { class: "flex min-w-0 items-center gap-1 text-muted-foreground",
                            span { class: "min-w-0 truncate", "{place}" }
                            span { class: "shrink-0", ChevronRight { size: 16 } }
                        }
                    }
                }
                SheetGroup {
                    SheetRow { label: "Day",
                        input {
                            r#type: "date",
                            class: "{FIELD} w-[8.75rem]",
                            aria_label: "Day",
                            value: "{said.day}",
                            onchange: move |event| {
                                let typed = event.value();
                                if plan::parse_day(&typed).is_some() {
                                    draft.write().day = typed;
                                }
                            },
                            onblur: move |_| left += 1,
                        }
                    }
                    SheetRow { label: "Start",
                        input {
                            r#type: "time",
                            class: "{FIELD} w-[7rem]",
                            aria_label: "Start",
                            value: "{said.start}",
                            onchange: move |event| {
                                let typed = event.value();
                                if plan::parse_clock(&typed).is_some() {
                                    draft.write().start = typed;
                                }
                            },
                            onblur: move |_| left += 1,
                        }
                    }
                    SheetRow { label: "End",
                        div { class: "flex items-center gap-2",
                            if let Some(day) = ends_on {
                                span { class: "text-[14px] text-muted-foreground", "{day}" }
                            }
                            if runs.is_some() {
                                span { class: "text-[14px] text-sky-600 dark:text-sky-300", "Running" }
                            }
                            input {
                                r#type: "time",
                                class: "{FIELD} w-[7rem]",
                                aria_label: "End",
                                value: "{said.end}",
                                onchange: move |event| {
                                    let typed = event.value();
                                    // Cleared, one that runs goes on running.
                                    if plan::parse_clock(&typed).is_some() || (may_run && typed.is_empty()) {
                                        draft.write().end = typed;
                                    }
                                },
                                onblur: move |_| left += 1,
                            }
                        }
                    }
                    SheetRow { label: "Length",
                        if let Some(live) = runs {
                            span { class: "tabular-nums text-muted-foreground", Length { live } }
                        } else {
                            for epoch_now in [epoch()] {
                                input {
                                    key: "{epoch_now}",
                                    r#type: "text",
                                    class: "{FIELD} w-[7rem]",
                                    aria_label: "Length",
                                    placeholder: "1h 30m",
                                    autocomplete: "off",
                                    enterkeyhint: "done",
                                    initial_value: "{length}",
                                    oninput: move |event| {
                                        let typed = plan::parse_length(&event.value());
                                        let end = typed.and_then(|length| plan::end_for(&draft.peek().start, length));
                                        if let Some(end) = end {
                                            draft.write().end = end;
                                        }
                                    },
                                    onblur: move |_| epoch += 1,
                                    onkeydown: move |event: KeyboardEvent| {
                                        if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                                            save.call(());
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
                if let Some(note) = note {
                    div { class: "mb-3 flex min-h-11 items-center gap-3 px-4 text-[14px] text-amber-700 dark:text-amber-300",
                        span { class: "line-clamp-2 min-w-0 flex-1 break-words", "{note}" }
                        if let Some(fit) = fit {
                            button {
                                r#type: "button",
                                class: "h-11 shrink-0 rounded-full bg-amber-500/15 px-4 font-medium active:scale-95 md:h-9",
                                title: "Keep only the free time",
                                onclick: move |_| draft.set(fit.clone()),
                                "Trim"
                            }
                        }
                    }
                }
                if let Some(id) = gone {
                    SheetGroup {
                        button {
                            r#type: "button",
                            class: "{ROW} text-rose-600 dark:text-rose-400",
                            onclick: move |_| {
                                hands.delete(&id);
                                on_close.call(());
                            },
                            Trash2 { size: 17 }
                            "Delete entry"
                        }
                    }
                }
            }
        }
    }
}

/// Where an entry is filed, picked at once: what the running card opens.
#[component]
fn FileSheet(services: TimerServices, entry: Entry, on_close: EventHandler<()>) -> Element {
    let hands = use_hands(&services);
    let current = entry.on.clone();
    rsx! {
        Panel { label: "To-do or project", on_close,
            Picker {
                current: current.clone(),
                on_pick: move |on: For| {
                    if on == current || hands.send(plan::file(&entry.id, on)) {
                        on_close.call(());
                    }
                },
                on_close,
            }
        }
    }
}

/// The open to-dos and the projects, with a field that finds one.
#[component]
fn Picker(current: For, on_pick: EventHandler<For>, on_close: EventHandler<()>) -> Element {
    let held = use_context::<Held>();
    let mut query = use_signal(String::new);
    let words = query();
    let blank = words.trim().is_empty();
    let found = choices(&words, &held.0.borrow(), LISTED);
    let filed = current != For::None;
    rsx! {
        div { class: "shrink-0 px-3 pt-3",
            SheetSearch {
                value: words,
                placeholder: "Find a to-do or project",
                on_input: move |typed: String| query.set(typed),
                on_close,
            }
        }
        // As high whatever is found, so nothing jumps while typing.
        div { class: "h-[28rem] min-h-0 shrink overflow-y-auto overscroll-contain pb-[max(0.75rem,env(safe-area-inset-bottom,0px))]",
            if blank {
                button {
                    r#type: "button",
                    class: "flex min-h-12 w-full items-center gap-3 px-4 py-2 text-left text-[16px] text-foreground hover:bg-foreground/[0.04] active:bg-foreground/[0.08] md:min-h-10 md:text-[15px]",
                    onclick: move |_| on_pick.call(For::None),
                    span { class: "w-5 shrink-0" }
                    span { class: "min-w-0 flex-1 truncate", "No project" }
                    if !filed {
                        span { class: "shrink-0 text-primary", Check { size: 16 } }
                    }
                }
            } else if found.is_empty() {
                p { class: "px-5 py-10 text-center text-[15px] text-muted-foreground", "No match" }
            }
            for choice in found {
                ChoiceLine {
                    key: "{choice.key}",
                    chosen: choice.on == current,
                    choice,
                    on_pick: move |choice: Choice| on_pick.call(choice.on),
                }
            }
        }
    }
}
