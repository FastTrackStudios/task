//! The timer in a desk's top bar: a box to say what you are doing and start,
//! the running clock with Switch, Pause and Stop, and the time logged today.
//!
//! A pause is a stop that remembers: the time so far is logged, and the bar
//! goes on offering the same work until something else starts. It is the
//! bar's own memory, gone with the window.

use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_second_tick},
    format::fmt_hms,
};
use lucide_dioxus::{ChevronDown, Pause, Play, Square};
use time::Instant;

use crate::{Place, Running};

/// Seconds since `started`, never less than none (a clock set back).
pub(crate) fn elapsed(started: Instant, now: Instant) -> i64 {
    (now.0 - started.0).max(0)
}

/// A clock that counts from `started`, over the seconds `before` it: the one
/// element that is drawn again every second.
#[component]
pub(crate) fn Counting(started: Instant, #[props(default)] before: i64, class: String) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let seconds = before + elapsed(started, environment.now());
    rsx! {
        span { class: "{class}", "{fmt_hms(seconds)}" }
    }
}

/// The dot of a clock that runs.
#[component]
pub(crate) fn LiveDot() -> Element {
    rsx! {
        span { class: "relative flex size-2 shrink-0",
            span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
            span { class: "relative inline-flex size-2 rounded-full bg-sky-400" }
        }
    }
}

/// What was paused: its name, and how long it had run.
#[derive(Debug, Clone, PartialEq)]
struct Paused {
    what: String,
    ran: i64,
}

const BUTTON: &str =
    "flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors pointer-coarse:size-11";
const FIELD: &str = "bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground";

/// The widget. Its buttons are there when the app answers them.
#[component]
pub(crate) fn TimerWidget(
    running: Option<Running>,
    /// It runs on something that is done already.
    done: bool,
    /// Seconds logged today, without the running clock.
    logged: i64,
    on_go: EventHandler<Place>,
    on_start: Option<EventHandler<String>>,
    on_stop: Option<EventHandler<()>>,
) -> Element {
    let environment = use_environment();
    let mut paused = use_signal(|| None::<Paused>);
    let mut switching = use_signal(|| false);
    // Something started (here, on the phone, in a list): what was paused is
    // not what comes next any more.
    use_effect(use_reactive((&running,), move |(running,)| {
        if running.is_some() {
            paused.set(None);
        }
        switching.set(false);
    }));
    let total = (logged > 0).then(|| {
        let started = running.as_ref().map(|running| running.started);
        rsx! { DayTotal { logged, started } }
    });
    let start = move |what: String| {
        paused.set(None);
        switching.set(false);
        if let Some(on_start) = on_start {
            on_start.call(what);
        }
    };

    if let Some(running) = running {
        let mut start = start;
        let (what, started) = (running.what.clone(), running.started);
        return rsx! {
            {total}
            div { class: "relative flex items-center gap-2 rounded-lg border border-sky-500/40 bg-sky-500/10 py-1 pl-2.5 pr-1.5",
                button {
                    r#type: "button",
                    class: "flex items-center gap-2 pointer-coarse:min-h-9",
                    title: "Open the timer",
                    onclick: move |_| on_go.call(Place::Timer),
                    LiveDot {}
                    if !running.what.is_empty() {
                        span { class: "max-w-[10rem] truncate text-xs text-foreground", "{running.what}" }
                    }
                    if done {
                        span { class: "text-xs text-muted-foreground", "done already" }
                    }
                    Counting { started, class: "font-mono text-sm font-semibold tabular-nums text-sky-400" }
                }
                if on_start.is_some() {
                    button {
                        r#type: "button",
                        class: "{BUTTON} hover:bg-sky-500/20 hover:text-sky-400",
                        title: "Switch to something else",
                        "aria-label": "Switch to something else",
                        "aria-expanded": "{switching()}",
                        onclick: move |_| switching.toggle(),
                        ChevronDown { size: 14 }
                    }
                }
                if let (Some(_), Some(on_stop)) = (on_start, on_stop) {
                    button {
                        r#type: "button",
                        class: "{BUTTON} hover:bg-amber-500/15 hover:text-amber-400",
                        title: "Pause the timer",
                        "aria-label": "Pause the timer",
                        onclick: move |_| {
                            let ran = elapsed(started, environment.now());
                            paused.set(Some(Paused { what: what.clone(), ran }));
                            on_stop.call(());
                        },
                        Pause { size: 14 }
                    }
                }
                if let Some(on_stop) = on_stop {
                    button {
                        r#type: "button",
                        class: "{BUTTON} hover:bg-destructive/10 hover:text-rose-400",
                        title: "Stop the timer",
                        "aria-label": "Stop the timer",
                        onclick: move |_| on_stop.call(()),
                        Square { size: 14 }
                    }
                }
                if switching() {
                    div { class: "fixed inset-0 z-40", onclick: move |_| switching.set(false) }
                    div { class: "absolute right-0 top-full z-50 mt-2 w-72 rounded-xl border border-border bg-popover p-2 shadow-xl",
                        StartField {
                            placeholder: "Switch to",
                            class: "w-full",
                            focused: true,
                            on_start: move |what: String| start(what),
                            on_leave: move |()| switching.set(false),
                        }
                    }
                }
            }
        };
    }

    let mut start = start;
    if let Some(Paused { what, ran }) = paused() {
        let again = what.clone();
        return rsx! {
            {total}
            div { class: "flex items-center gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 py-1 pl-2.5 pr-1.5",
                span { class: "flex shrink-0 items-center text-amber-400", Pause { size: 12 } }
                span { class: "max-w-[9rem] truncate text-xs text-foreground", "{what}" }
                span { class: "font-mono text-sm font-semibold tabular-nums text-amber-400", "{fmt_hms(ran)}" }
                button {
                    r#type: "button",
                    class: "{BUTTON} hover:bg-sky-500/20 hover:text-sky-400",
                    title: "Go on with it",
                    "aria-label": "Go on with it",
                    onclick: move |_| start(again.clone()),
                    Play { size: 14 }
                }
                button {
                    r#type: "button",
                    class: "{BUTTON} hover:bg-destructive/10 hover:text-rose-400",
                    title: "Leave it stopped",
                    "aria-label": "Leave it stopped",
                    onclick: move |_| paused.set(None),
                    Square { size: 14 }
                }
            }
        };
    }

    rsx! {
        {total}
        if on_start.is_some() {
            div { class: "rounded-lg border border-border bg-card/40 py-1 pl-2.5 pr-1",
                StartField {
                    placeholder: "Start a timer",
                    class: "w-32 transition-[width] focus:w-44 xl:w-40 xl:focus:w-56",
                    on_start: move |what: String| start(what),
                }
            }
        }
    }
}

