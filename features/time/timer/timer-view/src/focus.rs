//! The focus view: one big clock and what it is for, and nothing else to
//! look at. Ported from old Task's `timer_focus.rs`.

use dioxus::prelude::*;
use kit::format::fmt_hms;
use lucide_dioxus::{Check, ChevronLeft, Pause, Play};
use timer::For;

use crate::{
    TimerServices,
    clock::{Clock, Length},
    hands::use_hands,
    plan::Live,
    rows::{PausedRow, RunningRow},
    start::{NameField, PlaceButton},
};

const DIGITS: &str = "text-[72px] font-semibold leading-none tabular-nums tracking-tight sm:text-[96px]";

const QUIET: &str = "flex h-14 items-center justify-center gap-2 rounded-2xl bg-foreground/[0.08] text-[17px] font-semibold text-foreground transition-transform duration-150 active:scale-[0.98]";

const LOUD: &str = "flex h-14 items-center justify-center gap-2 rounded-2xl bg-primary text-[17px] font-semibold text-primary-foreground transition-transform duration-150 active:scale-[0.98]";

/// The view, whether something runs, is paused, or nothing is going on.
#[component]
pub(crate) fn Focus(
    services: TimerServices,
    running: Option<RunningRow>,
    paused: Option<PausedRow>,
    today: Live,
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
                class: "-ml-2 flex h-11 shrink-0 items-center gap-0.5 self-start rounded-full pl-1 pr-3 text-[16px] text-muted-foreground hover:text-foreground active:bg-foreground/[0.06]",
                "aria-label": "Back to the timer",
                onclick: move |_| on_close.call(()),
                ChevronLeft { size: 22 }
                "Timer"
            }
            if let Some(running) = running {
                Working { services, running, today, on_file, on_close }
            } else if let Some(paused) = paused {
                OnHold { services, paused, today, on_close }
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
        div { class: "mt-3 flex items-center gap-2 text-[15px] text-muted-foreground",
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
                class: "mt-2 w-full min-w-0 text-ellipsis bg-transparent text-[26px] font-semibold leading-9 text-foreground outline-none placeholder:text-muted-foreground/60",
            }
        }
        div { class: "mt-3 flex min-w-0",
            PlaceButton { place: running.place.clone(), on_file }
        }
        div { class: "flex flex-1 flex-col items-center justify-center gap-4 py-8",
            span { class: DIGITS, Clock { live } }
            span { class: "text-[15px] tabular-nums text-muted-foreground",
                Clock { live: today }
                " today"
            }
        }
        div { class: "grid grid-cols-2 gap-3",
            button {
                r#type: "button",
                class: QUIET,
                onclick: move |_| pausing.pause(),
                Pause { size: 20 }
                "Pause"
            }
            button {
                r#type: "button",
                class: LOUD,
                onclick: move |_| {
                    stopping.stop();
                    on_close.call(());
                },
                Check { size: 20 }
                "Done"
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
        div { class: "mt-3 flex items-center gap-2 text-[15px] text-muted-foreground",
            span { class: "size-2 shrink-0 rounded-full bg-amber-400" }
            span { "Paused" }
        }
        p { class: "mt-2 line-clamp-3 break-words text-[26px] font-semibold leading-9 text-foreground", "{what}" }
        div { class: "flex flex-1 flex-col items-center justify-center gap-4 py-8 text-amber-700 dark:text-amber-200",
            span { class: DIGITS, "{fmt_hms(paused.banked)}" }
            span { class: "text-[15px] tabular-nums text-muted-foreground", "{fmt_hms(today.banked)} today" }
        }
        div { class: "grid grid-cols-2 gap-3",
            button {
                r#type: "button",
                class: QUIET,
                onclick: move |_| resuming.again(&id),
                Play { size: 20 }
                "Resume"
            }
            button {
                r#type: "button",
                class: LOUD,
                onclick: move |_| {
                    leaving.discard();
                    on_close.call(());
                },
                Check { size: 20 }
                "Done"
            }
        }
    }
}

/// Nothing runs: one button, for starting before knowing what to call it.
#[component]
fn Idle(services: TimerServices, today: Live) -> Element {
    let hands = use_hands(&services);
    rsx! {
        div { class: "flex flex-1 flex-col items-center justify-center gap-6 py-8 text-center",
            div { class: "flex flex-col gap-1 text-[15px] text-muted-foreground",
                span { "No timer running" }
                if today.banked > 0 {
                    span { class: "tabular-nums", Length { live: today } " today" }
                }
            }
            button {
                r#type: "button",
                class: "flex size-28 items-center justify-center rounded-full bg-primary text-primary-foreground shadow-lg transition-transform duration-150 active:scale-95",
                "aria-label": "Start a timer",
                title: "Start a timer",
                onclick: move |_| {
                    hands.start("", For::None);
                },
                Play { size: 40 }
            }
        }
    }
}
