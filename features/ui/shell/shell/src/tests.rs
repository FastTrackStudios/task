//! The frame rendered with nothing behind it, and what a gesture means as a
//! pure function.

use std::sync::Arc;

use capture::{CaptureAction, Captures as _, Source, Status};
use capture_fake::MemoryCaptures;
use dioxus::prelude::*;
use event_fake::MemoryEvents;
use inbox_view::InboxServices;
use kit::{Device, Environment, KitProvider};
use people::Creator;
use project_fake::MemoryProjects;
use time::Instant;
use timer::{For, TimerAction};
use timer_fake::MemoryTimers;
use todo_fake::MemoryTodos;

use super::*;
use crate::chrome::badge;
use crate::composer::{capture_for, timer_for};

const NOW: Instant = Instant(1_797_008_820);

fn me() -> Creator {
    Creator::new("user:me", "Me")
}

fn render(app: fn(Props) -> Element, props: Props) -> String {
    let mut dom = VirtualDom::new_with_props(app, props);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[derive(Props, Clone, PartialEq)]
struct Props {
    current: Place,
    waiting: usize,
    running: Option<Running>,
    online: Option<bool>,
    connecting: bool,
    sign_in_ended: bool,
    running_done: bool,
}

fn framed(props: Props) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(NOW), device: Device::in_memory(),
            Shell {
                current: props.current,
                inbox_waiting: props.waiting,
                running: props.running.clone(),
                running_done: props.running_done,
                online: props.online,
                connecting: props.connecting,
                sign_in_ended: props.sign_in_ended,
                on_go: |_| {},
                on_capture: |()| {},
                p { "the screen" }
            }
        }
    }
}

fn props(current: Place) -> Props {
    Props {
        current,
        waiting: 0,
        running: None,
        online: None,
        connecting: false,
        sign_in_ended: false,
        running_done: false,
    }
}

fn frame(current: Place, waiting: usize, running: Option<Running>, online: Option<bool>) -> String {
    render(
        framed,
        Props {
            waiting,
            running,
            online,
            ..props(current)
        },
    )
}

fn mixing() -> Running {
    Running {
        what: "Mixing the chorus".into(),
        started: Instant(NOW.0 - 3_725),
    }
}

#[test]
fn every_screen_is_on_the_rail_the_foot_and_the_side_column() {
    let html = frame(Place::Today, 0, None, None);
    for place in Place::SCREENS {
        assert!(
            html.matches(&format!("aria-label=\"{}\"", place.label())).count() >= 2,
            "{} on the rail and the foot: {html}",
            place.label()
        );
        assert_eq!(
            html.matches(&format!(">{}</span>", place.label())).count(),
            2,
            "{} by name in the side column and under its symbol",
            place.label()
        );
    }
    assert_eq!(html.matches("aria-label=\"Projects\"").count(), 1, "the projects are on the rail");
    assert_eq!(html.matches(">Projects</span>").count(), 1, "and in the column");
    assert!(html.contains("the screen"), "the screen sits in the frame");
    assert!(
        html.contains("data-testid=\"capture-button\"") && html.contains("data-testid=\"capture-top\""),
        "capture is one tap away on a phone and a desk"
    );
    assert!(html.contains("aria-label=\"Settings\""), "Settings is reachable");
}

#[test]
fn the_place_the_person_is_in_is_marked() {
    let html = frame(Place::Calendar, 0, None, None);
    assert_eq!(html.matches("aria-current=\"page\"").count(), 3, "rail, foot and column: {html}");
    let projects = frame(Place::Projects, 0, None, None);
    assert_eq!(
        projects.matches("aria-current=\"page\"").count(),
        3,
        "the foot lights the to-dos for them"
    );
    let settings = frame(Place::Settings, 0, None, None);
    assert_eq!(
        settings.matches("aria-current=\"page\"").count(),
        2,
        "rail and column; a phone reaches it from a page's header"
    );
}

