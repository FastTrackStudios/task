//! The frame around a screen.

use dioxus::prelude::*;
use kit::{device::use_device, environment::use_environment, section_header::SettingsDoor, signals::set_if_changed};
use lucide_dioxus::{Feather, PanelLeft, Timer};
use time::Instant;

use crate::{
    Place,
    keys::{self, KeyAction, KeyList, Meaning, Press},
    timer_widget::{Counting, TimerWidget},
};

/// Keeps what is visible of the page (`--vv-*`, `--kb`) on its root element.
const VIEWPORT_JS: &str = include_str!("viewport.js");

/// Hears the swipe that opens and closes a phone's drawer.
const DRAWER_JS: &str = include_str!("drawer.js");

/// Where a device keeps whether the side column is open.
const COLUMN_KEY: &str = "task.shell.column";

/// How long the node has to be out of reach before it is worth a word: a
/// phone that wakes, or a node that restarts, is back sooner.
const OFFLINE_AFTER: u32 = 4;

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
    /// Seconds logged today by timers that have stopped: the top bar's total.
    #[props(default)]
    pub logged_today: i64,
    /// Whether the node is reachable now; `None` when there is no node to
    /// reach (working on this device alone), or when it is `connecting`.
    #[props(default)]
    pub online: Option<bool>,
    /// The node was only just called and has not answered.
    #[props(default)]
    pub connecting: bool,
    /// The sign-in ran out: nothing syncs until the person signs in again,
    /// and they are told so on every screen.
    #[props(default)]
    pub sign_in_ended: bool,
    /// A place was chosen.
    pub on_go: EventHandler<Place>,
    /// The capture button was pressed.
    pub on_capture: EventHandler<()>,
    /// Start a timer on these words, in place of the one that runs. No words:
    /// it is named later. Without an answer the frame offers no such thing.
    #[props(default)]
    pub on_start_timer: Option<EventHandler<String>>,
    /// Stop the timer that runs.
    #[props(default)]
    pub on_stop_timer: Option<EventHandler<()>>,
    pub children: Element,
}

/// The frame: top bar, rail and side column on a desk, tab bar on a phone.
#[component]
pub fn Shell(props: ShellProps) -> Element {
    let ShellProps {
        current,
        inbox_waiting,
        running,
        logged_today,
        online,
        connecting,
        sign_in_ended,
        on_go,
        on_capture,
        on_start_timer,
        on_stop_timer,
        children,
    } = props;
    let device = use_device();
    let mut column = {
        let device = device.clone();
        use_signal(move || device.get(COLUMN_KEY).map(|kept| kept == "true"))
    };
    let mut drawer = use_signal(|| false);
    let mut help = use_signal(|| false);

    let go = use_callback(move |place: Place| {
        drawer.set(false);
        on_go.call(place);
    });
    let settings = use_callback(move |()| go.call(Place::Settings));
    use_context_provider(|| SettingsDoor(settings));
    let show_column = use_callback(move |shown: bool| {
        device.set_flag(COLUMN_KEY, shown);
        column.set(Some(shown));
    });

    let act = use_callback(move |(action, wide): (KeyAction, bool)| match action {
        KeyAction::Capture => on_capture.call(()),
        KeyAction::Go(place) => go.call(place),
        KeyAction::Column => {
            let shown = column_is_shown(*column.peek(), wide);
            show_column.call(!shown);
        }
        KeyAction::Help => help.set(true),
    });
    use_keys(act);
    use_effect(|| {
        let _ = document::eval(VIEWPORT_JS);
    });
    use_future(move || async move {
        let mut swipes = document::eval(DRAWER_JS);
        while let Ok(open) = swipes.recv::<bool>().await {
            set_if_changed(&mut drawer, open);
        }
    });
    // A screen starts at its top. Within one (a to-do and back to the list)
    // the page stays where it was.
    use_effect(use_reactive((&current,), |(_,)| {
        let _ = document::eval("window.scrollTo(0, 0); document.getElementById('screen')?.scrollTo(0, 0);");
    }));

    let trouble = trouble(online, sign_in_ended).filter(|_| current != Place::Settings);
    rsx! {
        div {
            class: "min-h-dvh bg-background text-foreground md:flex md:h-dvh md:flex-col md:overflow-hidden",
            // A phone on its side, and an iPad's rounded corners.
            style: "padding-left: env(safe-area-inset-left, 0px); padding-right: env(safe-area-inset-right, 0px);",
            TopBar {
                inbox_waiting,
                running: running.clone(),
                logged_today,
                column: column(),
                trouble,
                on_column: show_column,
                on_go: go,
                on_capture,
                on_start_timer,
                on_stop_timer,
            }
            div { class: "md:flex md:min-h-0 md:min-w-0 md:flex-1",
                div { class: "hidden md:block",
                    Rail { current, on_go: go, on_capture }
                }
                if let Some(shown) = column_class(column()) {
                    div { class: "hidden w-60 shrink-0 border-r border-border/60 bg-popover md:min-h-0 md:flex-col md:overflow-y-auto {shown}",
                        SideColumn { current, inbox_waiting, online, connecting, on_go: go }
                    }
                }
                div { class: "flex min-h-dvh min-w-0 flex-col md:min-h-0 md:flex-1 md:overflow-hidden",
                    // Clear of the status bar at the top of a phone, and of
                    // the floating tab bar at its foot (a pill and its margin,
                    // and the home indicator's room).
                    main {
                        id: "screen",
                        class: "flex-1 pt-[max(0.75rem,env(safe-area-inset-top,0px))] pb-[calc(6.5rem_+_env(safe-area-inset-bottom,0px))] md:min-h-0 md:overflow-y-auto md:pt-0 md:pb-[env(safe-area-inset-bottom,0px)]",
                        if let Some(trouble) = trouble {
                            div { class: "flex justify-center px-4 md:hidden",
                                ConnectionPill { trouble, class: "mb-3 min-h-11 px-4 text-[13px]", on_go: go }
                            }
                        }
                        {children}
                    }
                    TabBar { current, inbox_waiting, running, on_go: go, on_capture, on_start_timer }
                }
            }
            if drawer() {
                Drawer {
                    current,
                    inbox_waiting,
                    online,
                    connecting,
                    on_go: go,
                    on_close: move |()| drawer.set(false),
                }
            }
            if help() {
                KeySheet { on_close: move |()| help.set(false) }
            }
        }
    }
}

