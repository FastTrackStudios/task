//! The frame around a screen.

use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_second_tick},
    format::fmt_hms,
};
use lucide_dioxus::{Feather, PanelLeft};
use time::Instant;

use crate::Place;

/// The timer that is running, as the frame shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub what: String,
    pub started: Instant,
}

/// What the frame is handed.
#[derive(Props, Clone, PartialEq)]
pub struct ShellProps {
    /// Where the person is.
    pub current: Place,
    /// How many captures wait in the inbox.
    #[props(default)]
    pub inbox_waiting: usize,
    /// The running timer, if one is.
    #[props(default)]
    pub running: Option<Running>,
    /// Whether the node is reachable now; `None` when there is no node to
    /// reach (working on this device alone).
    #[props(default)]
    pub online: Option<bool>,
    /// A place was chosen.
    pub on_go: EventHandler<Place>,
    /// The capture button was pressed.
    pub on_capture: EventHandler<()>,
    pub children: Element,
}

/// The frame: top bar, rail and side column on a desk, tab bar on a phone.
#[component]
pub fn Shell(props: ShellProps) -> Element {
    let mut column = use_signal(|| true);
    let ShellProps {
        current,
        inbox_waiting,
        running,
        online,
        on_go,
        on_capture,
        children,
    } = props;
    rsx! {
        div { class: "min-h-screen bg-background text-foreground md:flex md:h-screen md:flex-col md:overflow-hidden",
            TopBar {
                inbox_waiting,
                running: running.clone(),
                column: column(),
                on_toggle: move |()| column.set(!column()),
                on_go,
                on_capture,
            }
            div { class: "md:flex md:min-h-0 md:min-w-0 md:flex-1",
                div { class: "hidden md:block",
                    Rail { current, on_go, on_capture }
                }
                if column() {
                    div { class: "hidden w-60 shrink-0 border-r border-border/60 bg-popover md:flex md:min-h-0 md:flex-col md:overflow-hidden",
                        SideColumn { current, inbox_waiting, online, on_go }
                    }
                }
                div { class: "flex min-h-screen min-w-0 flex-col md:min-h-0 md:flex-1 md:overflow-hidden",
                    PhoneHeader { current, online, on_go }
                    // Clear of the floating tab bar on a phone (a pill and its
                    // margin, and the home indicator's room).
                    main { class: "flex-1 pb-[calc(6.5rem+env(safe-area-inset-bottom,0px))] md:min-h-0 md:overflow-y-auto md:pb-0", {children} }
                    TabBar { current, inbox_waiting, on_go, on_capture }
                    PhoneTimer { running, on_go }
                }
            }
        }
    }
}

/// What a button in the frame looks like when it is the place the person is in.
fn rail_class(active: bool) -> &'static str {
    if active {
        "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-accent text-foreground"
    } else {
        "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-muted-foreground hover:bg-accent/50 hover:text-foreground"
    }
}

/// The count a badge shows: nothing for none, `99+` past ninety-nine.
pub fn badge(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".to_string()),
    }
}

#[component]
fn TopBar(
    inbox_waiting: usize,
    running: Option<Running>,
    column: bool,
    on_toggle: EventHandler<()>,
    on_go: EventHandler<Place>,
    on_capture: EventHandler<()>,
) -> Element {
    let label = if column { "Hide the side column" } else { "Show the side column" };
    rsx! {
        div { class: "z-20 hidden h-10 shrink-0 items-center gap-2 border-b border-border bg-card/60 px-2 md:flex",
            button {
                r#type: "button",
                class: "flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                title: "{label}",
                "aria-label": "{label}",
                onclick: move |_| on_toggle.call(()),
                PanelLeft { size: 15 }
            }
            span { class: "text-sm font-semibold tracking-tight", "Task" }
            div { class: "flex-1" }
            if let Some(count) = badge(inbox_waiting) {
                button {
                    r#type: "button",
                    class: "flex items-center gap-1.5 rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                    title: "Captures waiting in the inbox",
                    onclick: move |_| on_go.call(Place::Inbox),
                    {Place::Inbox.icon(14)}
                    span { class: "tabular-nums", "{count}" }
                }
            }
            if let Some(running) = running {
                TimerChip { running, on_go }
            }
            div { class: "mx-1 h-5 w-px bg-border" }
            button {
                r#type: "button",
                class: "flex items-center gap-1.5 rounded-lg bg-primary px-2.5 py-1.5 text-sm font-medium text-primary-foreground transition-colors hover:bg-primary/80",
                title: "Capture",
                "aria-label": "Capture",
                "data-testid": "capture-top",
                onclick: move |_| on_capture.call(()),
                Feather { size: 15 }
                span { class: "hidden xl:inline", "Capture" }
            }
        }
    }
}

