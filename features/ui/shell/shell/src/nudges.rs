//! What came due while nobody looked, at the top of whatever screen is open:
//! a meeting about to start, a thought put off until today, a timer left
//! running. A tap opens the thing, the cross puts the line away on every
//! device.
//!
//! The frame draws what it is handed: which reminders still matter is the
//! app's to say.

use dioxus::prelude::*;
use kit::environment::use_minute;
use lucide_dioxus::{CalendarClock, Inbox, Timer, X};
use time::Instant;

/// How many lines stand at once; the rest wait behind them.
const AT_ONCE: usize = 2;

/// What a line is about, for its icon and its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NudgeKind {
    /// A meeting, and when it starts.
    Event,
    /// A thought put off until a day that has come.
    Capture,
    /// A timer that has run for a long time, and since when.
    Timer,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nudge {
    /// Which reminder it is, given back when it is opened or put away.
    pub id: String,
    pub kind: NudgeKind,
    pub title: String,
    /// The meeting's start, the thought's day, the timer's start.
    pub at: Instant,
}

/// What a line says under its title at `now`.
pub fn said(kind: NudgeKind, at: Instant, now: Instant) -> String {
    let minutes = (at.0 - now.0).div_euclid(60);
    match kind {
        NudgeKind::Event if minutes >= 60 => format!("In {} h {} min", minutes / 60, minutes % 60),
        NudgeKind::Event if minutes >= 1 => format!("In {minutes} min"),
        NudgeKind::Event if minutes >= -1 => "Now".to_string(),
        NudgeKind::Event => format!("Started {} min ago", -minutes),
        NudgeKind::Capture => "Back in your inbox".to_string(),
        NudgeKind::Timer => format!("Running for {} h", (-minutes).max(0) / 60),
    }
}

/// The lines, over the page: along the top of a phone, in the corner of a
/// desk's window.
#[component]
pub fn Nudges(nudges: Vec<Nudge>, on_open: EventHandler<String>, on_dismiss: EventHandler<String>) -> Element {
    if nudges.is_empty() {
        return rsx! {};
    }
    let more = nudges.len().saturating_sub(AT_ONCE);
    rsx! {
        div {
            class: "pointer-events-none fixed inset-x-3 top-[calc(env(safe-area-inset-top,0px)+0.5rem)] z-40 flex flex-col gap-2 md:left-auto md:right-4 md:top-14 md:w-96",
            role: "status",
            aria_label: "Reminders",
            "data-testid": "nudges",
            for nudge in nudges.into_iter().take(AT_ONCE) {
                NudgeLine { key: "{nudge.id}", nudge, on_open, on_dismiss }
            }
            if more > 0 {
                span { class: "self-center rounded-full bg-popover/90 px-3 py-1 text-xs font-medium text-muted-foreground shadow-lg", "{more} more" }
            }
        }
    }
}

#[component]
fn NudgeLine(nudge: Nudge, on_open: EventHandler<String>, on_dismiss: EventHandler<String>) -> Element {
    let minute = use_minute();
    let words = said(nudge.kind, nudge.at, Instant(minute() * 60));
    let (open, dismiss) = (nudge.id.clone(), nudge.id.clone());
    rsx! {
        div { class: "pointer-events-auto flex min-h-14 items-center gap-1 rounded-2xl border border-border bg-popover pl-3 pr-1.5 text-foreground shadow-2xl",
            button {
                r#type: "button",
                class: "flex min-h-14 min-w-0 flex-1 items-center gap-3 text-left",
                onclick: move |_| on_open.call(open.clone()),
                span { class: "flex size-9 shrink-0 items-center justify-center rounded-full bg-primary/15 text-primary",
                    match nudge.kind {
                        NudgeKind::Event => rsx! { CalendarClock { size: 18 } },
                        NudgeKind::Capture => rsx! { Inbox { size: 18 } },
                        NudgeKind::Timer => rsx! { Timer { size: 18 } },
                    }
                }
                span { class: "flex min-w-0 flex-col",
                    span { class: "truncate text-[15px] font-semibold", "{nudge.title}" }
                    span { class: "text-[13px] text-muted-foreground", "{words}" }
                }
            }
            button {
                r#type: "button",
                class: "flex size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground",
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
        let at = |before: i64| said(NudgeKind::Event, start, Instant(start.0 - before * 60));
        assert_eq!(at(75), "In 1 h 15 min");
        assert_eq!(at(10), "In 10 min");
        assert_eq!(at(0), "Now");
        assert_eq!(at(-7), "Started 7 min ago");
    }

    #[test]
    fn a_long_timer_says_for_how_long() {
        assert_eq!(said(NudgeKind::Timer, Instant(0), Instant(8 * 3600 + 120)), "Running for 8 h");
    }
}
