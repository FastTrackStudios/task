//! A phone's foot: the five screens as symbols with their words, the capture
//! button beside them, and over both the row of the timer that runs.
//!
//! It stands flush on the edge of the screen and goes while the keyboard is
//! up. How much of a page it covers is `var(--bar)`: the kit's `tailwind.css`
//! works it out, and sees the timer's row by its `data-timer-row`.

use dioxus::prelude::*;
use kit::signals::set_if_changed;
use lucide_dioxus::{Square, SquarePen, Timer};

use crate::{Place, Running, chrome::badge, timer_widget::Counting};

/// The screen you are on, pressed again: back to its top.
const TO_TOP: &str = "window.scrollTo({ top: 0, behavior: 'smooth' });";

/// Whether the running timer has its row on a page: not on the timer's own,
/// and not where the inbox has its Process button.
fn has_timer_row(current: Place, inbox_waiting: usize) -> bool {
    match current {
        Place::Timer => false,
        Place::Inbox => inbox_waiting == 0,
        _ => true,
    }
}

/// The number beside a tab: how many captures wait, unless the inbox is what
/// the person is looking at.
fn tab_count(place: Place, current: Place, inbox_waiting: usize) -> Option<String> {
    badge(inbox_waiting).filter(|_| place == Place::Inbox && current != Place::Inbox)
}

/// The foot.
#[component]
pub(crate) fn Foot(
    current: Place,
    inbox_waiting: usize,
    running: Option<Running>,
    /// The timer runs on something that is done already.
    running_done: bool,
    on_go: EventHandler<Place>,
    on_capture: EventHandler<()>,
    on_start_timer: Option<EventHandler<String>>,
    on_stop_timer: Option<EventHandler<()>>,
) -> Element {
    let timing = running.is_some();
    let tab = current.on_phone();
    rsx! {
        div {
            class: "fixed inset-x-0 bottom-0 z-30 bg-background md:hidden [.kb-open_&]:hidden",
            // A phone on its side.
            style: "padding-left: env(safe-area-inset-left, 0px); padding-right: env(safe-area-inset-right, 0px);",
            if let Some(running) = running.filter(|_| has_timer_row(current, inbox_waiting)) {
                TimerRow { running, done: running_done, on_go, on_stop: on_stop_timer }
            }
            nav {
                class: "flex items-center border-t border-foreground/8 pl-1.5 pr-3",
                style: "height: var(--bar-tabs); padding-bottom: max(0px, env(safe-area-inset-bottom, 0px) - 12px);",
                "aria-label": "Screens",
                for place in Place::SCREENS {
                    button {
                        key: "{place.label()}",
                        r#type: "button",
                        class: if place == tab { "relative flex h-[54px] min-w-0 flex-1 flex-col items-center justify-center gap-1 text-foreground active:opacity-60 [&_svg]:stroke-[1.8]" } else { "relative flex h-[54px] min-w-0 flex-1 flex-col items-center justify-center gap-1 text-foreground/48 active:opacity-60 [&_svg]:stroke-[1.8]" },
                        "aria-label": "{place.label()}",
                        "aria-current": if place == tab { "page" },
                        onclick: move |_| {
                            if place == tab {
                                let _ = document::eval(TO_TOP);
                            }
                            on_go.call(place);
                        },
                        {place.icon(24)}
                        span { class: "text-[10.5px] font-medium leading-[13px]", "{place.label()}" }
                        if let Some(count) = tab_count(place, current, inbox_waiting) {
                            span { class: "absolute left-[calc(50%+9px)] top-0.5 rounded-md bg-background px-[3px] py-px text-[11px] font-bold leading-none tabular-nums text-lilac", "{count}" }
                        }
                    }
                }
                CaptureButton { timing, on_go, on_capture, on_start_timer }
            }
        }
    }
}

/// The timer that runs: a tap opens it, the square stops it.
#[component]
fn TimerRow(running: Running, done: bool, on_go: EventHandler<Place>, on_stop: Option<EventHandler<()>>) -> Element {
    let Running { what, started } = running;
    rsx! {
        div {
            class: "flex h-[52px] items-center border-t border-foreground/8 pr-2",
            "data-timer-row": "true",
            button {
                r#type: "button",
                class: "flex h-full min-w-0 flex-1 items-center gap-3 pl-5 pr-3 text-left text-[17px] text-foreground active:bg-foreground/5",
                title: "Open the timer",
                onclick: move |_| on_go.call(Place::Timer),
                span { class: "size-2 shrink-0 rounded-full bg-sky-400" }
                span { class: "flex min-w-0 flex-1 flex-col",
                    span { class: "truncate font-medium leading-snug", "{what}" }
                    if done {
                        span { class: "truncate text-[13px] leading-tight text-foreground/45", "Done already" }
                    }
                }
                Counting { started, class: "shrink-0 font-semibold tabular-nums" }
            }
            if let Some(on_stop) = on_stop {
                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center text-foreground active:opacity-60",
                    "aria-label": "Stop the timer",
                    onclick: move |_| on_stop.call(()),
                    Square { size: 15, fill: "currentColor" }
                }
            }
        }
    }
}