/// Hear the app's keys for as long as the frame is up, wherever the keyboard
/// is. `act` is given what a key does, and whether the window is wide.
fn use_keys(act: Callback<(KeyAction, bool)>) {
    let environment = use_environment();
    use_future(move || {
        let environment = environment.clone();
        async move {
            let mut heard = document::eval(&keys::script());
            let mut begun = None::<keys::Begun>;
            while let Ok((key, command, shift, alt, field, dialog, wide)) =
                heard.recv::<(String, bool, bool, bool, bool, bool, bool)>().await
            {
                let press = Press {
                    key,
                    command,
                    shift,
                    alt,
                    field,
                    dialog,
                };
                let meaning = keys::read(&press, begun.as_ref(), environment.now());
                begun = None;
                match meaning {
                    Meaning::Nothing => {}
                    Meaning::Wait(first) => begun = Some(first),
                    Meaning::Do(action) => act.call((action, wide)),
                }
            }
        }
    });
}

/// How the side column shows: as the person left it, and until they say, only
/// where it leaves the screen enough room (`lg`, 1024px). None: not at all.
fn column_class(kept: Option<bool>) -> Option<&'static str> {
    match kept {
        None => Some("lg:flex"),
        Some(true) => Some("md:flex"),
        Some(false) => None,
    }
}

/// Whether the column shows, in a window that is `wide` (1024px) or not.
fn column_is_shown(kept: Option<bool>, wide: bool) -> bool {
    kept.unwrap_or(wide)
}

