//! What is about to start, on whatever screen is open: a meeting, or a to-do
//! with a time. A tap opens the thing, the cross puts the line away on every
//! device.
//!
//! The frame draws what it is handed: which reminders still matter is the
//! app's to say.

use dioxus::prelude::*;
use kit::environment::use_minute;
use lucide_dioxus::{CalendarClock, X};
use time::Instant;

/// How many lines stand at once on a desk; a phone has room for the first.
const AT_ONCE: usize = 2;

/// One line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nudge {
    /// Which reminder it is, given back when it is opened or put away.
    pub id: String,
    pub title: String,
    /// When it starts.
    pub at: Instant,
}

/// What a line says about a start at `at` when it is `now`.
pub fn said(at: Instant, now: Instant) -> String {
    let minutes = (at.0 - now.0).div_euclid(60);
    match minutes {
        60.. => format!("In {} h {} min", minutes / 60, minutes % 60),
        1.. => format!("In {minutes} min"),
        -1..=0 => "Now".to_string(),
        _ => format!("Started {} min ago", -minutes),
    }
}

/// The lines: a row over the page on a phone, which the page makes room for
/// (`--lines`, see the frame's `main`), and the quiet corner of a desk's
/// window, clear of the page's own controls and of the toasts.
#[component]
pub fn Nudges(nudges: Vec<Nudge>, on_open: EventHandler<String>, on_dismiss: EventHandler<String>) -> Element {
    if nudges.is_empty() {
        return rsx! {};
    }
    rsx! {
        div {
            class: "md:pointer-events-none md:fixed md:bottom-28 md:right-4 md:z-40 md:flex md:w-80 md:flex-col md:gap-2",
            role: "status",
            aria_label: "Starting soon",
            "data-testid": "nudges",
            "data-lines": "true",
            for nudge in nudges.into_iter().take(AT_ONCE) {
                NudgeLine { key: "{nudge.id}", nudge, on_open, on_dismiss }
            }
        }
    }
}

#[component]
fn NudgeLine(nudge: Nudge, on_open: EventHandler<String>, on_dismiss: EventHandler<String>) -> Element {
    let minute = use_minute();
    let words = said(nudge.at, Instant(minute() * 60));
    let (open, dismiss) = (nudge.id.clone(), nudge.id.clone());
    rsx! {
        div { class: "flex h-12 items-center border-b border-foreground/7 pl-5 pr-2 text-foreground max-md:not-first:hidden md:pointer-events-auto md:h-14 md:rounded-2xl md:border md:border-border md:bg-popover md:pl-4 md:shadow-2xl",
            button {
                r#type: "button",
                class: "flex h-full min-w-0 flex-1 items-center gap-3 text-left active:opacity-60",
                onclick: move |_| on_open.call(open.clone()),
                span { class: "shrink-0 text-lilac", CalendarClock { size: 20 } }
                span { class: "min-w-0 flex-1 truncate text-[16px] md:text-sm md:font-medium", "{nudge.title}" }
                span { class: "shrink-0 text-[14px] tabular-nums text-foreground/50 md:text-[13px]", "{words}" }
            }
            button {
                r#type: "button",
                class: "flex size-11 shrink-0 items-center justify-center rounded-full text-foreground/40 active:opacity-60 md:size-9 md:hover:text-foreground",
                aria_label: "Put away {nudge.title}",
                onclick: move |_| on_dismiss.call(dismiss.clone()),
                X { size: 17 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meeting_counts_down_and_says_when_it_has_begun() {
        let start = Instant(36_000);
        let at = |before: i64| said(start, Instant(start.0 - before * 60));
        assert_eq!(at(75), "In 1 h 15 min");
        assert_eq!(at(10), "In 10 min");
        assert_eq!(at(0), "Now");
        assert_eq!(at(-7), "Started 7 min ago");
    }
}