#[test]
fn the_inbox_shows_how_many_captures_wait_and_says_99_plus_past_that() {
    assert_eq!(badge(0), None);
    assert_eq!(badge(7).as_deref(), Some("7"));
    assert_eq!(badge(99).as_deref(), Some("99"));
    assert_eq!(badge(100).as_deref(), Some("99+"));
    let shown = |html: String| html.matches(">7<").count();
    assert_eq!(shown(frame(Place::Today, 7, None, None)), 3, "bar, column and foot");
    assert_eq!(
        shown(frame(Place::Inbox, 7, None, None)),
        2,
        "the foot leaves it out while the inbox is open"
    );
    assert!(!frame(Place::Today, 0, None, None).contains(">0<"), "no badge for nothing");
}

#[test]
fn a_running_timer_shows_its_name_and_a_clock_in_the_bar_and_in_a_row_over_the_foot() {
    let html = frame(Place::Today, 0, Some(mixing()), None);
    assert_eq!(html.matches("Mixing the chorus").count(), 2);
    assert_eq!(
        html.matches("1:02:05").count(),
        2,
        "an hour, two minutes, five seconds, on the desk's bar and in the phone's row: {html}"
    );
    assert!(html.contains("data-timer-row"));
    for (place, waiting) in [(Place::Timer, 0), (Place::Inbox, 4)] {
        let html = frame(place, waiting, Some(mixing()), None);
        assert!(!html.contains("data-timer-row"), "{place:?} has its own there");
    }
    let still = frame(Place::Today, 0, None, None);
    assert!(
        !still.contains("font-mono") && !still.contains("data-timer-row"),
        "no clock with nothing running"
    );
}

#[test]
fn a_clock_that_runs_on_something_done_says_so() {
    let on_done = |running_done: bool| {
        render(
            framed,
            Props {
                running: Some(mixing()),
                running_done,
                ..props(Place::Today)
            },
        )
    };
    assert!(on_done(true).contains("Done already") && !on_done(false).contains("Done already"));
}

/// The frame as the app wires it, with the timer's callbacks answered.
fn with_timer(props: Props) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(NOW), device: Device::in_memory(),
            Shell {
                current: props.current,
                running: props.running.clone(),
                logged_today: 3_600,
                on_go: |_| {},
                on_capture: |()| {},
                on_start_timer: |_: String| {},
                on_stop_timer: |()| {},
                p { "the screen" }
            }
        }
    }
}

#[test]
fn the_bars_timer_offers_only_what_the_app_answers() {
    let running = || Props {
        running: Some(mixing()),
        ..props(Place::Today)
    };
    let all = ["Switch to something else", "Pause the timer", "Stop the timer"];
    let bare = render(framed, running());
    let wired = render(with_timer, running());
    for offer in all {
        let label = format!("aria-label=\"{offer}\"");
        assert!(!bare.contains(&label) && wired.contains(&label), "{offer}: {wired}");
    }
    let stops = wired.matches("aria-label=\"Stop the timer\"").count();
    assert_eq!(stops, 2, "one tap on a phone too");
    let idle = render(with_timer, props(Place::Today));
    assert!(idle.contains("placeholder=\"Start a timer\""), "{idle}");
    assert!(idle.contains("1:00:00"), "an hour logged today");
    assert!(wired.contains("2:02:05"), "and it counts on while a clock runs: {wired}");
}

#[test]
fn the_connection_is_said_in_words() {
    assert!(frame(Place::Today, 0, None, Some(true)).contains("Synced with Drive"));
    assert!(frame(Place::Today, 0, None, Some(false)).contains("Offline"));
    assert!(frame(Place::Today, 0, None, None).contains("On this device"));
    let connecting = Props {
        connecting: true,
        ..props(Place::Today)
    };
    let html = render(framed, connecting);
    assert!(
        html.contains("Connecting") && !html.contains("Offline"),
        "not answered yet is not offline"
    );
}

