//! The inbox rendered against the fakes, and every outcome carried out
//! against them: the screen is exercised without the real assembly.

use std::sync::Arc;

use capture::{Capture, CaptureAction, CaptureId, Response, Source, Status};
use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use kit::{Device, Environment, KitProvider};
use people::{Creator, Person};
use process::{Card, Outcome};
use project_fake::MemoryProjects;
use time::{Date, Instant};
use timer_fake::MemoryTimers;
use todo::{Todo, Todos as _};
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn today() -> Date {
    "2026-12-11".parse().expect("a date")
}

struct Fakes {
    captures: Arc<MemoryCaptures>,
    todos: Arc<MemoryTodos>,
    events: Arc<MemoryEvents>,
    timers: Arc<MemoryTimers>,
    projects: Arc<MemoryProjects>,
}

impl Fakes {
    fn new() -> Fakes {
        Fakes {
            captures: Arc::new(MemoryCaptures::new()),
            todos: Arc::new(MemoryTodos::new()),
            events: Arc::new(MemoryEvents::new()),
            timers: Arc::new(MemoryTimers::new()),
            projects: Arc::new(MemoryProjects::new()),
        }
    }

    fn services(&self) -> InboxServices {
        InboxServices {
            captures: self.captures.clone(),
            todos: self.todos.clone(),
            events: self.events.clone(),
            timers: self.timers.clone(),
            projects: self.projects.clone(),
            me: Creator::new("me", "Cody"),
        }
    }

    fn capture(&self, id: &str, words: &str, created: &str) -> Capture {
        let mut capture = Capture::new(id, words, Source::Ui, at(created), Creator::new("me", "Cody"));
        capture.status = Status::Open;
        self.captures
            .execute(CaptureAction::Add { capture: capture.clone() })
            .expect("added");
        capture
    }

    fn card(&self, id: &str) -> Card {
        Card {
            capture: self.captures.get(CaptureId(id.into())).expect("a capture"),
            stored: true,
        }
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: InboxServices,
    environment: Environment,
    words: Option<String>,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: props.environment.clone(), device: Device::in_memory(),
            if let Some(words) = props.words.clone() {
                ProcessNow { services: props.services.clone(), words, on_close: |()| {} }
            } else {
                InboxView { services: props.services.clone(), on_capture: |()| {}, on_open_todos: |()| {} }
            }
        }
    }
}

fn render(fakes: &Fakes, words: Option<&str>) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: fakes.services(),
            environment: Environment::fixed(at(NOW)),
            words: words.map(str::to_string),
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_inbox_lists_what_is_due_oldest_first() {
    let fakes = Fakes::new();
    fakes.capture(
        "b",
        "Return the library books #chore @errands\nthey are on the hall table",
        "2026-12-11T14:07:00Z",
    );
    fakes.capture("a", "Call the roofer", "2026-12-09T12:00:00Z");
    let html = render(&fakes, None);
    assert!(html.contains("Inbox"), "{html}");
    assert!(html.contains("Process 2"), "the header says how many");
    assert!(html.find("Call the roofer") < html.find("Return the library books"), "oldest first");
    assert!(html.contains("2d") && html.contains("3h"), "ages read like a list");
    assert!(html.contains("from you"));
    assert!(html.contains("#chore") && html.contains("@errands") && html.contains("they are on the hall table"));
}

#[test]
fn an_empty_inbox_offers_capture_and_the_todos() {
    let html = render(&Fakes::new(), None);
    assert!(
        html.contains("Inbox clear") && html.contains("Capture") && html.contains("Go to to-dos"),
        "{html}"
    );
}

#[test]
fn the_list_says_so_when_everything_is_put_off() {
    let fakes = Fakes::new();
    let mut later = fakes.capture("a", "Renew the passport", "2026-12-01T12:00:00Z");
    later.resurface_on = Some("2027-01-20".parse().expect("a date"));
    fakes.captures.execute(CaptureAction::Put { capture: later }).expect("put");
    assert!(render(&fakes, None).contains("Inbox clear"));
}

#[test]
fn process_now_shows_the_card_on_words_not_yet_stored() {
    let fakes = Fakes::new();
    let html = render(&fakes, Some("Book the van for Saturday"));
    for tile in [
        "Do it now",
        "Make a to-do",
        "Make an event",
        "Snooze",
        "Waiting on someone",
        "It&#39;s a project",
        "Already done",
        "Delete",
    ] {
        assert!(html.contains(tile), "the card offers `{tile}`: {html}");
    }
    assert!(html.contains("Book the van for Saturday"));
    assert!(!html.contains(">Skip<"), "a single fresh capture doesn't skip");
    assert!(fakes.captures.list().is_empty(), "nothing is written until a decision");
}