/// The running timer in the top bar: its name and a clock that counts.
#[component]
fn TimerChip(running: Running, on_go: EventHandler<Place>) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let elapsed = (environment.now().0 - running.started.0).max(0);
    rsx! {
        button {
            r#type: "button",
            class: "flex max-w-64 items-center gap-2 rounded-md border border-sky-500/40 px-2 py-1 text-xs hover:bg-accent/50",
            title: "The timer that is running",
            onclick: move |_| on_go.call(Place::Timer),
            span { class: "relative flex size-2 shrink-0",
                span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
                span { class: "relative inline-flex size-2 rounded-full bg-sky-400" }
            }
            if !running.what.is_empty() {
                span { class: "truncate text-muted-foreground", "{running.what}" }
            }
            span { class: "font-mono tabular-nums text-sky-400", "{fmt_hms(elapsed)}" }
        }
    }
}

#[component]
fn Rail(current: Place, on_go: EventHandler<Place>, on_capture: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex h-full min-h-0 w-12 flex-col items-center gap-0.5 border-r border-border/60 bg-card/40 py-2",
            for place in Place::SCREENS {
                button {
                    key: "{place.label()}",
                    r#type: "button",
                    class: rail_class(place == current),
                    title: "{place.label()}",
                    "aria-label": "{place.label()}",
                    "aria-current": if place == current { "page" },
                    onclick: move |_| on_go.call(place),
                    {place.icon(16)}
                }
            }
            div { class: "flex-1" }
            div { class: "mt-1 flex shrink-0 flex-col items-center gap-0.5 border-t border-border/60 pt-1.5",
                button {
                    r#type: "button",
                    class: "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary transition-colors hover:bg-primary/25",
                    title: "Capture",
                    "aria-label": "Capture",
                    onclick: move |_| on_capture.call(()),
                    Feather { size: 15 }
                }
                button {
                    r#type: "button",
                    class: rail_class(current == Place::Settings),
                    title: "Settings",
                    "aria-label": "Settings",
                    "aria-current": if current == Place::Settings { "page" },
                    onclick: move |_| on_go.call(Place::Settings),
                    {Place::Settings.icon(16)}
                }
            }
        }
    }
}

/// The side column: each screen by name, the inbox with its count, and how
/// the connection stands.
#[component]
fn SideColumn(current: Place, inbox_waiting: usize, online: Option<bool>, on_go: EventHandler<Place>) -> Element {
    rsx! {
        div { class: "flex h-full min-h-0 flex-col",
            div { class: "flex items-center gap-3 px-4 pt-4 pb-3",
                div { class: "flex h-9 w-9 items-center justify-center rounded-xl bg-primary font-black text-primary-foreground", "T" }
                div { class: "flex flex-col",
                    span { class: "text-base font-semibold leading-tight", "Task" }
                    span { class: "text-xs text-muted-foreground", "Inbox, calendar, time" }
                }
            }
            nav { class: "flex flex-col gap-0.5 px-2", "aria-label": "Screens",
                for place in Place::SCREENS {
                    SideRow {
                        key: "{place.label()}",
                        place,
                        active: place == current,
                        count: if place == Place::Inbox { inbox_waiting } else { 0 },
                        on_go,
                    }
                }
            }
            div { class: "flex-1" }
            div { class: "flex flex-col gap-0.5 border-t border-border/60 px-2 py-2",
                SideRow { place: Place::Settings, active: current == Place::Settings, count: 0, on_go }
                Connection { online }
            }
        }
    }
}

#[component]
fn SideRow(place: Place, active: bool, count: usize, on_go: EventHandler<Place>) -> Element {
    let class = if active {
        "flex items-center gap-3 rounded-md bg-accent px-3 py-2 text-sm text-foreground"
    } else {
        "flex items-center gap-3 rounded-md px-3 py-2 text-sm text-foreground/80 hover:bg-accent/50"
    };
    rsx! {
        button {
            r#type: "button",
            class,
            "aria-current": if active { "page" },
            onclick: move |_| on_go.call(place),
            span { class: "flex h-4 w-4 items-center justify-center", {place.icon(16)} }
            span { class: "flex-1 text-left", "{place.label()}" }
            if let Some(count) = badge(count) {
                span { class: "rounded-full bg-primary px-1.5 text-[11px] font-semibold tabular-nums text-primary-foreground", "{count}" }
            }
        }
    }
}