/// What a button in the frame looks like when it is the place the person is in.
fn rail_class(active: bool) -> &'static str {
    if active {
        "flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent text-foreground pointer-coarse:size-11"
    } else {
        "flex size-8 shrink-0 items-center justify-center rounded-lg text-muted-foreground hover:bg-accent/50 hover:text-foreground pointer-coarse:size-11"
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
    logged_today: i64,
    column: Option<bool>,
    trouble: Option<Trouble>,
    on_column: EventHandler<bool>,
    on_go: EventHandler<Place>,
    on_capture: EventHandler<()>,
    on_start_timer: Option<EventHandler<String>>,
    on_stop_timer: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        div {
            class: "z-20 hidden shrink-0 border-b border-border bg-card/60 md:block",
            style: "padding-top: env(safe-area-inset-top, 0px);",
            div { class: "flex h-10 items-center gap-2 px-2 pointer-coarse:h-14",
                // Until the person says, how wide the window is decides, and
                // so which of the two buttons is there.
                if let Some(shown) = column {
                    ColumnButton { shown, class: "flex", on_column }
                } else {
                    ColumnButton { shown: false, class: "flex lg:hidden", on_column }
                    ColumnButton { shown: true, class: "hidden lg:flex", on_column }
                }
                span { class: "text-sm font-semibold tracking-tight", "Task" }
                div { class: "min-w-0 flex-1" }
                if let Some(trouble) = trouble {
                    ConnectionPill { trouble, class: "h-7 px-3 text-xs pointer-coarse:h-11", on_go }
                }
                if let Some(count) = badge(inbox_waiting) {
                    button {
                        r#type: "button",
                        class: "flex items-center gap-1.5 rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-accent/50 hover:text-foreground pointer-coarse:h-11 pointer-coarse:px-3",
                        title: "Captures waiting in the inbox",
                        onclick: move |_| on_go.call(Place::Inbox),
                        {Place::Inbox.icon(14)}
                        span { class: "tabular-nums", "{count}" }
                    }
                }
                TimerWidget {
                    running,
                    logged: logged_today,
                    on_go,
                    on_start: on_start_timer,
                    on_stop: on_stop_timer,
                }
                div { class: "mx-1 h-5 w-px bg-border" }
                button {
                    r#type: "button",
                    class: "flex h-8 items-center gap-1.5 rounded-lg bg-primary px-3 text-sm font-medium text-primary-foreground transition-colors hover:bg-primary/80 pointer-coarse:h-11 pointer-coarse:px-4",
                    title: "Capture (c)",
                    "aria-label": "Capture",
                    "data-testid": "capture-top",
                    onclick: move |_| on_capture.call(()),
                    Feather { size: 15 }
                    span { class: "hidden lg:inline", "Capture" }
                }
            }
        }
    }
}

/// Opens the side column, or closes it.
#[component]
fn ColumnButton(shown: bool, class: String, on_column: EventHandler<bool>) -> Element {
    let label = if shown { "Hide the side column" } else { "Show the side column" };
    rsx! {
        button {
            r#type: "button",
            class: "{class} size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent/50 hover:text-foreground pointer-coarse:size-11",
            title: "{label}",
            "aria-label": "{label}",
            "aria-expanded": "{shown}",
            onclick: move |_| on_column.call(!shown),
            PanelLeft { size: 15 }
        }
    }
}

