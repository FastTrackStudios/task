//! The inbox rendered against the fakes, and every outcome carried out
//! against them: the screen is exercised without the real assembly.

use std::sync::Arc;

use capture::{Capture, CaptureAction, CaptureId, Response, Source, Status};
use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use kit::{Device, Environment, KitProvider, loaded::LoadedNow};
use people::{Creator, Person};
use process::{Card, Outcome};
use project_fake::MemoryProjects;
use time::{Date, Instant};
use timer_fake::MemoryTimers;
use todo::{Todo, TodoAction, TodoId, Todos as _};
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
            me: Creator::new("user:me", "Me"),
        }
    }

    fn capture(&self, id: &str, words: &str, created: &str) -> Capture {
        let mut capture = Capture::new(id, words, Source::Ui, at(created), Creator::new("user:me", "Me"));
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
    loaded: Loaded,
}

fn harness(props: Harness) -> Element {
    use_context_provider(|| LoadedNow(Signal::new(props.loaded)));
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
    render_when(Loaded::Ready, fakes, words)
}

fn render_when(loaded: Loaded, fakes: &Fakes, words: Option<&str>) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: fakes.services(),
            environment: Environment::fixed(at(NOW)),
            words: words.map(str::to_string),
            loaded,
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
    assert!(
        html.contains("3h · #chore · @errands · they are on the hall table"),
        "a phone's row says it all in one line: {html}"
    );
}

