use std::sync::Arc;

use capture::{Capture, CaptureAction, CaptureId, Captures, Source, Status};
use capture_fake::MemoryCaptures;
use event::Event;
use event_fake::MemoryEvents;
use people::Creator;
use process::{Card, Outcome, carry_out, plan};
use project::{ProjectId, Projects};
use project_fake::MemoryProjects;
use time::{Date, Instant};
use timer::{EntryId, For, TimerAction, Timers};
use timer_fake::MemoryTimers;
use todo::{Todo, TodoId, Todos};
use todo_fake::MemoryTodos;

use super::*;

const WORDS: &str = "Call the tuner\nabout Thursday";

fn day() -> Date {
    "2026-12-11".parse().expect("a date")
}

/// The stores, and the fakes behind them to look inside.
struct Rig {
    stores: Stores,
    captures: Arc<MemoryCaptures>,
    todos: Arc<MemoryTodos>,
    projects: Arc<MemoryProjects>,
    timers: Arc<MemoryTimers>,
    events: Arc<MemoryEvents>,
}

fn rig() -> Rig {
    let captures = Arc::new(MemoryCaptures::new());
    let todos = Arc::new(MemoryTodos::new());
    let projects = Arc::new(MemoryProjects::new());
    let timers = Arc::new(MemoryTimers::new());
    let events = Arc::new(MemoryEvents::new());
    Rig {
        stores: Stores {
            captures: captures.clone(),
            todos: todos.clone(),
            events: events.clone(),
            projects: projects.clone(),
            timers: timers.clone(),
        },
        captures,
        todos,
        projects,
        timers,
        events,
    }
}

fn capture() -> Capture {
    Capture::new("c1", WORDS, Source::Ui, Instant(1_800_000_000), Creator::new("user:1", "Ana"))
}

fn stored(rig: &Rig) -> Card {
    rig.captures.execute(CaptureAction::Add { capture: capture() }).expect("added");
    Card {
        capture: capture(),
        stored: true,
    }
}

fn a_todo() -> Todo {
    Todo::new("t1", "Call the tuner", Instant(1_800_000_000))
}

/// The to-do the capture becomes, named after it.
fn the_todo() -> TodoId {
    process::todo_id(&capture().id)
}

fn decide(rig: &mut Rig, card: &Card, outcome: &Outcome) -> Result<(), process::Failed> {
    let plan = plan(card, outcome, day()).expect("it can be decided");
    carry_out(&plan.writes, &mut rig.stores)
}

#[test]
fn a_task_becomes_a_todo_and_the_capture_is_processed() {
    let mut rig = rig();
    let card = stored(&rig);
    decide(&mut rig, &card, &Outcome::Task { todo: a_todo() }).expect("the stores take it");
    assert_eq!(rig.todos.get(the_todo()).expect("the to-do is there").title, "Call the tuner");
    let kept = rig.captures.get(CaptureId("c1".into())).expect("the words are kept");
    assert_eq!(kept.words, WORDS);
    assert_eq!(kept.status, Status::Processed);
}

#[test]
fn doing_it_now_makes_the_todo_and_starts_the_clock() {
    let mut rig = rig();
    let card = stored(&rig);
    let outcome = Outcome::DoNow {
        todo: a_todo(),
        entry: EntryId("e1".into()),
        at: Instant(1_800_000_100),
    };
    decide(&mut rig, &card, &outcome).expect("the stores take it");
    assert!(rig.todos.get(the_todo()).is_some());
    assert!(rig.timers.get(EntryId("e1".into())).is_some(), "an entry is running");
}

#[test]
fn a_project_and_an_event_are_written_to_their_own_stores() {
    let mut rig = rig();
    let card = stored(&rig);
    let project = Outcome::Project {
        id: ProjectId("p1".into()),
        name: "Tuning".into(),
        created: 1_800_000_000,
    };
    decide(&mut rig, &card, &project).expect("the project is made");
    assert_eq!(
        rig.projects
            .get(process::project_id(&card.capture.id))
            .expect("the project is there")
            .core
            .name,
        "Tuning"
    );

    let mut rig = self::rig();
    let card = stored(&rig);
    let start = time::Zoned::utc(Instant(1_800_100_000));
    let when = time::When::Timed {
        end: start.plus(time::Duration::hours(1)),
        start,
    };
    let event = Outcome::Event {
        event: Event::new("ev1", "Tuner", when),
    };
    decide(&mut rig, &card, &event).expect("the event is made");
    assert!(rig.events.get(process::event_id(&card.capture.id)).is_some());
}

#[test]
fn a_store_that_refuses_leaves_the_capture_in_the_inbox() {
    let mut rig = rig();
    let card = stored(&rig);
    // A clock that says it started later than now can't be switched from.
    let running = TimerAction::Start {
        id: EntryId("ahead".into()),
        at: Instant(1_800_009_999),
        description: String::new(),
        on: For::None,
    };
    rig.timers.execute(running).expect("started");
    let outcome = Outcome::DoNow {
        todo: a_todo(),
        entry: EntryId("e1".into()),
        at: Instant(1_800_000_100),
    };
    decide(&mut rig, &card, &outcome).expect_err("refused");
    assert_eq!(rig.captures.get(CaptureId("c1".into())).expect("kept").status, Status::Open);
    // Decided another way, it is closed, and the to-do is still the one.
    decide(&mut rig, &card, &Outcome::Task { todo: a_todo() }).expect("the stores take it");
    assert_eq!(rig.todos.list().len(), 1);
    assert_eq!(rig.captures.get(CaptureId("c1".into())).expect("kept").status, Status::Processed);
}

#[test]
fn a_capture_already_processed_is_refused_before_anything_is_written() {
    let mut rig = rig();
    let card = stored(&rig);
    decide(&mut rig, &card, &Outcome::Task { todo: a_todo() }).expect("the stores take it");
    let start = time::Zoned::utc(Instant(1_800_100_000));
    let when = time::When::Timed {
        end: start.plus(time::Duration::hours(1)),
        start,
    };
    // The same card, still open in a list from before.
    let again = Outcome::Event {
        event: Event::new("ev1", "Tuner", when),
    };
    let failed = decide(&mut rig, &card, &again).expect_err("it is no longer waiting");
    assert_eq!(failed.to_string(), "this capture was already processed");
    assert!(rig.events.get(process::event_id(&card.capture.id)).is_none(), "no event was made");
}