#[test]
fn an_ended_sign_in_is_said_on_every_screen_but_settings_and_a_blink_offline_is_not() {
    let ended = |place: Place| {
        render(
            framed,
            Props {
                sign_in_ended: true,
                online: Some(false),
                ..props(place)
            },
        )
    };
    assert!(ended(Place::Calendar).contains("Signed out, sign in to sync"));
    assert!(!ended(Place::Settings).contains("data-testid=\"trouble\""));
    assert!(
        !frame(Place::Today, 0, None, Some(false)).contains("data-testid=\"trouble\""),
        "being offline is said once it lasts"
    );
}

#[test]
fn what_is_typed_is_captured_word_for_word_and_nothing_is_not_a_capture() {
    let capture = capture_for("  Call the roofer #chore\nabout the gutters  ", "c1", NOW, &me()).expect("a capture");
    assert_eq!(
        capture.words, "Call the roofer #chore\nabout the gutters",
        "trimmed at the ends only; the tags stay as typed"
    );
    assert_eq!((capture.source, capture.status), (Source::Ui, Status::Open));
    assert_eq!(capture.creator, me());
    assert_eq!(capture.created, NOW);
    assert_eq!(capture_for("  \n\t ", "c2", NOW, &me()), None);
}

#[test]
fn start_timer_switches_to_a_timer_for_the_words_filed_under_nothing() {
    assert_eq!(
        timer_for(" Mixing ", "e1", NOW),
        TimerAction::Switch {
            id: timer::EntryId("e1".into()),
            at: NOW,
            description: "Mixing".into(),
            on: For::None,
        }
    );
}

struct Stores {
    captures: Arc<MemoryCaptures>,
}

fn stores() -> (Stores, InboxServices) {
    let captures = Arc::new(MemoryCaptures::new());
    let services = InboxServices {
        captures: captures.clone(),
        todos: Arc::new(MemoryTodos::new()),
        events: Arc::new(MemoryEvents::new()),
        timers: Arc::new(MemoryTimers::new()),
        projects: Arc::new(MemoryProjects::new()),
        me: me(),
    };
    (Stores { captures }, services)
}

#[derive(Props, Clone, PartialEq)]
struct ComposerProps {
    services: InboxServices,
    words: String,
}

fn composing(props: ComposerProps) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(NOW), device: Device::in_memory(),
            Composer { services: props.services.clone(), words: props.words.clone(), on_close: |()| {} }
        }
    }
}

#[test]
fn the_composer_offers_capture_process_now_start_timer_and_create_more() {
    let (stores, services) = stores();
    let mut dom = VirtualDom::new_with_props(
        composing,
        ComposerProps {
            services,
            words: "Ring Ana back".into(),
        },
    );
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("data-testid=\"composer\""));
    assert!(html.contains("Ring Ana back"), "it opens on the words it was given");
    for offer in ["Capture", "Process now", "Start timer", "Create more"] {
        assert!(html.contains(offer), "{offer}: {html}");
    }
    assert!(stores.captures.list().is_empty(), "opening it writes nothing");
}

#[test]
fn a_capture_made_by_the_composers_rule_lands_in_the_inbox() {
    let (stores, services) = stores();
    let capture = capture_for("Ring Ana back", "c1", NOW, &services.me).expect("a capture");
    services.captures.execute(CaptureAction::Add { capture }).expect("added");
    assert_eq!(stores.captures.list().len(), 1);
}

#[derive(Props, Clone, PartialEq)]
struct SettingsProps {
    account: Account,
}

fn settings(props: SettingsProps) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(NOW), device: Device::in_memory(),
            SettingsView {
                account: props.account.clone(),
                version: "26.12.3",
                on_sign_in: |_| {},
                on_sign_out: |()| {},
                on_pick_org: |_| {},
            }
        }
    }
}

