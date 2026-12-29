//! The top of the timer: the start line, which finds to-dos and projects as
//! you type; the running entry's card, where it is named, filed, paused,
//! stopped and switched; and the card of a paused one.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    components::{Button, ButtonVariant},
    environment::use_environment,
    format::fmt_hms,
};
use lucide_dioxus::{Check, CircleCheck, Folder, Maximize2, Play, RotateCcwClock};
use timer::{EntryId, For, Timers as _};

use crate::{
    Held, TimerServices,
    clock::Clock,
    find::{Choice, choices, lately, mark},
    hands::use_hands,
    plan::{self, Live},
    rows::{PausedRow, RunningRow},
};

/// How many lines the start line offers.
const OFFERED: usize = 8;

/// How long after the last key a name is saved, in milliseconds: short enough
/// that a tap on Stop finds it saved, long enough not to save every letter.
const TYPING_STOPS: u64 = 400;

const ASK: &str = "What are you working on?";

/// "What are you working on?": Enter or Start begins a timer for the words;
/// a line that matches begins one on that to-do or project. Before anything
/// is typed it offers the work done lately.
#[component]
pub(crate) fn StartLine(
    services: TimerServices,
    /// The entry that runs, when this switches away from it.
    #[props(default)]
    from: Option<String>,
    #[props(default)] on_started: Option<EventHandler<()>>,
) -> Element {
    let hands = use_hands(&services);
    let held = use_context::<Held>();
    let switching = from.is_some();
    let mut text = use_signal(String::new);
    // How often it started something: the field is made anew, and empty, with it.
    let mut epoch = use_signal(|| 0u32);
    let mut open = use_signal(|| switching);
    let mut marked = use_signal(|| None::<usize>);
    let found = if open() {
        let stores = held.0.borrow();
        let words = text.read();
        if words.trim().is_empty() {
            lately(&stores, from.map(EntryId).as_ref(), OFFERED)
        } else {
            choices(&words, &stores, OFFERED)
        }
    } else {
        Vec::new()
    };
    let begin = use_callback(move |(what, on): (String, For)| {
        if hands.start(&what, on) {
            text.set(String::new());
            epoch += 1;
            open.set(false);
            marked.set(None);
            if let Some(on_started) = on_started {
                on_started.call(());
            }
        }
    });
    let lines = found.clone();
    let press = use_callback(move |event: KeyboardEvent| {
        let at = *marked.peek();
        match event.key() {
            Key::Named(NamedKey::Enter) if !event.is_composing() => {
                let words = text.peek().trim().to_string();
                if let Some(choice) = at.and_then(|at| lines.get(at).cloned()) {
                    begin.call((choice.what, choice.on));
                } else if !words.is_empty() {
                    begin.call((words, For::None));
                }
            }
            Key::Named(NamedKey::ArrowDown) => {
                event.prevent_default();
                open.set(true);
                marked.set(mark(at, true, lines.len()));
            }
            Key::Named(NamedKey::ArrowUp) => {
                event.prevent_default();
                marked.set(mark(at, false, lines.len()));
            }
            Key::Named(NamedKey::Escape) => {
                open.set(false);
                marked.set(None);
            }
            _ => {}
        }
    });
    rsx! {
        div { class: "relative",
            div { class: "relative z-20 flex items-center gap-2 rounded-2xl border border-border bg-card py-1.5 pl-4 pr-1.5 focus-within:border-sky-500/50",
                for epoch in [epoch()] {
                    input {
                        key: "{epoch}",
                        r#type: "text",
                        class: "h-11 min-w-0 flex-1 bg-transparent text-[16px] text-foreground outline-none placeholder:text-muted-foreground md:h-9 md:text-[15px]",
                        placeholder: if switching { "Switch to..." } else { ASK },
                        "aria-label": if switching { "Switch to" } else { ASK },
                        autocomplete: "off",
                        enterkeyhint: "go",
                        initial_value: "",
                        onmounted: move |mounted: Event<MountedData>| {
                            if switching {
                                spawn(async move {
                                    let _ = mounted.data().set_focus(true).await;
                                });
                            }
                        },
                        onfocus: move |_| open.set(true),
                        oninput: move |event| {
                            text.set(event.value());
                            open.set(true);
                            marked.set(None);
                        },
                        onkeydown: move |event: KeyboardEvent| press.call(event),
                    }
                }
                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center rounded-xl bg-primary text-primary-foreground transition-transform duration-150 hover:bg-primary/80 active:scale-95 md:size-9",
                    "aria-label": if switching { "Switch" } else { "Start" },
                    onclick: move |_| {
                        let words = text.peek().trim().to_string();
                        begin.call((words, For::None));
                    },
                    Play { size: 18 }
                }
            }
            if !found.is_empty() {
                div { class: "fixed inset-0 z-10", onclick: move |_| open.set(false) }
                div { class: "absolute inset-x-0 top-full z-20 mt-1.5 max-h-[45vh] overflow-y-auto overscroll-contain rounded-2xl bg-popover py-1.5 shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)]",
                    for (nth , choice) in found.into_iter().enumerate() {
                        ChoiceLine {
                            key: "{choice.key}",
                            choice,
                            marked: marked() == Some(nth),
                            on_pick: move |choice: Choice| begin.call((choice.what, choice.on)),
                        }
                    }
                }
            }
        }
    }
}