/// How far the capture button travels up to mean "start a timer".
const SWIPE_TIMER: f64 = 36.0;

/// How far a finger that went down at `from` has lifted the button by `now`:
/// up counts, down does not.
fn lifted(from: f64, now: f64) -> f64 {
    (from - now).max(0.0)
}

/// Whether letting go there starts a timer.
fn starts_timer(lift: f64) -> bool {
    lift >= SWIPE_TIMER
}

/// The one bright thing on a phone. A tap captures. A swipe up starts a timer
/// and opens it, for when you are starting before you know what to call it;
/// while one runs it opens that.
#[component]
fn CaptureButton(
    /// A timer runs already.
    timing: bool,
    on_go: EventHandler<Place>,
    on_capture: EventHandler<()>,
    on_start_timer: Option<EventHandler<String>>,
) -> Element {
    let mut from = use_signal(|| None::<f64>);
    let mut lift = use_signal(|| 0.0_f64);
    // A swipe may end in a click too, which is not a tap.
    let mut swiped = use_signal(|| false);
    let ready = starts_timer(lift());
    let class = if ready {
        "bg-sky-400 text-black"
    } else {
        "bg-primary text-primary-foreground active:opacity-80"
    };
    // Under the finger it follows at once; let go, it settles back.
    let style = if lift() > 0.0 {
        format!("transform: translateY(-{:.0}px);", lift().min(48.0))
    } else {
        "transition: transform 0.2s ease-out;".to_string()
    };
    let label = if on_start_timer.is_some() {
        "Capture. Swipe up to start a timer"
    } else {
        "Capture"
    };
    rsx! {
        button {
            r#type: "button",
            "data-testid": "capture-button",
            class: "ml-1.5 flex size-[54px] shrink-0 touch-none items-center justify-center rounded-full {class}",
            style: "{style}",
            "aria-label": "{label}",
            ontouchstart: move |event: TouchEvent| {
                swiped.set(false);
                if on_start_timer.is_some() {
                    from.set(event.touches().first().map(|touch| touch.client_coordinates().y));
                }
            },
            ontouchmove: move |event: TouchEvent| {
                if let (Some(from), Some(touch)) = (from(), event.touches().first()) {
                    set_if_changed(&mut lift, lifted(from, touch.client_coordinates().y).round());
                }
            },
            // A swipe the system takes over ends in a cancel, not an end.
            ontouchcancel: move |_| {
                from.set(None);
                lift.set(0.0);
            },
            ontouchend: move |_| {
                let start = starts_timer(lift());
                from.set(None);
                lift.set(0.0);
                if let Some(on_start) = on_start_timer.filter(|_| start) {
                    swiped.set(true);
                    if !timing {
                        on_start.call(String::new());
                    }
                    on_go.call(Place::Timer);
                }
            },
            onclick: move |_| {
                if swiped() {
                    swiped.set(false);
                } else {
                    on_capture.call(());
                }
            },
            if ready {
                Timer { size: 24 }
            } else {
                SquarePen { size: 24 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_up_past_36_pixels_starts_a_timer() {
        assert!(starts_timer(lifted(800.0, 764.0)));
        assert!(!starts_timer(lifted(800.0, 765.0)));
        assert!(!starts_timer(lifted(800.0, 900.0)), "down is not up");
    }

    #[test]
    fn the_running_timer_has_a_row_but_on_its_page_and_beside_the_process_button() {
        for place in [Place::Today, Place::Todos, Place::Calendar, Place::Settings] {
            assert!(has_timer_row(place, 3), "{place:?}");
        }
        assert!(!has_timer_row(Place::Timer, 0));
        assert!(!has_timer_row(Place::Inbox, 3));
        assert!(has_timer_row(Place::Inbox, 0), "nothing to process, no button");
    }

    #[test]
    fn the_count_is_on_the_inboxs_tab_until_it_is_open() {
        assert_eq!(tab_count(Place::Inbox, Place::Today, 22).as_deref(), Some("22"));
        assert_eq!(tab_count(Place::Inbox, Place::Inbox, 22), None);
        assert_eq!(tab_count(Place::Todos, Place::Today, 22), None);
        assert_eq!(tab_count(Place::Inbox, Place::Today, 0), None);
    }
}