#[test]
fn a_phone_processes_from_the_pill_while_something_waits() {
    let fakes = Fakes::new();
    assert!(!render(&fakes, None).contains("process-pill"), "nothing to process");
    fakes.capture("a", "Call the roofer", "2026-12-09T12:00:00Z");
    assert!(render(&fakes, None).contains("process-pill"));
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
fn nothing_is_not_said_before_the_first_sync() {
    let html = render_when(Loaded::Loading, &Fakes::new(), None);
    assert!(html.contains("Inbox") && html.contains("animate-pulse"), "{html}");
    assert!(!html.contains("Inbox clear"));
    let fakes = Fakes::new();
    fakes.capture("a", "Call the roofer", "2026-12-09T12:00:00Z");
    let html = render_when(Loaded::Loading, &fakes, None);
    assert!(
        html.contains("Call the roofer") && !html.contains("animate-pulse"),
        "what is here is shown"
    );
}

#[test]
fn a_person_named_in_the_words_stays_in_them() {
    let fakes = Fakes::new();
    fakes.capture("a", "Ask @ana about the amp", "2026-12-11T14:07:00Z");
    assert!(render(&fakes, None).contains("Ask @ana about the amp"));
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
        person: Person::named("Ana").expect("a name"),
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
    fakes.capture("c1", "Reply to Ana", "2026-12-10T10:00:00Z");
    let services = fakes.services();
    let outcome = Outcome::DoNow {
        todo: Todo::new("t1", "Reply to Ana", at(NOW)),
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
fn done_now_is_done_when_the_clock_went_on_to_something_else() {
    use timer::Timers as _;
    let fakes = Fakes::new();
    fakes.capture("c1", "Reply to Ana", "2026-12-10T10:00:00Z");
    fakes.capture("c2", "Order strings", "2026-12-10T11:00:00Z");
    let services = fakes.services();
    for (id, todo, entry, from) in [("c1", "t1", "e1", NOW), ("c2", "t2", "e2", "2026-12-11T17:20:00Z")] {
        let outcome = Outcome::DoNow {
            todo: Todo::new(todo, "One of two", at(NOW)),
            entry: timer::EntryId(entry.into()),
            at: at(from),
        };
        run::decide(&services, &fakes.card(id), &outcome, today()).expect("decided");
    }
    run::follow(
        &services,
        &process::Follow::Done {
            todo: process::todo_id(&CaptureId("c1".into())),
            at: at("2026-12-11T17:30:00Z"),
            on: today(),
        },
    )
    .expect("followed");
    assert_eq!(fakes.todos.get(TodoId("c1-todo".into())).expect("kept").status, todo::Status::Done);
    assert!(
        fakes
            .timers
            .log()
            .running()
            .is_some_and(|entry| entry.on == timer::For::Todo("c2-todo".into())),
        "the other clock runs on"
    );
}

#[test]
fn an_event_outcome_adds_to_the_calendar() {
    let fakes = Fakes::new();
    let capture = fakes.capture("c1", "Dentist tomorrow\nbring the card", "2026-12-10T10:00:00Z");
    let environment = Environment::fixed(at(NOW));
    let form = shape::EventForm::new(&shape::reading(&capture, &environment, &[]), environment.zoned_now().local());
    let event = form.event("e1", &time::Zone::utc(), &environment).expect("an event");
    run::decide(&fakes.services(), &fakes.card("c1"), &Outcome::Event { event }, today()).expect("decided");
    use event::Events as _;
    let made = fakes
        .events
        .get(process::event_id(&CaptureId("c1".into())))
        .expect("in the calendar");
    assert_eq!((made.title.as_str(), made.notes.as_str()), ("Dentist", "bring the card"));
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
fn a_decision_on_words_never_stored_is_undone_into_the_inbox() {
    for outcome in [Outcome::Later { response: Response::Good }, Outcome::Done, Outcome::Delete] {
        let fakes = Fakes::new();
        let services = fakes.services();
        let fresh = Capture::new("n1", "Idea for the intro", Source::Ui, at(NOW), Creator::new("user:me", "Me"));
        let card = Card {
            capture: fresh.clone(),
            stored: false,
        };
        run::decide(&services, &card, &outcome, today()).expect("decided");
        run::undo(&services, &run::file_open(&fresh)).expect("undone");
        assert_eq!(fakes.captures.get(CaptureId("n1".into())), Some(fresh), "{outcome:?}");
    }
}

#[test]
fn one_decided_elsewhere_says_so_in_words() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Buy flour", "2026-12-10T10:00:00Z");
    let up = fakes.card("c1");
    run::decide(&fakes.services(), &up, &Outcome::Done, today()).expect("on the other device");
    let refused = run::decide(&fakes.services(), &up, &Outcome::Done, today());
    assert_eq!(refused, Err("This one was already dealt with.".into()));
}

#[test]
fn one_decided_twice_makes_one_thing() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Buy flour", "2026-12-10T10:00:00Z");
    let (services, up) = (fakes.services(), fakes.card("c1"));
    let task = |id: &str| Outcome::Task {
        todo: Todo::new(id, "Buy flour", at(NOW)),
    };
    run::decide(&services, &up, &task("t1"), today()).expect("decided");
    let again = run::decide(&services, &up, &task("t2"), today());
    assert_eq!(again, Err("This one was already dealt with.".into()));
    assert_eq!(fakes.todos.list().len(), 1, "refused before a to-do was made");
}

#[test]
fn one_deleted_elsewhere_makes_nothing() {
    let fakes = Fakes::new();
    fakes.capture("c1", "Buy flour", "2026-12-10T10:00:00Z");
    let up = fakes.card("c1");
    fakes
        .captures
        .execute(CaptureAction::Delete {
            id: CaptureId("c1".into()),
        })
        .expect("deleted");
    let outcome = Outcome::Task {
        todo: Todo::new("t1", "Buy flour", at(NOW)),
    };
    let refused = run::decide(&fakes.services(), &up, &outcome, today());
    assert_eq!(refused, Err("This one was already dealt with.".into()));
    assert!(fakes.todos.list().is_empty());
    assert!(fakes.captures.get(CaptureId("c1".into())).is_none(), "it stays deleted");
}

#[test]
fn do_it_now_takes_over_a_clock_that_started_later() {
    use timer::Timers as _;
    let fakes = Fakes::new();
    fakes.capture("c1", "Reply to Ana", "2026-12-10T10:00:00Z");
    fakes.capture("c2", "Order strings", "2026-12-10T11:00:00Z");
    let services = fakes.services();
    // The first was started on a device whose clock is ahead.
    let ahead = at("2026-12-11T17:20:00Z");
    for (id, todo, entry, from) in [("c1", "t1", "e1", ahead), ("c2", "t2", "e2", at(NOW))] {
        let outcome = Outcome::DoNow {
            todo: Todo::new(todo, "One of two", at(NOW)),
            entry: timer::EntryId(entry.into()),
            at: from,
        };
        run::decide(&services, &fakes.card(id), &outcome, today()).expect("decided");
    }
    let running = fakes.timers.log().running().expect("a clock");
    assert_eq!((running.on, running.start), (timer::For::Todo("c2-todo".into()), ahead));
}

#[test]
fn done_now_is_done_when_it_was_finished_elsewhere() {
    use timer::Timers as _;
    let fakes = Fakes::new();
    fakes.capture("c1", "Reply to Ana", "2026-12-10T10:00:00Z");
    let services = fakes.services();
    let outcome = Outcome::DoNow {
        todo: Todo::new("t1", "Reply to Ana", at(NOW)),
        entry: timer::EntryId("e1".into()),
        at: at(NOW),
    };
    run::decide(&services, &fakes.card("c1"), &outcome, today()).expect("decided");
    let id = process::todo_id(&CaptureId("c1".into()));
    fakes
        .todos
        .execute(TodoAction::Complete {
            id: id.clone(),
            on: today(),
        })
        .expect("on the other device");
    // Its clock runs on, and this device's is behind it.
    let done = process::Follow::Done {
        todo: id.clone(),
        at: at("2026-12-11T17:00:00Z"),
        on: today(),
    };
    run::follow(&services, &done).expect("followed");
    assert!(fakes.timers.log().running().is_none(), "and its clock is stopped");
    assert_eq!(fakes.todos.get(id).expect("kept").status, todo::Status::Done);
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
    let fresh = Capture::new("n1", "Idea for the intro", Source::Ui, at(NOW), Creator::new("user:me", "Me"));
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