#[test]
fn a_task_outcome_writes_the_todo_then_the_capture() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Buy flour @errands", "2026-12-10T10:00:00Z");
    let mut todo = Todo::new("t1", "Buy flour", at(NOW));
    todo.contexts.insert("@errands".into());
    let decided = run::decide(&fakes.services(), &fakes.card("c1"), &Outcome::Task { todo }, today()).expect("decided");
    assert_eq!(decided, Decided::Filed("Task added: Buy flour".into()));
    assert!(fakes.todos.get(process::todo_id(&CaptureId("c1".into()))).is_some());
    let capture = fakes.captures.get(CaptureId("c1".into())).expect("kept");
    assert_eq!(
        (capture.status, capture.into.map(|into| into.to_string())),
        (Status::Processed, Some("todo:c1-todo".into()))
    );
}

#[test]
fn a_refused_write_leaves_the_capture_in_the_inbox() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Buy flour", "2026-12-10T10:00:00Z");
    let blank = Todo::new("t1", "   ", at(NOW));
    let refused = run::decide(&fakes.services(), &fakes.card("c1"), &Outcome::Task { todo: blank }, today());
    assert!(refused.is_err());
    assert_eq!(fakes.captures.get(CaptureId("c1".into())).expect("kept").status, Status::Open);
}

#[test]
fn waiting_names_the_person_and_the_day_asked() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Quote for the roof", "2026-12-10T10:00:00Z");
    let outcome = Outcome::Waiting {
        todo: Todo::new("t1", "Quote for the roof", at(NOW)),
        person: Person::named("Sam").expect("a name"),
        asked_on: today(),
    };
    run::decide(&fakes.services(), &fakes.card("c1"), &outcome, today()).expect("decided");
    let made = fakes.todos.get(process::todo_id(&CaptureId("c1".into()))).expect("made");
    assert_eq!(made.status, todo::Status::Waiting);
    assert_eq!(made.waiting.map(|waiting| waiting.asked_on), Some(today()));
}

#[test]
fn do_it_now_starts_the_clock_and_finishing_stops_it() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Reply to Sam", "2026-12-10T10:00:00Z");
    let services = fakes.services();
    let outcome = Outcome::DoNow {
        todo: Todo::new("t1", "Reply to Sam", at(NOW)),
        entry: timer::EntryId("e1".into()),
        at: at(NOW),
    };
    run::decide(&services, &fakes.card("c1"), &outcome, today()).expect("decided");
    use timer::Timers as _;
    assert!(
        fakes
            .timers
            .log()
            .running()
            .is_some_and(|entry| entry.on == timer::For::Todo("c1-todo".into()))
    );
    let later = at("2026-12-11T17:30:00Z");
    run::follow(
        &services,
        &process::Follow::Done {
            todo: process::todo_id(&CaptureId("c1".into())),
            at: later,
            on: today(),
        },
    )
    .expect("followed");
    assert!(fakes.timers.log().running().is_none());
    assert_eq!(
        fakes.todos.get(process::todo_id(&CaptureId("c1".into()))).expect("kept").status,
        todo::Status::Done
    );
}

#[test]
fn an_event_outcome_adds_to_the_calendar() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Dentist on Tuesday at 10", "2026-12-10T10:00:00Z");
    let form = shape::EventForm::new("Dentist", today(), 9 * 60);
    let environment = Environment::fixed(at(NOW));
    let event = form.event("e1", &time::Zone::utc(), &environment).expect("an event");
    run::decide(&fakes.services(), &fakes.card("c1"), &Outcome::Event { event }, today()).expect("decided");
    use event::Events as _;
    assert!(fakes.events.get(process::event_id(&CaptureId("c1".into()))).is_some());
}

#[test]
fn a_project_outcome_creates_it() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Renovate the studio", "2026-12-10T10:00:00Z");
    let outcome = Outcome::Project {
        id: project::ProjectId("p1".into()),
        name: "Renovate the studio".into(),
        created: 0,
    };
    let decided = run::decide(&fakes.services(), &fakes.card("c1"), &outcome, today()).expect("decided");
    assert_eq!(decided, Decided::Filed("New project: Renovate the studio".into()));
    use project::Projects as _;
    assert!(fakes.projects.get(process::project_id(&CaptureId("c1".into()))).is_some());
}