/// One to-do, project or earlier piece of work to pick.
#[component]
pub(crate) fn ChoiceLine(
    choice: Choice,
    /// The arrow keys are on it.
    #[props(default)]
    marked: bool,
    /// It is what is picked now.
    #[props(default)]
    chosen: bool,
    on_pick: EventHandler<Choice>,
) -> Element {
    let look = if marked {
        "bg-foreground/[0.08]"
    } else {
        "hover:bg-foreground/[0.04]"
    };
    let picked = choice.clone();
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-12 w-full items-center gap-3 px-4 py-2 text-left active:bg-foreground/[0.08] md:min-h-10 {look}",
            onclick: move |_| on_pick.call(picked.clone()),
            span { class: "flex w-5 shrink-0 justify-center text-muted-foreground", {icon_of(&choice.on)} }
            span { class: "min-w-0 flex-1 truncate text-[16px] text-foreground md:text-[15px]", "{choice.name}" }
            if let Some(under) = choice.under.clone() {
                span { class: "max-w-[40%] shrink-0 truncate text-[13px] text-muted-foreground", "{under}" }
            }
            if chosen {
                span { class: "shrink-0 text-primary", Check { size: 16 } }
            }
        }
    }
}

fn icon_of(on: &For) -> Element {
    match on {
        For::Project(_) => rsx! {
            Folder { size: 18 }
        },
        For::Todo(_) => rsx! {
            CircleCheck { size: 18 }
        },
        For::Event(_) | For::None => rsx! {
            RotateCcwClock { size: 18 }
        },
    }
}

/// The running entry: its clock, its name to type over, where it is filed,
/// and Pause, Stop and Switch.
#[component]
pub(crate) fn RunningCard(
    services: TimerServices,
    running: RunningRow,
    on_file: EventHandler<()>,
    /// Open the focus view.
    on_focus: EventHandler<()>,
) -> Element {
    let hands = use_hands(&services);
    let mut switching = use_signal(|| false);
    let (pausing, stopping) = (hands.clone(), hands);
    let live = Live {
        banked: 0,
        since: Some(running.started),
    };
    rsx! {
        div { class: "flex flex-col gap-3 rounded-2xl border border-sky-500/40 bg-sky-500/10 p-4 sm:p-5",
            div { class: "flex items-center gap-2",
                span { class: "relative flex size-2.5 shrink-0",
                    span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
                    span { class: "relative inline-flex size-2.5 rounded-full bg-sky-400" }
                }
                span { class: "shrink-0 text-sm text-muted-foreground", "Since {running.since}" }
                span { class: "flex-1" }
                PlaceButton { place: running.place.clone(), on_file }
            }
            div { class: "flex items-center gap-2",
                span { class: "min-w-0 flex-1 font-mono text-[40px] font-semibold leading-none tabular-nums tracking-tight text-sky-700 dark:text-sky-100 sm:text-5xl",
                    Clock { live }
                }
                button {
                    r#type: "button",
                    class: "-mr-2 flex size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground active:scale-95",
                    "aria-label": "Focus view",
                    title: "Focus view",
                    onclick: move |_| on_focus.call(()),
                    Maximize2 { size: 18 }
                }
            }
            // One field per entry: another entry's name starts afresh.
            for id in [running.id.clone()] {
                NameField {
                    key: "{id}",
                    services: services.clone(),
                    id,
                    name: running.description.clone(),
                    hint: running.hint.clone(),
                    class: "w-full min-w-0 text-ellipsis bg-transparent py-1 text-[17px] font-medium text-foreground outline-none placeholder:text-muted-foreground",
                }
            }
            div { class: "flex items-center gap-2",
                Button {
                    variant: ButtonVariant::Secondary,
                    class: "min-h-11 px-5 md:min-h-9",
                    on_click: move |_| pausing.pause(),
                    "Pause"
                }
                Button {
                    variant: ButtonVariant::Destructive,
                    class: "min-h-11 px-5 md:min-h-9",
                    on_click: move |_| stopping.stop(),
                    "Stop"
                }
                span { class: "flex-1" }
                Button {
                    variant: ButtonVariant::Ghost,
                    class: "min-h-11 px-4 md:min-h-9",
                    on_click: move |_| switching.toggle(),
                    if switching() { "Cancel" } else { "Switch" }
                }
            }
            if switching() {
                StartLine {
                    services: services.clone(),
                    from: running.id.clone(),
                    on_started: move |()| switching.set(false),
                }
            }
        }
    }
}

