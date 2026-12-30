//! The focus view: one big clock and what it is for, and nothing else to
//! look at. Ported from old Task's `timer_focus.rs`.
//!
//! A phone has it all together in the middle, the buttons as the timer page
//! has them; from a tablet up the clock has the middle to itself.

use dioxus::prelude::*;
use kit::{format::fmt_hms, states::LoadingState};
use lucide_dioxus::{Check, ChevronLeft, Pause, Play, Square};
use timer::For;

use crate::{
    TimerServices,
    clock::{Clock, Length},
    hands::use_hands,
    plan::Live,
    rows::{PausedRow, RunningRow},
    start::{BESIDE, BIG, NameField, PlaceButton, ROUND, ROW},
};

const DIGITS: &str = "text-[72px] font-semibold leading-none tabular-nums tracking-tighter md:text-[96px] md:tracking-tight";

/// The status over the name, which a phone leaves out.
const STATUS: &str = "mt-3 hidden items-center gap-2 text-[15px] text-muted-foreground md:flex";

/// The clock and today's time under it.
const MIDDLE: &str = "flex flex-col items-center gap-3 py-2 md:flex-1 md:justify-center md:gap-4 md:py-8";

const TODAY: &str = "text-[15px] tabular-nums text-foreground/45 md:text-muted-foreground";

/// The two buttons from a tablet up: side by side, as wide as the column.
const BUTTONS: &str = "mb-auto mt-5 md:mb-0 md:mt-0 md:grid-cols-2 md:gap-3";
const QUIET: &str = "md:h-14 md:w-auto md:gap-2 md:rounded-2xl md:bg-foreground/[0.08] md:text-[17px] md:font-semibold md:text-foreground md:transition-transform md:duration-150 md:active:scale-[0.98]";
const LOUD: &str = "md:h-14 md:w-auto md:gap-2 md:rounded-2xl md:bg-primary md:text-[17px] md:font-semibold md:text-primary-foreground md:transition-transform md:duration-150 md:active:scale-[0.98]";

/// The view, whether something runs, is paused, or nothing is going on.
#[component]
pub(crate) fn Focus(
    services: TimerServices,
    running: Option<RunningRow>,
    paused: Option<PausedRow>,
    today: Live,
    /// Whether anything runs is not known yet.
    waiting: bool,
    /// File the running entry elsewhere.
    on_file: EventHandler<()>,
    /// Back to the entries.
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        // What the screen leaves between the status bar and the tab bar.
        div { class: "mx-auto flex min-h-[calc(100dvh_-_8rem_-_env(safe-area-inset-top,0px)_-_env(safe-area-inset-bottom,0px))] w-full max-w-md flex-col px-5 pb-2 md:min-h-[calc(100dvh_-_5rem)] md:pt-4",
            button {
                r#type: "button",
                class: "-ml-2 flex h-11 shrink-0 items-center gap-0.5 self-start pl-0 pr-3 text-[17px] text-foreground/70 active:opacity-60 md:rounded-full md:pl-1 md:text-[16px] md:text-muted-foreground md:hover:text-foreground md:active:bg-foreground/[0.06] md:active:opacity-100",
                "aria-label": "Back to the timer",
                onclick: move |_| on_close.call(()),
                ChevronLeft { size: 22, class: "size-6 md:size-[22px]" }
                "Timer"
            }
            if let Some(running) = running {
                Working { services, running, today, on_file, on_close }
            } else if let Some(paused) = paused {
                OnHold { services, paused, today, on_close }
            } else if waiting {
                div { class: "pt-4", LoadingState { rows: 1 } }
            } else {
                Idle { services, today }
            }
        }
    }
}