/// A box to name what you are doing, and Start. No name is fine: it can be
/// given one while it runs.
///
/// Typing does not redraw it: on a tablet each letter goes out to the app and
/// back, and writing it back would drop the ones typed meanwhile. Nor is it
/// emptied by Start: it goes away once the clock runs, and if the clock could
/// not start the words are still there.
#[component]
fn StartField(
    placeholder: String,
    class: String,
    #[props(default)] focused: bool,
    on_start: EventHandler<String>,
    #[props(default)] on_leave: Option<EventHandler<()>>,
) -> Element {
    let mut what = use_signal(String::new);
    let start = move || on_start.call(what.peek().trim().to_string());
    rsx! {
        div { class: "flex items-center gap-1",
            input {
                class: "{FIELD} {class}",
                placeholder: "{placeholder}",
                "aria-label": "{placeholder}",
                value: "{what.peek()}",
                onmounted: move |field: Event<MountedData>| async move {
                    if focused {
                        let _ = field.data().set_focus(true).await;
                    }
                },
                oninput: move |event| what.set(event.value()),
                onkeydown: move |event: KeyboardEvent| match event.key() {
                    Key::Named(NamedKey::Enter) => start(),
                    Key::Named(NamedKey::Escape) => {
                        if let Some(on_leave) = on_leave {
                            on_leave.call(());
                        }
                    }
                    _ => {}
                },
            }
            button {
                r#type: "button",
                class: "{BUTTON} hover:bg-sky-500/15 hover:text-sky-400",
                title: "Start the timer",
                "aria-label": "Start the timer",
                onclick: move |_| start(),
                Play { size: 14 }
            }
        }
    }
}

/// How long was worked today, counting while a clock runs.
#[component]
fn DayTotal(logged: i64, started: Option<Instant>) -> Element {
    rsx! {
        span { class: "hidden items-center gap-1.5 px-1 text-xs text-muted-foreground lg:flex", title: "Logged today",
            "Today"
            if let Some(started) = started {
                Counting { started, before: logged, class: "tabular-nums" }
            } else {
                span { class: "tabular-nums", "{fmt_hms(logged)}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_counts_from_its_start_and_never_below_nothing() {
        assert_eq!(elapsed(Instant(100), Instant(160)), 60);
        assert_eq!(elapsed(Instant(160), Instant(100)), 0);
    }
}
