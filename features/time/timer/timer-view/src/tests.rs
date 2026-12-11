//! The timer rendered against the fakes.

use std::sync::Arc;

use kit::{Device, KitProvider};
use project_fake::MemoryProjects;
use timer::Timers as _;
use timer_fake::MemoryTimers;
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn services(timers: &Arc<MemoryTimers>) -> TimerServices {
    TimerServices {
        timers: timers.clone(),
        todos: Arc::new(MemoryTodos::new()),
        projects: Arc::new(MemoryProjects::new()),
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TimerServices,
    mode: Mode,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            TimerView { services: props.services.clone(), mode: props.mode }
        }
    }
}

fn render(timers: &Arc<MemoryTimers>, mode: Mode) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: services(timers),
            mode,
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn log(timers: &MemoryTimers, id: &str, start: &str, end: &str, what: &str) {
    timers
        .execute(TimerAction::Log {
            id: EntryId(id.into()),
            start: at(start),
            end: at(end),
            description: what.into(),
            on: For::None,
        })
        .expect("logged");
}

#[test]
fn entries_show_by_day_with_the_report() {
    let timers = Arc::new(MemoryTimers::new());
    log(&timers, "a", "2026-12-11T09:00:00Z", "2026-12-11T10:30:00Z", "Mix the bridge");
    let html = render(&timers, Mode::Timer);
    assert!(html.contains("Mix the bridge") && html.contains("9 AM to 10:30 AM"), "{html}");
    assert!(
        html.contains("Total 1h 30m") || html.contains("Total 1h30m") || html.contains("Total 1h"),
        "{html}"
    );
}

#[test]
fn an_empty_log_says_so() {
    let html = render(&Arc::new(MemoryTimers::new()), Mode::Timer);
    assert!(html.contains("No time logged yet"), "{html}");
}

#[test]
fn a_running_timer_shows_its_clock_and_stop() {
    let timers = Arc::new(MemoryTimers::new());
    timers
        .execute(TimerAction::Start {
            id: EntryId("r".into()),
            at: at("2026-12-11T16:00:00Z"),
            description: "Edit vocals".into(),
            on: For::None,
        })
        .expect("started");
    let html = render(&timers, Mode::Timer);
    assert!(
        html.contains("Edit vocals") && html.contains("1:07:00") && html.contains("Stop"),
        "{html}"
    );
    let focus = render(&timers, Mode::Focus);
    assert!(
        focus.contains("Running since") && focus.contains("Pause") && focus.contains("Done"),
        "{focus}"
    );
}

#[test]
fn focus_with_nothing_running_offers_one_start() {
    let html = render(&Arc::new(MemoryTimers::new()), Mode::Focus);
    assert!(html.contains("No timer running") && html.contains("Start a timer"), "{html}");
}