/// The clock of what runs, its name to type over, Pause and Done.
#[component]
fn Working(services: TimerServices, running: RunningRow, today: Live, on_file: EventHandler<()>, on_close: EventHandler<()>) -> Element {
    let hands = use_hands(&services);
    let (pausing, stopping) = (hands.clone(), hands);
    let live = Live {
        banked: 0,
        since: Some(running.started),
    };
    rsx! {
        div { class: STATUS,
            span { class: "size-2 shrink-0 animate-pulse rounded-full bg-sky-400" }
            span { "Running since {running.since}" }
        }
        // One field per entry: another entry's name starts afresh.
        for id in [running.id.clone()] {
            NameField {
                key: "{id}",
                services: services.clone(),
                id,
                name: running.description.clone(),
                hint: running.hint.clone(),
                class: "mt-auto h-11 w-full min-w-0 text-ellipsis bg-transparent text-center text-[22px] font-semibold text-foreground outline-none placeholder:text-foreground/45 md:mt-2 md:h-auto md:text-left md:text-[26px] md:leading-9 md:placeholder:text-muted-foreground/60",
            }
        }
        div { class: "flex min-w-0 justify-center md:mt-3 md:justify-start",
            PlaceButton { place: running.place.clone(), on_file }
        }
        div { class: MIDDLE,
            span { class: DIGITS, Clock { live } }
            span { class: TODAY,
                Clock { live: today }
                " today"
            }
        }
        div { class: "{ROW} {BUTTONS}",
            button {
                r#type: "button",
                class: "{BESIDE} {QUIET}",
                "aria-label": "Pause",
                onclick: move |_| pausing.pause(),
                Pause { size: 20, class: "size-[26px] md:size-5" }
                span { class: "hidden md:inline", "Pause" }
            }
            button {
                r#type: "button",
                class: "{ROUND} {LOUD}",
                "aria-label": "Done",
                onclick: move |_| {
                    stopping.stop();
                    on_close.call(());
                },
                Square { size: 20, class: "fill-current md:hidden" }
                Check { size: 20, class: "hidden md:block" }
                span { class: "hidden md:inline", "Done" }
            }
        }
    }
}

/// What is paused: its time standing still, and the way back to it.
#[component]
fn OnHold(services: TimerServices, paused: PausedRow, today: Live, on_close: EventHandler<()>) -> Element {
    let hands = use_hands(&services);
    let (resuming, leaving) = (hands.clone(), hands);
    let id = paused.id.clone();
    let what = paused.what.clone().unwrap_or_else(|| "No description".to_string());
    rsx! {
        div { class: STATUS,
            span { class: "size-2 shrink-0 rounded-full bg-amber-400" }
            span { "Paused" }
        }
        p { class: "mt-auto line-clamp-3 w-full shrink-0 break-words text-center text-[22px] font-semibold leading-[30px] text-foreground md:mt-2 md:text-left md:text-[26px] md:leading-9",
            "{what}"
        }
        p { class: "flex h-11 items-center justify-center text-[15px] text-foreground/45 md:hidden", "Paused" }
        div { class: "{MIDDLE} text-foreground/45 md:text-amber-700 md:dark:text-amber-200",
            span { class: DIGITS, "{fmt_hms(paused.banked)}" }
            span { class: TODAY, "{fmt_hms(today.banked)} today" }
        }
        div { class: "{ROW} {BUTTONS}",
            button {
                r#type: "button",
                class: "{ROUND} {QUIET}",
                "aria-label": "Resume",
                onclick: move |_| resuming.again(&id),
                Play { size: 20, class: "size-7 fill-current md:size-5 md:fill-none" }
                span { class: "hidden md:inline", "Resume" }
            }
            button {
                r#type: "button",
                class: "{BESIDE} {LOUD}",
                "aria-label": "Done",
                onclick: move |_| {
                    leaving.discard();
                    on_close.call(());
                },
                Check { size: 20, class: "size-[26px] md:size-5" }
                span { class: "hidden md:inline", "Done" }
            }
        }
    }
}

/// Nothing runs: one button, for starting before knowing what to call it.
#[component]
fn Idle(services: TimerServices, today: Live) -> Element {
    let hands = use_hands(&services);
    rsx! {
        div { class: "flex flex-1 flex-col items-center justify-center gap-3 py-8 text-center md:gap-6",
            div { class: "flex flex-col gap-1 text-[17px] text-foreground/45 md:text-[15px] md:text-muted-foreground",
                span { "No timer running" }
                if today.banked > 0 {
                    span { class: "text-[15px] tabular-nums", Length { live: today } " today" }
                }
            }
            div { class: "{BIG} text-foreground/25 md:hidden", "aria-hidden": "true", "0:00:00" }
            button {
                r#type: "button",
                class: "mt-2 flex size-[68px] items-center justify-center rounded-full bg-foreground/10 text-foreground active:opacity-60 md:mt-0 md:size-28 md:bg-primary md:text-primary-foreground md:shadow-lg md:transition-transform md:duration-150 md:active:scale-95 md:active:opacity-100",
                "aria-label": "Start a timer",
                title: "Start a timer",
                onclick: move |_| {
                    hands.start("", For::None);
                },
                Play { size: 40, class: "size-7 fill-current md:size-10 md:fill-none" }
            }
        }
    }
}
