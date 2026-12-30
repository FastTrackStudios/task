//! The to-do screens rendered against the fakes.

use std::sync::Arc;

use kit::{Device, KitProvider};
use project_fake::MemoryProjects;
use time::Instant;
use timer_fake::MemoryTimers;
use todo::Todo;
use todo_fake::MemoryTodos;

use super::*;
use crate::remember::{Folds, keep_filters, keep_folds, keep_layout};

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

struct Fakes {
    todos: Arc<MemoryTodos>,
    device: Device,
}

impl Fakes {
    fn new() -> Fakes {
        Fakes {
            todos: Arc::new(MemoryTodos::new()),
            device: Device::in_memory(),
        }
    }

    fn add(&self, id: &str, title: &str, due: Option<&str>) {
        self.add_with(id, title, |todo| todo.due = due.map(|due| due.parse().expect("a date")));
    }

    fn add_with(&self, id: &str, title: &str, change: impl FnOnce(&mut Todo)) {
        let mut todo = Todo::new(id, title, at(NOW));
        change(&mut todo);
        self.todos.execute(TodoAction::Add { todo }).expect("added");
    }

    fn services(&self) -> TodoServices {
        TodoServices {
            todos: self.todos.clone(),
            timers: Arc::new(MemoryTimers::new()),
            projects: Arc::new(MemoryProjects::new()),
            me: Creator::new("me", "Robin"),
        }
    }

    /// The screen as this device opens it.
    fn render(&self) -> String {
        let mut dom = VirtualDom::new_with_props(
            harness,
            Harness {
                services: self.services(),
                device: self.device.clone(),
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TodoServices,
    device: Device,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: props.device.clone(),
            TodoView { services: props.services.clone() }
        }
    }
}

/// Where `words` stand in the page; the test fails when they don't.
fn place(html: &str, words: &str) -> usize {
    html.find(words).unwrap_or_else(|| panic!("no {words:?} in {html}"))
}

#[test]
fn the_list_puts_overdue_first_under_today() {
    let fakes = Fakes::new();
    fakes.add("a", "Send the invoice", Some("2026-12-08"));
    fakes.add("b", "Book the studio", Some("2026-12-30"));
    let html = fakes.render();
    place(&html, "To-dos");
    assert!(place(&html, "data-section=\"Today\"") < place(&html, "data-section=\"Upcoming\""));
    assert!(place(&html, "1 overdue") < place(&html, "Send the invoice"));
    assert!(place(&html, "Send the invoice") < place(&html, "Book the studio"));
    place(&html, "3d late");
}

#[test]
fn an_empty_list_says_so() {
    place(&Fakes::new().render(), "No to-dos yet");
}

#[test]
fn unsorted_is_counted_and_folded_below_what_is_dated() {
    let fakes = Fakes::new();
    fakes.add("a", "Send the invoice", Some("2026-12-30"));
    fakes.add("b", "A loose thought", None);
    let html = fakes.render();
    assert!(place(&html, "data-section=\"Upcoming\"") < place(&html, "data-section=\"Unsorted\""));
    assert!(!html.contains("A loose thought"), "{html}");

    keep_folds(&fakes.device, &Folds::default().toggled("Unsorted", false));
    place(&fakes.render(), "A loose thought");
}

#[test]
fn subtasks_stand_under_their_parent_with_a_count() {
    let fakes = Fakes::new();
    fakes.add("a", "Release the single", Some("2026-12-11"));
    fakes.add_with("b", "Master it", |todo| todo.parent = Some(TodoId("a".into())));
    let html = fakes.render();
    assert!(place(&html, "Release the single") < place(&html, "Master it"));
    place(&html, "0/1");
}

#[test]
fn a_long_section_draws_a_page_and_offers_the_rest() {
    let fakes = Fakes::new();
    for at in 0..90 {
        fakes.add(&format!("t{at}"), &format!("To-do number {at}"), Some("2026-12-11"));
    }
    let html = fakes.render();
    assert_eq!(html.matches("data-todo-row").count(), 80);
    place(&html, "Show 10 more");
}

#[test]
fn the_filter_a_device_kept_is_on_and_in_sight() {
    let fakes = Fakes::new();
    fakes.add_with("a", "Pay rent", |todo| {
        todo.tags.insert("bills".into());
    });
    fakes.add("b", "Mix the bridge", Some("2026-12-11"));
    keep_filters(&fakes.device, &Filters::default().with_pick("tag:bills", true));
    let html = fakes.render();
    place(&html, "Remove filter #bills");
    place(&html, "Pay rent");
    assert!(!html.contains("Mix the bridge"), "{html}");

    keep_filters(&fakes.device, &Filters::default().with_pick("tag:gone", true));
    place(&fakes.render(), "Nothing matches");
}

#[test]
fn the_board_has_a_column_for_each_status_and_a_card_once() {
    let fakes = Fakes::new();
    fakes.add("a", "Mix the bridge", Some("2026-12-11"));
    fakes.add("b", "A loose thought", None);
    keep_layout(&fakes.device, Layout::Board);
    let html = fakes.render();
    assert_eq!(html.matches("data-column").count(), board::COLUMNS.len());
    place(&html, "data-column=\"In progress\"");
    place(&html, "Mix the bridge");
    assert_eq!(html.matches("A loose thought").count(), 1, "in a column, and in no strip above it");
}

#[test]
fn quick_add_reads_the_words_live() {
    let today = "2026-12-11".parse().expect("a date");
    let draft = capture_parser::parse("Pay rent #bills @home !high ~30m", today);
    let chips = preview_chips(&draft);
    for chip in ["#bills", "@home", "!high", "~30m"] {
        assert!(chips.iter().any(|shown| shown == chip), "{chip}: {chips:?}");
    }
    assert!(
        preview_chips(&capture_parser::parse("Pay rent", today)).is_empty(),
        "plain words show no chips"
    );
    let timed = preview_chips(&capture_parser::parse("Call Ana tomorrow 3-4pm", today));
    assert!(timed.contains(&"3 PM for 1h".to_string()), "{timed:?}");
}

#[test]
fn completing_from_the_screen_goes_through_the_store_and_can_be_undone() {
    let fakes = Fakes::new();
    fakes.add("a", "Mix", Some("2026-12-11"));
    let before = fakes.todos.list();
    let services = fakes.services();
    let tick = TodoAction::Complete {
        id: TodoId("a".into()),
        on: "2026-12-11".parse().expect("a date"),
    };
    let undo = fakes.todos.list().undo_of(&tick).expect("a tick can be taken back");
    services.todos.execute(tick).expect("completed");
    assert!(!fakes.todos.get(TodoId("a".into())).expect("a to-do").is_open());
    services.todos.execute(undo).expect("undone");
    assert_eq!(fakes.todos.list(), before);
}