#[component]
fn Rail(current: Place, on_go: EventHandler<Place>, on_capture: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex h-full min-h-0 w-12 flex-col items-center gap-0.5 border-r border-border/60 bg-card/40 py-2 pointer-coarse:w-14 pointer-coarse:gap-1",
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
            div { class: "mt-1 flex shrink-0 flex-col items-center gap-0.5 border-t border-border/60 pt-1.5 pointer-coarse:gap-1",
                button {
                    r#type: "button",
                    class: "flex size-8 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary transition-colors hover:bg-primary/25 pointer-coarse:size-11",
                    title: "Capture (c)",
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
/// the connection stands. The same thing is a phone's drawer.
#[component]
fn SideColumn(current: Place, inbox_waiting: usize, online: Option<bool>, connecting: bool, on_go: EventHandler<Place>) -> Element {
    rsx! {
        div { class: "flex h-full min-h-0 flex-col",
            div { class: "flex items-center gap-3 px-4 pt-4 pb-3",
                div { class: "flex size-9 items-center justify-center rounded-xl bg-primary font-black text-primary-foreground", "T" }
                span { class: "text-base font-semibold leading-tight", "Task" }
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
                Connection { online, connecting }
            }
        }
    }
}

#[component]
fn SideRow(place: Place, active: bool, count: usize, on_go: EventHandler<Place>) -> Element {
    let look = if active {
        "bg-accent text-foreground"
    } else {
        "text-foreground/80 hover:bg-accent/50 active:bg-accent/60"
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-11 items-center gap-3 rounded-[10px] px-3 text-[15px] md:min-h-9 md:rounded-md md:text-sm pointer-coarse:min-h-11 {look}",
            "aria-current": if active { "page" },
            onclick: move |_| on_go.call(place),
            span { class: "flex size-4 items-center justify-center", {place.icon(16)} }
            span { class: "flex-1 text-left", "{place.label()}" }
            if let Some(count) = badge(count) {
                span { class: "rounded-full bg-primary px-1.5 text-[11px] font-semibold tabular-nums text-primary-foreground", "{count}" }
            }
        }
    }
}

/// A phone's drawer: the side column, over the screen, for a swipe from the
/// left edge.
#[component]
fn Drawer(
    current: Place,
    inbox_waiting: usize,
    online: Option<bool>,
    connecting: bool,
    on_go: EventHandler<Place>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "fixed inset-0 z-40 bg-black/50 md:hidden", onclick: move |_| on_close.call(()) }
        div {
            class: "fixed inset-y-0 left-0 z-50 flex w-[85vw] max-w-sm animate-slide-in-from-left flex-col overflow-y-auto border-r border-border/60 bg-popover shadow-xl md:hidden",
            style: "padding-top: env(safe-area-inset-top, 0px); padding-bottom: env(safe-area-inset-bottom, 0px);",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "Menu",
            "data-drawer": "true",
            SideColumn { current, inbox_waiting, online, connecting, on_go }
        }
    }
}

/// The list of keys, for `?`.
#[component]
fn KeySheet(on_close: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 md:p-6",
            onclick: move |_| on_close.call(()),
            div {
                class: "flex max-h-full w-full max-w-md flex-col overflow-hidden rounded-[20px] bg-popover text-foreground shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)] outline-none",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "Keys",
                tabindex: "-1",
                // So Escape lands on it.
                onmounted: move |sheet: Event<MountedData>| async move {
                    let _ = sheet.data().set_focus(true).await;
                },
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Named(NamedKey::Escape) {
                        on_close.call(());
                    }
                },
                h2 { class: "px-4 pb-2 pt-4 text-[17px] font-semibold tracking-[-0.01em]", "Keys" }
                div { class: "min-h-0 flex-1 overflow-y-auto pb-2", KeyList {} }
            }
        }
    }
}

/// Whether the node is reachable: said in words and a dot.
#[component]
pub fn Connection(online: Option<bool>, #[props(default)] connecting: bool) -> Element {
    let (dot, words) = connection_words(online, connecting);
    rsx! {
        div { class: "flex items-center gap-2 px-3 py-1.5 text-xs text-muted-foreground", "data-testid": "connection",
            span { class: "size-2 shrink-0 rounded-full {dot}" }
            span { "{words}" }
        }
    }
}

/// The dot and the words of a connection.
pub(crate) fn connection_words(online: Option<bool>, connecting: bool) -> (&'static str, &'static str) {
    match online {
        Some(true) => ("bg-emerald-400", "Synced with Drive"),
        Some(false) => ("bg-amber-400", "Offline: kept here, sent when Drive is back"),
        None if connecting => ("animate-pulse bg-muted-foreground/50", "Connecting"),
        None => ("bg-muted-foreground/50", "On this device"),
    }
}

/// Why nothing syncs, when a person should know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    /// The node is out of reach; it comes back by itself.
    Offline,
    /// The sign-in ran out; it does not.
    SignInEnded,
}

/// What to tell about the connection: an ended sign-in before being offline,
/// since the one explains the other.
fn trouble(online: Option<bool>, sign_in_ended: bool) -> Option<Trouble> {
    if sign_in_ended {
        Some(Trouble::SignInEnded)
    } else {
        (online == Some(false)).then_some(Trouble::Offline)
    }
}