/// Where the running entry is filed; a tap files it elsewhere.
#[component]
pub(crate) fn PlaceButton(place: Option<String>, on_file: EventHandler<()>) -> Element {
    let words = place.unwrap_or_else(|| "No project".to_string());
    rsx! {
        button {
            r#type: "button",
            class: "tap flex h-8 min-w-0 items-center gap-1.5 rounded-full bg-foreground/[0.07] px-3 text-[13px] text-foreground/90 hover:bg-foreground/[0.12] active:scale-[0.97]",
            title: "{words}",
            onclick: move |_| on_file.call(()),
            span { class: "shrink-0 text-muted-foreground", Folder { size: 14 } }
            span { class: "min-w-0 truncate", "{words}" }
        }
    }
}

/// The name of a running entry, saved as it is typed, on Enter and on
/// leaving the field. Nothing is written into the field while it is typed in
/// (on a phone that lands a moment late and eats the next letter): a name
/// that arrives from another device makes a new one, unless this one holds
/// words of its own.
#[component]
pub(crate) fn NameField(
    services: TimerServices,
    id: String,
    name: String,
    /// What it reads while it has no name.
    #[props(default)]
    hint: Option<String>,
    class: String,
) -> Element {
    let hands = use_hands(&services);
    let environment = use_environment();
    let hint = hint.unwrap_or_else(|| ASK.to_string());
    let mut draft = use_signal(|| name.clone());
    let mut seen = use_signal(|| name.clone());
    let mut epoch = use_signal(|| 0u32);
    let mut turn = use_signal(|| 0u64);
    use_effect(use_reactive((&name,), move |(stored,): (String,)| {
        let untouched = draft.peek().trim() == seen.peek().trim();
        let known = draft.peek().trim() == stored.trim();
        if untouched && !known {
            draft.set(stored.clone());
            epoch += 1;
        }
        seen.set(stored);
    }));
    // Typed and not saved yet. The field can go in that moment (a tap on Stop
    // or on another screen, which on a phone does not leave the field first),
    // and saves it on its way out; to the service, as its signals go too.
    let unsaved = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    use_drop({
        let (unsaved, timers, id) = (unsaved.clone(), services.timers.clone(), EntryId(id.clone()));
        move || {
            if let Some(words) = unsaved.take() {
                let _ = timers.execute(plan::rename(&id, &words));
            }
        }
    });
    let save = use_callback({
        let unsaved = unsaved.clone();
        move |()| {
            *unsaved.borrow_mut() = None;
            let said = draft.peek().trim().to_string();
            if said != name.trim() {
                hands.send(plan::rename(&EntryId(id.clone()), &said));
            }
        }
    });
    // Saved once the typing stops for a moment.
    let typed = use_callback(move |words: String| {
        *unsaved.borrow_mut() = Some(words.clone());
        draft.set(words);
        let mine = *turn.peek() + 1;
        turn.set(mine);
        let environment = environment.clone();
        spawn(async move {
            environment.sleep_millis(TYPING_STOPS).await;
            if *turn.peek() == mine {
                save.call(());
            }
        });
    });
    let first = draft.peek().clone();
    rsx! {
        for epoch in [epoch()] {
            input {
                key: "{epoch}",
                r#type: "text",
                class: "{class}",
                "aria-label": ASK,
                placeholder: "{hint}",
                autocomplete: "off",
                enterkeyhint: "done",
                initial_value: "{first}",
                oninput: move |event| typed.call(event.value()),
                onblur: move |_| save.call(()),
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                        save.call(());
                        let _ = document::eval("document.activeElement && document.activeElement.blur()");
                    }
                },
            }
        }
    }
}

/// The paused entry: the time it banked, standing still, and the way back.
#[component]
pub(crate) fn PausedCard(services: TimerServices, paused: PausedRow) -> Element {
    let hands = use_hands(&services);
    let (resuming, discarding) = (hands.clone(), hands);
    let id = paused.id.clone();
    let what = paused.what.clone().unwrap_or_else(|| "No description".to_string());
    rsx! {
        div { class: "flex flex-col gap-3 rounded-2xl border border-amber-500/40 bg-amber-500/10 p-4 sm:p-5",
            div { class: "flex items-center gap-2",
                span { class: "size-2.5 rounded-full bg-amber-400" }
                span { class: "text-sm text-muted-foreground", "Paused" }
            }
            div { class: "font-mono text-[40px] font-semibold leading-none tabular-nums tracking-tight text-amber-700 dark:text-amber-100 sm:text-5xl",
                "{fmt_hms(paused.banked)}"
            }
            p { class: "line-clamp-2 break-words py-1 text-[17px] font-medium text-foreground", "{what}" }
            div { class: "flex items-center gap-2",
                Button {
                    class: "min-h-11 px-5 md:min-h-9",
                    on_click: move |_| resuming.again(&id),
                    "Resume"
                }
                Button {
                    variant: ButtonVariant::Ghost,
                    class: "min-h-11 px-5 md:min-h-9",
                    on_click: move |_| discarding.discard(),
                    "Discard"
                }
            }
        }
    }
}
