//! The top of the timer: the start line, which finds to-dos and projects as
//! you type; the running entry's card, where it is named, filed, paused,
//! stopped and switched; and the card of a paused one.
//!
//! On a phone the three are one thing that stays where it is: what it is for,
//! the big clock under it, and one round button. From a tablet up they are
//! the cards.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    components::{Button, ButtonVariant},
    environment::use_environment,
    format::fmt_hms,
};
use lucide_dioxus::{Check, CircleCheck, Folder, Maximize2, Pause, Play, RotateCcwClock, Square, X};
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

/// The clock on a phone.
pub(crate) const BIG: &str = "text-[68px] font-semibold leading-[1.15] tracking-tighter tabular-nums";

/// A phone's one round button, in the middle of its row, with a symbol
/// beside it. What they are from a tablet up is added where they stand.
pub(crate) const ROW: &str = "grid w-full grid-cols-[1fr_auto_1fr] items-center gap-5";
pub(crate) const ROUND: &str = "col-start-2 row-start-1 flex size-[68px] shrink-0 items-center justify-center rounded-full bg-foreground/10 text-foreground active:opacity-60 md:col-auto md:row-auto md:active:opacity-100";
pub(crate) const BESIDE: &str = "col-start-3 row-start-1 flex size-11 shrink-0 items-center justify-center justify-self-start text-foreground/70 active:opacity-60 md:col-auto md:row-auto md:justify-self-auto md:active:opacity-100";

/// The card of an entry: on a phone no card at all.
const CARD: &str = "flex flex-col items-center px-5 pb-[30px] pt-6 md:items-stretch md:gap-3 md:rounded-2xl md:border md:p-5";

/// The clock on a card, before its colour.
const CARD_CLOCK: &str = "text-[68px] font-semibold leading-[1.15] tracking-tighter tabular-nums md:min-w-0 md:flex-1 md:font-mono md:text-5xl md:leading-none md:tracking-tight";

/// A button on a card, from a tablet up, before its colour: the kit's.
const CARD_BUTTON: &str = "md:h-9 md:w-auto md:rounded-lg md:px-5 md:text-sm md:font-medium md:transition-colors focus-visible:outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50";

/// The parts of a start line.
struct Look {
    all: &'static str,
    line: &'static str,
    field: &'static str,
    go: &'static str,
    play: &'static str,
    offers: &'static str,
}

/// On the page, and inside the running card: a box with its offers under it.
/// On a phone the name over the big clock, and the round button under that.
const ON_PAGE: Look = Look {
    all: "relative",
    line: "flex flex-col items-center px-5 pb-[30px] pt-6 md:relative md:z-20 md:flex-row md:gap-2 md:rounded-2xl md:border md:border-border md:bg-card md:py-1.5 md:pl-4 md:pr-1.5 md:focus-within:border-sky-500/50",
    field: "relative z-20 -mb-2 h-11 w-full min-w-0 bg-transparent text-center text-[17px] text-foreground outline-none placeholder:text-foreground/45 md:mb-0 md:h-9 md:w-auto md:flex-1 md:text-left md:text-[15px] md:placeholder:text-muted-foreground",
    go: "relative z-20 mt-5 flex size-[68px] shrink-0 items-center justify-center rounded-full bg-foreground/10 text-foreground active:opacity-60 md:mt-0 md:size-9 md:rounded-xl md:bg-primary md:text-primary-foreground md:transition-transform md:duration-150 md:hover:bg-primary/80 md:active:scale-95 md:active:opacity-100",
    play: "size-7 fill-current md:size-[18px] md:fill-none",
    offers: "absolute inset-x-4 top-[4.5rem] z-20 max-h-[calc(var(--vv-h,100dvh)_-_14rem)] overflow-y-auto overscroll-contain rounded-[22px] bg-popover py-1.5 shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)] md:inset-x-0 md:top-full md:mt-1.5 md:max-h-[45vh] md:rounded-2xl",
};