fn settings_html(account: Account) -> String {
    let mut dom = VirtualDom::new_with_props(settings, SettingsProps { account });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn signed_out_settings_offers_sign_in_and_a_node_to_sign_in_to() {
    let html = settings_html(Account {
        node: "https://drive.fasttrackstudio.app".into(),
        node_editable: true,
        ..Account::default()
    });
    assert!(html.contains("Sign in"));
    assert!(html.contains("aria-label=\"Drive node\""));
    assert!(
        html.contains("value=\"https://drive.fasttrackstudio.app\""),
        "the node in use is the field's value"
    );
    assert!(!html.contains("Sign out"));
}

#[test]
fn on_the_web_the_node_is_the_pages_own_and_is_shown_not_asked_for() {
    let html = settings_html(Account {
        node: "https://task.example/studio/api".into(),
        ..Account::default()
    });
    assert!(!html.contains("aria-label=\"Drive node\""));
    assert!(html.contains("https://task.example/studio/api"), "which node it is");
}

#[test]
fn signed_in_settings_says_who_lists_the_orgs_and_offers_sign_out() {
    let html = settings_html(Account {
        signed_in: true,
        who: Some("me@example.org".into()),
        org: "family".into(),
        orgs: vec!["band".into(), "family".into()],
        online: Some(true),
        ..Account::default()
    });
    assert!(html.contains("me@example.org"));
    assert!(html.contains("Sign out"));
    assert!(
        html.contains("Organisation") && html.contains("family"),
        "the open one, and a row to change it: {html}"
    );
    assert!(html.contains("Synced with Drive"));
    assert!(!html.contains("Sign in<") && !html.contains("aria-label=\"Drive node\""));
}

#[test]
fn a_failed_sign_in_says_why_and_a_waiting_one_says_so() {
    let failed = settings_html(Account {
        message: Some("the sign-in was declined".into()),
        ..Account::default()
    });
    assert!(failed.contains("the sign-in was declined") && failed.contains("role=\"alert\""));
    let waiting = settings_html(Account {
        busy: true,
        ..Account::default()
    });
    assert!(waiting.contains("Waiting for the browser"));
}

#[test]
fn settings_has_the_look_the_keys_and_the_version() {
    let html = settings_html(Account::default());
    assert!(html.contains("data-testid=\"look\"") && html.contains("Theme") && html.contains("Dark"));
    assert!(html.contains("data-testid=\"keys\"") && html.contains("Side column"));
    assert!(html.contains("26.12.3"));
}

#[test]
fn the_question_about_earlier_changes_says_how_many_and_from_when() {
    use crate::earlier::earlier_words;
    assert_eq!(
        earlier_words(3, Some("Dec 3")),
        "This device has 3 offline changes from an earlier sign-in, the last from Dec 3."
    );
    assert_eq!(
        earlier_words(1, Some("Dec 3")),
        "This device has 1 offline change from an earlier sign-in, from Dec 3."
    );
    assert_eq!(earlier_words(2, None), "This device has 2 offline changes from an earlier sign-in.");
}

#[component]
fn Asked(busy: bool, problem: Option<String>) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(NOW), device: Device::in_memory(),
            EarlierChanges { items: 2, last: None, busy, problem, on_add: |()| {}, on_aside: |()| {} }
        }
    }
}

fn asked(busy: bool, problem: Option<&str>) -> String {
    let mut dom = VirtualDom::new_with_props(
        Asked,
        AskedProps {
            busy,
            problem: problem.map(String::from),
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn earlier_changes_can_be_added_or_kept_aside() {
    let html = asked(false, None);
    assert!(html.contains("Add them here") && html.contains("Keep them aside"), "{html}");
    assert!(asked(true, None).contains("Adding..."));
    assert!(asked(false, Some("no room")).contains("Not all of them could be added: no room"));
}

#[test]
fn settings_shows_what_was_kept_aside_only_when_there_is_something() {
    let account = Account {
        aside: true,
        ended: true,
        ..Account::default()
    };
    // Without a way to show it there is nothing to press.
    assert!(!settings_html(account.clone()).contains("kept aside"));
    assert!(settings_html(account).contains("Sign out"), "an ended sign-in can be signed out of");
}

#[test]
fn that_nothing_is_kept_is_said_with_the_reason() {
    fn said() -> Element {
        rsx! {
            crate::NotKept { why: "The copies on this device do not say whose they are." }
        }
    }
    let mut dom = VirtualDom::new(said);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("Changes are not kept on this device. The copies on this device"),
        "{html}"
    );
}
