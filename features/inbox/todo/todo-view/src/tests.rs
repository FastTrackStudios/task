//! The to-do screens rendered against the fakes.

use std::sync::Arc;

use kit::{Device, Environment, KitProvider};
use people::Creator;
use project_fake::MemoryProjects;
use time::Instant;
use timer_fake::MemoryTimers;
use todo::{Priority, Todo, TodoAction, Todos as _};
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

struct Fakes {
    todos: Arc<MemoryTodos>,
}

impl Fakes {
    fn new() -> Fakes {
        Fakes {
            todos: Arc::new(MemoryTodos::new()),
        }
    }

    fn add(&self, id: &str, title: &str, due: Option<&str>) {
        let mut todo = Todo::new(id, title, at(NOW));
        todo.due = due.map(|due| due.parse().expect("a date"));
        self.todos.execute(TodoAction::Add { todo }).expect("added");
    }

    fn services(&self) -> TodoServices {
        TodoServices {
            todos: self.todos.clone(),
            timers: Arc::new(MemoryTimers::new()),
            projects: Arc::new(MemoryProjects::new()),
            me: Creator::new("me", "Cody"),
        }
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TodoServices,
    layout: Layout,
    open: Option<Todo>,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            if let Some(todo) = props.open.clone() {
                TodoDetail { services: props.services.clone(), todo, on_close: |()| {} }
            } else {
                TodoView { services: props.services.clone(), layout: props.layout }
            }
        }
    }
}

fn render(services: TodoServices, layout: Layout, open: Option<Todo>) -> String {
    let mut dom = VirtualDom::new_with_props(harness, Harness { services, layout, open });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_list_puts_overdue_first_under_today() {
    let fakes = Fakes::new();
    fakes.add("a", "Send the invoice", Some("2026-12-08"));
    fakes.add("b", "Book the studio", Some("2026-12-30"));
    let html = render(fakes.services(), Layout::List, None);
    assert!(html.contains("To-dos"), "{html}");
    assert!(html.find("Today") < html.find("Upcoming"));
    assert!(html.find("Send the invoice") < html.find("Book the studio"));
    assert!(html.contains("3d late"));
}

#[test]
fn an_empty_list_says_so() {
    let html = render(Fakes::new().services(), Layout::List, None);
    assert!(html.contains("No to-dos yet"), "{html}");
}

#[test]
fn the_board_has_a_column_for_each_status() {
    let fakes = Fakes::new();
    fakes.add("a", "Mix the bridge", Some("2026-12-11"));
    let html = render(fakes.services(), Layout::Board, None);
    for label in ["Open", "In progress", "Waiting", "Done", "Won&#39;t do"] {
        assert!(
            html.contains(label) || html.contains(&label.replace("&#39;", "'")),
            "{label}: {html}"
        );
    }
    assert!(html.contains("Mix the bridge"));
}

#[test]
fn the_detail_shows_the_to_do_in_full() {
    let mut todo = Todo::new("a", "Mix the bridge", at(NOW));
    todo.notes = "Needs a brighter vocal".into();
    todo.priority = Priority::High;
    let html = render(Fakes::new().services(), Layout::List, Some(todo));
    assert!(html.contains("Mix the bridge") && html.contains("Needs a brighter vocal"), "{html}");
    assert!(html.contains("Start the clock") && html.contains("Complete") && html.contains("Delete"));
}

#[test]
fn quick_add_reads_the_words_live() {
    let today = "2026-12-11".parse().expect("a date");
    let draft = capture_parser::parse("Pay rent #bills @home !high ~30m", today);
    let chips = preview_chips(&draft);
    assert!(
        chips.contains(&"#bills".to_string()) && chips.contains(&"@home".to_string()),
        "{chips:?}"
    );
    assert!(
        chips.contains(&"!high".to_string()) && chips.contains(&"~30m".to_string()),
        "{chips:?}"
    );
    assert!(
        preview_chips(&capture_parser::parse("Pay rent", today)).is_empty(),
        "plain words show no chips"
    );
    let timed = preview_chips(&capture_parser::parse("Call Ana tomorrow 3-4pm", today));
    assert!(
        timed.contains(&"at 15:00".to_string()) && timed.contains(&"for 1h".to_string()),
        "{timed:?}"
    );
}

#[test]
fn completing_from_the_screen_goes_through_the_store_and_can_be_undone() {
    let fakes = Fakes::new();
    fakes.add("a", "Mix", Some("2026-12-11"));
    let before = fakes.todos.get(TodoId("a".into())).expect("a to-do");
    let services = fakes.services();
    let tick = TodoAction::Complete {
        id: before.id.clone(),
        on: "2026-12-11".parse().expect("a date"),
    };
    let undo = fakes.todos.list().undo_of(&tick).expect("a tick can be taken back");
    services.todos.execute(tick).expect("completed");
    assert!(!fakes.todos.get(TodoId("a".into())).expect("a to-do").is_open());
    services.todos.execute(undo).expect("undone");
    assert_eq!(fakes.todos.get(TodoId("a".into())).expect("a to-do").status, before.status);
}

#[test]
fn notes_being_typed_stay_when_others_arrive_and_are_saved_when_the_page_closes() {
    let fakes = Fakes::new();
    fakes.add("a", "Mix the bridge", None);
    fakes.add("b", "Book the studio", None);
    let services = fakes.services();
    let todo = |id: &str| fakes.todos.get(todo::TodoId(id.into())).expect("it is there");
    let mut notes = detail::Notes::of(&todo("a"));
    notes.typed = Some("Brighter vocal".into());
    let arrived = Todo {
        notes: "Louder drums".into(),
        ..todo("a")
    };
    assert_eq!(
        notes.show(&services, &arrived),
        "Brighter vocal",
        "what is typed stays on the screen"
    );
    notes.save(&services);
    assert_eq!(todo("a").notes, "Brighter vocal");
    assert_eq!(notes.said, "Brighter vocal", "the next words are an edit of these");
    notes.typed = Some("Brighter vocal, softer drums".into());
    assert_eq!(notes.show(&services, &todo("b")), "", "another to-do is open now");
    assert_eq!(todo("a").notes, "Brighter vocal, softer drums");
}