/// In a phone's sheet: a line with its offers under it, as high whatever is
/// found, so nothing jumps while typing.
const IN_SHEET: Look = Look {
    all: "flex min-h-0 flex-col",
    line: "flex shrink-0 items-center border-b border-foreground/7 pl-5 pr-2",
    field: "h-[54px] min-w-0 flex-1 bg-transparent text-[17px] text-foreground outline-none placeholder:text-foreground/35",
    go: "flex size-11 shrink-0 items-center justify-center text-foreground active:opacity-60",
    play: "size-6 fill-current",
    offers: "h-[28rem] min-h-0 shrink overflow-y-auto overscroll-contain pb-[max(0.75rem,env(safe-area-inset-bottom,0px))]",
};

/// "What are you working on?": Enter or Start begins a timer for the words;
/// a line that matches begins one on that to-do or project. Before anything
/// is typed it offers the work done lately.
#[component]
pub(crate) fn StartLine(
    services: TimerServices,
    /// The entry that runs, when this switches away from it.
    #[props(default)]
    from: Option<String>,
    /// It is in a sheet, not on the page.
    #[props(default)]
    in_sheet: bool,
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
    let look = if in_sheet { &IN_SHEET } else { &ON_PAGE };
    rsx! {
        div { class: look.all,
            div { class: look.line,
                for epoch in [epoch()] {
                    input {
                        key: "{epoch}",
                        r#type: "text",
                        class: look.field,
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
                if !in_sheet {
                    div { class: "{BIG} text-foreground/25 md:hidden", "aria-hidden": "true", "0:00:00" }
                }
                button {
                    r#type: "button",
                    class: look.go,
                    "aria-label": if switching { "Switch" } else { "Start" },
                    onclick: move |_| {
                        let words = text.peek().trim().to_string();
                        begin.call((words, For::None));
                    },
                    Play { size: 18, class: "{look.play}" }
                }
            }
            if !found.is_empty() && !in_sheet {
                div { class: "fixed inset-0 z-10", onclick: move |_| open.set(false) }
            }
            if !found.is_empty() || in_sheet {
                div { class: look.offers,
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
            class: "flex w-full items-center gap-3.5 pl-5 text-left active:bg-foreground/5 md:min-h-10 md:gap-3 md:px-4 md:py-2 md:active:bg-foreground/[0.08] {look}",
            onclick: move |_| on_pick.call(picked.clone()),
            span { class: "flex w-[22px] shrink-0 justify-center text-foreground/50 md:w-5 md:text-muted-foreground", {icon_of(&choice.on)} }
            // Under one another on a phone, where a long name needs the line.
            span { class: "flex min-h-[54px] min-w-0 flex-1 items-center gap-3 border-b border-foreground/7 py-2 pr-5 md:min-h-0 md:border-0 md:p-0",
                span { class: "flex min-w-0 flex-1 flex-col md:flex-row md:items-center md:gap-3",
                    span { class: "min-w-0 truncate text-[17px] leading-[22px] text-foreground md:flex-1 md:text-[15px]", "{choice.name}" }
                    if let Some(under) = choice.under.clone() {
                        span { class: "min-w-0 truncate text-[14px] leading-5 text-foreground/45 md:max-w-[40%] md:shrink-0 md:text-[13px] md:text-muted-foreground", "{under}" }
                    }
                }
                if chosen {
                    span { class: "shrink-0 text-primary", Check { size: 18 } }
                }
            }
        }
    }
}

fn icon_of(on: &For) -> Element {
    match on {
        For::Project(_) => rsx! {
            Folder { size: 18, class: "size-[22px] md:size-[18px]" }
        },
        For::Todo(_) => rsx! {
            CircleCheck { size: 18, class: "size-[22px] md:size-[18px]" }
        },
        For::Event(_) | For::None => rsx! {
            RotateCcwClock { size: 18, class: "size-[22px] md:size-[18px]" }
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
        div { class: "{CARD} md:border-sky-500/40 md:bg-sky-500/10",
            // On a phone these are the first row's facts and the menu's lines.
            div { class: "hidden items-center gap-2 md:flex",
                span { class: "relative flex size-2.5 shrink-0",
                    span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
                    span { class: "relative inline-flex size-2.5 rounded-full bg-sky-400" }
                }
                span { class: "shrink-0 text-sm text-muted-foreground", "Since {running.since}" }
                span { class: "flex-1" }
                PlaceButton { place: running.place.clone(), on_file }
            }
            div { class: "flex items-center md:gap-2",
                span { class: "{CARD_CLOCK} text-foreground md:text-sky-700 md:dark:text-sky-100", Clock { live } }
                button {
                    r#type: "button",
                    class: "-mr-2 hidden size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground active:scale-95 md:flex",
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
                    class: "order-first -mb-2 h-11 w-full min-w-0 text-ellipsis bg-transparent text-center text-[17px] text-foreground/60 outline-none placeholder:text-foreground/45 md:order-none md:mb-0 md:h-auto md:py-1 md:text-left md:font-medium md:text-foreground md:placeholder:text-muted-foreground",
                }
            }
            div { class: "{ROW} mt-5 md:mt-0 md:flex md:gap-2",
                button {
                    r#type: "button",
                    class: "{BESIDE} {CARD_BUTTON} md:bg-secondary md:text-secondary-foreground md:hover:bg-secondary/80",
                    "aria-label": "Pause",
                    onclick: move |_| pausing.pause(),
                    Pause { size: 26, class: "md:hidden" }
                    span { class: "hidden md:inline", "Pause" }
                }
                button {
                    r#type: "button",
                    class: "{ROUND} {CARD_BUTTON} md:bg-destructive/10 md:text-destructive md:hover:bg-destructive/20 md:dark:bg-destructive/20 md:dark:hover:bg-destructive/30",
                    "aria-label": "Stop",
                    onclick: move |_| stopping.stop(),
                    Square { size: 20, class: "fill-current md:hidden" }
                    span { class: "hidden md:inline", "Stop" }
                }
                span { class: "hidden flex-1 md:block" }
                Button {
                    variant: ButtonVariant::Ghost,
                    class: "hidden px-4 md:inline-flex",
                    on_click: move |_| switching.toggle(),
                    if switching() { "Cancel" } else { "Switch" }
                }
            }
            // A phone switches in a sheet, from the menu.
            if switching() {
                div { class: "hidden md:block",
                    StartLine {
                        services: services.clone(),
                        from: running.id.clone(),
                        on_started: move |()| switching.set(false),
                    }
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
            class: "flex h-11 min-w-0 max-w-full items-center gap-1.5 text-[15px] text-foreground/45 active:opacity-60 md:tap md:h-8 md:rounded-full md:bg-foreground/[0.07] md:px-3 md:text-[13px] md:text-foreground/90 md:hover:bg-foreground/[0.12] md:active:scale-[0.97] md:active:opacity-100",
            title: "{words}",
            onclick: move |_| on_file.call(()),
            span { class: "shrink-0 md:text-muted-foreground", Folder { size: 14, class: "size-[18px] md:size-[14px]" } }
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
        div { class: "{CARD} md:border-amber-500/40 md:bg-amber-500/10",
            div { class: "hidden items-center gap-2 md:flex",
                span { class: "size-2.5 rounded-full bg-amber-400" }
                span { class: "text-sm text-muted-foreground", "Paused" }
            }
            div { class: "{CARD_CLOCK} text-foreground/45 md:text-amber-700 md:dark:text-amber-100", "{fmt_hms(paused.banked)}" }
            p { class: "order-first -mb-2 flex h-11 max-w-full items-center text-[17px] text-foreground/60 md:order-none md:mb-0 md:block md:h-auto md:py-1 md:font-medium md:text-foreground",
                span { class: "min-w-0 truncate md:line-clamp-2 md:whitespace-normal md:break-words", "{what}" }
                span { class: "shrink-0 whitespace-pre md:hidden", " · paused" }
            }
            div { class: "{ROW} mt-5 md:mt-0 md:flex md:gap-2",
                button {
                    r#type: "button",
                    class: "{ROUND} {CARD_BUTTON} md:bg-primary md:text-primary-foreground md:hover:bg-primary/80",
                    "aria-label": "Resume",
                    onclick: move |_| resuming.again(&id),
                    Play { size: 28, class: "fill-current md:hidden" }
                    span { class: "hidden md:inline", "Resume" }
                }
                button {
                    r#type: "button",
                    class: "{BESIDE} {CARD_BUTTON} md:text-foreground md:hover:bg-accent md:hover:text-accent-foreground",
                    "aria-label": "Discard",
                    onclick: move |_| discarding.discard(),
                    X { size: 26, class: "md:hidden" }
                    span { class: "hidden md:inline", "Discard" }
                }
            }
        }
    }
}