/// Says the trouble, and leads to Settings. Being offline is only said once
/// it has lasted.
#[component]
fn ConnectionPill(trouble: Trouble, class: String, on_go: EventHandler<Place>) -> Element {
    let environment = use_environment();
    let mut lasted = use_signal(|| false);
    use_future(move || {
        let environment = environment.clone();
        async move {
            environment.sleep(OFFLINE_AFTER).await;
            lasted.set(true);
        }
    });
    let (dot, words) = match trouble {
        Trouble::Offline => ("bg-amber-400", "Offline, changes will sync"),
        Trouble::SignInEnded => ("bg-rose-400", "Signed out, sign in to sync"),
    };
    if trouble == Trouble::Offline && !lasted() {
        return rsx! {};
    }
    rsx! {
        button {
            r#type: "button",
            class: "flex shrink-0 items-center gap-2 rounded-full border border-border bg-popover font-medium text-foreground/90 active:bg-accent {class}",
            "aria-live": "polite",
            "data-testid": "trouble",
            onclick: move |_| on_go.call(Place::Settings),
            span { class: "size-2 shrink-0 rounded-full {dot}" }
            "{words}"
        }
    }
}

/// The phone's floating pill of screens, with the capture button beside it.
/// While a timer runs its clock is on the Timer tab, where it covers nothing.
#[component]
fn TabBar(
    current: Place,
    inbox_waiting: usize,
    running: Option<Running>,
    on_go: EventHandler<Place>,
    on_capture: EventHandler<()>,
    on_start_timer: Option<EventHandler<String>>,
) -> Element {
    let started = running.map(|running| running.started);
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
                        class: if place == current { "relative flex h-[2.875rem] flex-1 flex-col items-center justify-center rounded-full bg-accent text-foreground" } else { "relative flex h-[2.875rem] flex-1 flex-col items-center justify-center rounded-full text-foreground/80 active:bg-accent/60" },
                        "aria-label": "{place.label()}",
                        "aria-current": if place == current { "page" },
                        onclick: move |_| on_go.call(place),
                        if let Some(started) = started.filter(|_| place == Place::Timer) {
                            span { class: "flex size-5 items-center justify-center text-sky-400", {place.icon(19)} }
                            Counting { started, class: "mt-0.5 font-mono text-[10px] font-semibold leading-none tabular-nums text-sky-400" }
                        } else {
                            span { class: "flex size-6 items-center justify-center", {place.icon(22)} }
                        }
                        if let Some(count) = badge(inbox_waiting).filter(|_| place == Place::Inbox) {
                            span { class: "absolute right-[18%] top-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] font-semibold leading-none tabular-nums text-primary-foreground", "{count}" }
                        }
                    }
                }
            }
            CaptureButton { timing: started.is_some(), on_go, on_capture, on_start_timer }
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

/// A tap captures. A swipe up starts a timer and opens it, for when you are
/// starting before you know what to call it; while one runs it opens that.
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
        "border-primary bg-primary text-primary-foreground transition-transform"
    } else {
        "border-border/70 bg-popover/95 text-foreground backdrop-blur active:bg-accent"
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
            class: "flex size-[3.375rem] shrink-0 touch-none items-center justify-center rounded-full border shadow-[0_8px_30px_rgb(0_0_0/0.35)] {class}",
            style: if lift() > 0.0 { format!("transform: translateY(-{:.0}px);", lift().min(48.0)) } else { String::new() },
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
                Timer { size: 22 }
            } else {
                Feather { size: 22 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_follows_the_window_until_the_person_says() {
        assert_eq!(column_class(None), Some("lg:flex"));
        assert_eq!(column_class(Some(true)), Some("md:flex"));
        assert_eq!(column_class(Some(false)), None);
        assert!(column_is_shown(None, true) && !column_is_shown(None, false));
        assert!(column_is_shown(Some(true), false) && !column_is_shown(Some(false), true));
    }

    #[test]
    fn only_what_stops_the_sync_is_worth_a_word() {
        assert_eq!(trouble(None, false), None, "no node, or not answered yet");
        assert_eq!(trouble(Some(true), false), None);
        assert_eq!(trouble(Some(false), false), Some(Trouble::Offline));
        assert_eq!(trouble(Some(false), true), Some(Trouble::SignInEnded));
        assert_eq!(connection_words(None, true).1, "Connecting");
    }

    #[test]
    fn a_swipe_up_past_36_pixels_starts_a_timer() {
        assert!(starts_timer(lifted(800.0, 764.0)));
        assert!(!starts_timer(lifted(800.0, 765.0)));
        assert!(!starts_timer(lifted(800.0, 900.0)), "down is not up");
    }
}
