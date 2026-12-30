//! The app, mounted: the assembly starts, every address draws, and a
//! capture made on the capture surface is in the inbox until it is processed
//! and a to-do after.

use std::sync::Arc;

use app_items::{AppItem, Span};
use app_items_fake::MemoryAppItems;
use capture::{CaptureAction, Captures as _};
use dioxus::{
    history::{History, MemoryHistory, provide_history_context},
    prelude::*,
};
use kit::{Device, Environment, KitProvider};
use people::Creator;
use process::{Card, Outcome};
use sign_in::{Register, Session};
use task_assembly::Services;
use time::{Instant, TimeOfDay};
use todo::{Todo, Todos as _};

use crate::{
    clock::DeviceZones,
    items::for_calendar,
    routes::Route,
    state::{Connected, Controller},
};

/// 2026-12-11 17:07 UTC.
const NOW: i64 = 1_797_008_820;

fn now() -> Instant {
    Instant(NOW)
}

fn me() -> Creator {
    Creator::new("user:ana", "Ana")
}

/// The app's own frame over `services`, at `path`.
fn harness() -> Element {
    let services = use_context::<Services>();
    let controller = use_hook(|| {
        Controller::new(
            Session::default(),
            Connected::local(services, me()),
            Register::begin("", None, false, 1),
        )
    });
    use_context_provider(|| controller);
    rsx! {
        KitProvider { environment: Environment::fixed(now()), device: Device::in_memory(),
            Router::<Route> {}
        }
    }
}

fn render(services: &Services, path: &str) -> String {
    let mut dom = VirtualDom::new(harness);
    dom.provide_root_context(services.clone());
    let path = path.to_string();
    dom.in_scope(ScopeId::ROOT, || {
        provide_history_context(Rc::new(MemoryHistory::with_initial_path(path)) as Rc<dyn History>);
    });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

use std::rc::Rc;

fn capture_words(services: &Services, words: &str) -> capture::Capture {
    let capture = shell::composer::capture_for(words, "c1", now(), &me()).expect("words");
    services
        .captures
        .execute(CaptureAction::Add { capture: capture.clone() })
        .expect("added");
    capture
}

#[test]
fn the_assembly_starts_with_the_in_memory_services() {
    let services = task_assembly::in_memory();
    assert!(services.captures.list().is_empty());
    assert!(services.todos.list().is_empty());
}

#[test]
fn every_address_draws_inside_the_frame() {
    let services = task_assembly::in_memory();
    for (path, marker) in [
        ("/", "Today"),
        ("/today", "Today"),
        ("/inbox", "Inbox"),
        ("/todos", "To-dos"),
        ("/todos/nothing", "That to-do is gone"),
        ("/calendar", "Calendar"),
        ("/timer", "Timer"),
        ("/settings", "data-testid=\"settings\""),
    ] {
        let html = render(&services, path);
        assert!(html.contains(marker), "{path} shows `{marker}`: {html}");
        assert!(html.contains("Settings"), "{path} is in the frame: {html}");
    }
    // An address that is nowhere sends the person to Today.
    assert!(render(&services, "/somewhere/else").contains("Back to Today"));
}

#[test]
fn a_capture_from_the_composer_is_in_the_inbox_until_it_is_processed() {
    let services = task_assembly::in_memory();
    let capture = capture_words(&services, "  Buy flour for the weekend  ");
    assert_eq!(capture.words, "Buy flour for the weekend");
    assert!(render(&services, "/inbox").contains("Buy flour for the weekend"));

    let connected = Connected::local(services.clone(), me());
    let today = "2026-12-11".parse().expect("a date");
    let card = Card { capture, stored: true };
    let todo = Todo::new("t1", "Buy flour", now());
    inbox_view::run::decide(&connected.inbox(), &card, &Outcome::Task { todo }, today).expect("decided");

    assert_eq!(
        services.todos.list().iter().map(|todo| todo.title.clone()).collect::<Vec<_>>(),
        ["Buy flour"]
    );
    assert!(render(&services, "/todos").contains("Buy flour"));
    assert!(
        !render(&services, "/inbox").contains("Buy flour for the weekend"),
        "processed, it leaves the inbox"
    );
}

#[test]
fn nothing_typed_is_no_capture() {
    assert!(shell::composer::capture_for("   ", "c1", now(), &me()).is_none());
}

#[test]
fn another_apps_meal_is_on_the_calendar() {
    let meal = AppItem {
        id: "season:2026-12-11:dinner".into(),
        app: "season".into(),
        title: "Lasagna".into(),
        date: "2026-12-11".parse().expect("a date"),
        span: Span::timed(TimeOfDay::new(18, 0, 0).expect("a time"), TimeOfDay::new(19, 0, 0).expect("a time")).expect("a span"),
        color: event::Color::Success,
        link: "season://plan/2026-12-11/dinner".into(),
    };
    let fake = Arc::new(MemoryAppItems::new());
    fake.set(vec![meal.clone()]);
    let services = Services {
        app_items: fake,
        ..task_assembly::in_memory()
    };
    let html = render(&services, "/calendar");
    assert!(html.contains("Lasagna"), "the meal is drawn: {html}");

    let shown = for_calendar(&[meal], &time::Zone::utc(), &DeviceZones);
    let [item] = shown.as_slice() else { panic!("one item") };
    assert_eq!(
        (item.app.as_str(), item.link.as_str()),
        ("season", "season://plan/2026-12-11/dinner")
    );
}

#[test]
fn an_item_with_no_times_is_all_day() {
    let item = AppItem {
        id: "season:plan".into(),
        app: "season".into(),
        title: "Meal plan".into(),
        date: "2026-12-12".parse().expect("a date"),
        span: Span::AllDay,
        color: event::Color::Neutral,
        link: "season://plan".into(),
    };
    let shown = for_calendar(&[item], &time::Zone::utc(), &DeviceZones);
    assert!(matches!(shown[0].when, time::When::AllDay { days: 1, .. }));
}