/// Whether the node is reachable: said in words and a dot.
#[component]
pub fn Connection(online: Option<bool>) -> Element {
    let (dot, words) = match online {
        Some(true) => ("bg-emerald-400", "Synced with Drive"),
        Some(false) => ("bg-amber-400", "Offline: kept here, sent when Drive is back"),
        None => ("bg-muted-foreground/50", "On this device"),
    };
    rsx! {
        div { class: "flex items-center gap-2 px-3 py-1.5 text-xs text-muted-foreground", "data-testid": "connection",
            span { class: "size-2 shrink-0 rounded-full {dot}" }
            span { "{words}" }
        }
    }
}

/// A phone has no top bar: a slim row with the name and Settings.
#[component]
fn PhoneHeader(current: Place, online: Option<bool>, on_go: EventHandler<Place>) -> Element {
    let dot = match online {
        Some(true) => "bg-emerald-400",
        Some(false) => "bg-amber-400",
        None => "bg-muted-foreground/50",
    };
    rsx! {
        div {
            class: "flex items-center justify-between px-5 pb-1 md:hidden",
            style: "padding-top: max(0.75rem, env(safe-area-inset-top, 0px));",
            div { class: "flex items-center gap-2",
                span { class: "text-base font-semibold tracking-tight", "Task" }
                span { class: "size-2 rounded-full {dot}", title: "Connection" }
            }
            button {
                r#type: "button",
                class: "flex size-10 items-center justify-center rounded-full text-muted-foreground active:bg-accent",
                "aria-label": "Settings",
                "aria-current": if current == Place::Settings { "page" },
                onclick: move |_| on_go.call(Place::Settings),
                {Place::Settings.icon(20)}
            }
        }
    }
}

/// The phone's floating pill of screens, with the capture button beside it.
#[component]
fn TabBar(current: Place, inbox_waiting: usize, on_go: EventHandler<Place>, on_capture: EventHandler<()>) -> Element {
    rsx! {
        nav {
            class: "fixed inset-x-0 bottom-0 z-30 flex items-end gap-2 px-4 md:hidden",
            style: "padding-bottom: max(0.75rem, calc(env(safe-area-inset-bottom, 0px) - 4px));",
            "aria-label": "Screens",
            div { class: "flex h-[3.375rem] flex-1 items-center gap-0.5 rounded-full border border-border/70 bg-popover/95 p-1 shadow-[0_8px_30px_rgb(0_0_0/0.35)] backdrop-blur",
                for place in Place::SCREENS {
                    button {
                        key: "{place.label()}",
                        r#type: "button",
                        class: if place == current { "relative flex h-[2.875rem] flex-1 items-center justify-center rounded-full bg-accent text-foreground" } else { "relative flex h-[2.875rem] flex-1 items-center justify-center rounded-full text-foreground/80 active:bg-accent/60" },
                        "aria-label": "{place.label()}",
                        "aria-current": if place == current { "page" },
                        onclick: move |_| on_go.call(place),
                        span { class: "flex size-6 items-center justify-center [&_svg]:size-[22px]", {place.icon(22)} }
                        if place == Place::Inbox && let Some(count) = badge(inbox_waiting) {
                            span { class: "absolute right-[18%] top-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] font-semibold leading-none tabular-nums text-primary-foreground", "{count}" }
                        }
                    }
                }
            }
            button {
                r#type: "button",
                "data-testid": "capture-button",
                class: "flex size-[3.375rem] shrink-0 items-center justify-center rounded-full border border-primary bg-primary text-primary-foreground shadow-[0_8px_30px_rgb(0_0_0/0.35)] active:opacity-80",
                "aria-label": "Capture",
                onclick: move |_| on_capture.call(()),
                Feather { size: 22 }
            }
        }
    }
}

/// While a timer runs, its clock beside the capture button on a phone.
#[component]
fn PhoneTimer(running: Option<Running>, on_go: EventHandler<Place>) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let Some(running) = running else {
        return rsx! {};
    };
    let elapsed = (environment.now().0 - running.started.0).max(0);
    rsx! {
        button {
            r#type: "button",
            class: "fixed bottom-[6.375rem] right-4 z-30 flex h-9 items-center gap-2 rounded-full border border-sky-500/40 bg-background/95 px-3 shadow-lg backdrop-blur active:bg-accent md:hidden",
            style: "margin-bottom: env(safe-area-inset-bottom, 0px);",
            "aria-label": "A timer is running: open it",
            onclick: move |_| on_go.call(Place::Timer),
            span { class: "relative flex size-2 shrink-0",
                span { class: "absolute inline-flex size-full animate-ping rounded-full bg-sky-400/70" }
                span { class: "relative inline-flex size-2 rounded-full bg-sky-400" }
            }
            span { class: "font-mono text-sm font-semibold tabular-nums text-sky-400", "{fmt_hms(elapsed)}" }
        }
    }
}
