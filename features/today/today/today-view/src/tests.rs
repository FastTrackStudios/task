//! Today rendered against the fakes.

use std::sync::Arc;

use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use kit::{Device, Environment, KitProvider};
use timer_fake::MemoryTimers;
use todo::{Todo, Todos as _};
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn services(todos: &Arc<MemoryTodos>) -> TodayServices {
    TodayServices {
        todos: todos.clone(),
        timers: Arc::new(MemoryTimers::new()),
        captures: Arc::new(MemoryCaptures::new()),
        events: Arc::new(MemoryEvents::new()),
    }
}

fn add(todos: &MemoryTodos, id: &str, title: &str, due: &str) {
    let mut todo = Todo::new(id, title, at(NOW));
    todo.due = Some(due.parse().expect("a date"));
    todos.execute(TodoAction::Add { todo }).expect("added");
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TodayServices,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            TodayView { services: props.services.clone(), on_open_inbox: |()| {}, on_open: |_| {} }
        }
    }
}

fn render(todos: &Arc<MemoryTodos>) -> String {
    let mut dom = VirtualDom::new_with_props(harness, Harness { services: services(todos) });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn overdue_is_loudest_and_leads() {
    let todos = Arc::new(MemoryTodos::new());
    add(&todos, "a", "Plan the set", "2026-12-11");
    add(&todos, "b", "Send the invoice", "2026-12-04");
    add(&todos, "c", "Later thing", "2026-12-30");
    let html = render(&todos);
    assert!(html.find("Send the invoice") < html.find("Plan the set"), "{html}");
    assert!(html.contains("7d late") && html.contains("1 overdue"));
    assert!(!html.contains("Later thing"), "not due yet");
}

#[test]
fn an_empty_day_says_so() {
    let html = render(&Arc::new(MemoryTodos::new()));
    assert!(html.contains("Nothing due"), "{html}");
}

#[test]
fn lateness_reads_in_days_then_weeks() {
    assert_eq!(
        [1, 13, 14, 30].map(late_words),
        ["1d late", "13d late", "2w late", "4w late"].map(String::from)
    );
}