#[test]
fn later_done_and_delete_come_back_with_undo() {
    for (outcome, check) in [
        (Outcome::Later { response: Response::Good }, "later"),
        (Outcome::Done, "done"),
        (Outcome::Delete, "delete"),
    ] {
        let fakes = Fakes::new();
        let before = fakes.capture("c1", "Think about the garden", "2026-12-10T10:00:00Z");
        let services = fakes.services();
        let decided = run::decide(&services, &fakes.card("c1"), &outcome, today()).expect("decided");
        let (_, undo) = deck::toast_for(&decided).expect("a toast");
        let undo = undo.expect(check).to_vec();
        run::undo(&services, &undo).expect("undone");
        assert_eq!(
            fakes.captures.get(CaptureId("c1".into())),
            Some(before),
            "{check}: back exactly as it was"
        );
    }
}

#[test]
fn a_suggestion_can_be_kept_or_dismissed() {
    let fakes = Fakes::new();
    let mut suggestion = fakes.capture("s1", "Renew the domain", "2026-12-10T10:00:00Z");
    suggestion.status = Status::Suggested;
    fakes.captures.execute(CaptureAction::Put { capture: suggestion }).expect("put");
    let html = render(&fakes, None);
    assert!(html.contains("Inbox") && html.contains("Renew the domain"));
    let decided = run::decide(&fakes.services(), &fakes.card("s1"), &Outcome::Keep, today()).expect("kept");
    assert_eq!(decided, Decided::Kept);
    assert_eq!(fakes.captures.get(CaptureId("s1".into())).expect("kept").status, Status::Open);
}

#[test]
fn closing_a_fresh_capture_undecided_files_it_open() {
    let fakes = Fakes::new();
    let fresh = Capture::new("n1", "Idea for the intro", Source::Ui, at(NOW), Creator::new("me", "Cody"));
    run::close_undecided(
        &fakes.services(),
        &Card {
            capture: fresh,
            stored: false,
        },
    )
    .expect("filed");
    assert_eq!(fakes.captures.get(CaptureId("n1".into())).expect("filed").status, Status::Open);
}

#[test]
fn the_count_is_the_one_number() {
    let fakes = Fakes::new();
    fakes.capture("a", "one", "2026-12-10T10:00:00Z");
    fakes.capture("b", "two", "2026-12-10T11:00:00Z");
    assert_eq!(to_process_count(&fakes.captures.list(), today()), 2);
}

#[test]
fn undo_keeps_what_another_device_did_before_the_decision() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Call the roofer", "2026-12-09T12:00:00Z");
    let card = fakes.card("c1");
    let today = "2026-12-11".parse().unwrap();
    let later = CaptureAction::Later {
        id: CaptureId("c1".into()),
        response: Response::Good,
        today,
    };
    fakes.captures.execute(later).unwrap();
    let snoozed = fakes.card("c1").capture;
    let done = run::decide(&fakes.services(), &card, &Outcome::Done, today).unwrap();
    let (_, undo) = deck::toast_for(&done).unwrap();
    run::undo(&fakes.services(), undo.unwrap()).unwrap();
    assert_eq!(fakes.card("c1").capture, snoozed);
}

#[test]
fn undo_leaves_what_another_device_made_of_it() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Call the roofer", "2026-12-09T12:00:00Z");
    let later = Outcome::Later { response: Response::Good };
    let today = "2026-12-11".parse().unwrap();
    let decided = run::decide(&fakes.services(), &fakes.card("c1"), &later, today).unwrap();
    let into = Some(capture::Became::Todo("c1-todo".into()));
    let id = CaptureId("c1".into());
    fakes.captures.execute(CaptureAction::Process { id, into }).unwrap();
    let (_, undo) = deck::toast_for(&decided).unwrap();
    assert!(run::undo(&fakes.services(), undo.unwrap()).is_err());
    assert_eq!(fakes.card("c1").capture.status, Status::Processed);
}

#[test]
fn doing_it_now_goes_on_from_a_clock_that_is_ahead() {
    use timer::Timers as _;
    let fakes = Fakes::new();
    fakes.capture("c1", "Fix the tap", "2026-12-09T12:00:00Z");
    let ahead = at("2026-12-11T10:02:00Z");
    let start = |id: &str, at| timer::TimerAction::Switch {
        id: timer::EntryId(id.into()),
        at,
        description: String::new(),
        on: timer::For::None,
    };
    fakes.timers.execute(start("e0", ahead)).unwrap();
    let now = Outcome::DoNow {
        todo: todo::Todo::new("t", "Fix the tap", at("2026-12-11T10:01:00Z")),
        entry: timer::EntryId("e1".into()),
        at: at("2026-12-11T10:01:00Z"),
    };
    run::decide(&fakes.services(), &fakes.card("c1"), &now, "2026-12-11".parse().unwrap()).unwrap();
    let running = fakes.timers.log().running().unwrap();
    assert_eq!((running.id.0.as_str(), running.start), ("e1", ahead));
}
