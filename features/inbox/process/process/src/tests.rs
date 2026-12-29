use alloc::{string::ToString, vec, vec::Vec};

use capture::{Source, Status};
use people::Creator;
use project::Portfolio;
use time::FixedZones;
use timer::TimerLog;
use todo::TodoList;

use super::*;

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

/// Every store, as plain values; applying a write is the contracts' own rule.
#[derive(Default)]
struct World {
    captures: CaptureList,
    todos: TodoList,
    calendar: event::Calendar,
    timers: TimerLog,
    portfolio: Portfolio,
    /// Refuse every to-do write, as a store that is down.
    todos_down: bool,
}

impl Sink for World {
    fn write(&mut self, write: &Write) -> Result<(), WriteError> {
        match write {
            Write::Capture { action } => self.captures = self.captures.apply(action)?,
            Write::Todo { .. } if self.todos_down => return Err(WriteError::Unavailable("to-dos".to_string())),
            Write::Todo { action } => self.todos = self.todos.apply(action)?,
            Write::Event { action } => self.calendar = self.calendar.apply(&FixedZones, action)?,
            Write::Project { by, action } => self.portfolio = self.portfolio.apply(*by, action)?,
            Write::Timer { action } => self.timers = self.timers.apply(action)?,
        }
        Ok(())
    }
}

const WORDS: &str = "Call the tuner\nabout Thursday";

fn capture() -> Capture {
    Capture::new("c1", WORDS, Source::Ui, Instant(1_800_000_000), Creator::new("user:1", "Ana"))
}

fn stored() -> (World, Card) {
    let mut world = World::default();
    world.captures = world.captures.apply(&CaptureAction::Add { capture: capture() }).unwrap();
    (
        world,
        Card {
            capture: capture(),
            stored: true,
        },
    )
}

fn unstored() -> (World, Card) {
    (
        World::default(),
        Card {
            capture: capture(),
            stored: false,
        },
    )
}

fn a_todo() -> Todo {
    Todo::new("t1", "Call the tuner", Instant(1_800_000_000))
}

fn process(world: &mut World, card: &Card, outcome: &Outcome) -> Plan {
    let plan = plan(card, outcome, day("2026-12-11")).expect("it can be decided");
    carry_out(&plan.writes, world).expect("the stores take it");
    plan
}

fn every_outcome() -> Vec<Outcome> {
    vec![
        Outcome::Task { todo: a_todo() },
        Outcome::Waiting {
            todo: a_todo(),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-11"),
        },
        Outcome::DoNow {
            todo: a_todo(),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
        Outcome::Project {
            id: ProjectId("p1".into()),
            name: "Tuning".into(),
            created: 1_800_000_000,
        },
        Outcome::Event {
            event: Event::new("ev1", "Tuner", event_when()),
        },
        Outcome::Later { response: Response::Good },
        Outcome::Done,
        Outcome::Keep,
    ]
}

fn event_when() -> time::When {
    let start = time::Zoned::utc(Instant(1_800_100_000));
    time::When::Timed {
        end: start.plus(time::Duration::hours(1)),
        start,
    }
}

// ── the words ───────────────────────────────────────────────────────────

#[test]
fn every_decision_keeps_the_words() {
    for outcome in every_outcome() {
        let (mut world, mut card) = stored();
        if matches!(outcome, Outcome::Keep) {
            card.capture.status = Status::Suggested;
            world.captures = CaptureList::from_captures([card.capture.clone()]);
        }
        process(&mut world, &card, &outcome);
        assert_eq!(world.captures.get(&card.capture.id).unwrap().words, WORDS, "{outcome:?}");
    }
}

// ── the outcomes ────────────────────────────────────────────────────────

#[test]
fn task_outcome_creates_todo_then_closes_capture() {
    let (mut world, card) = stored();
    let plan = process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    assert!(matches!(plan.writes.first(), Some(Write::Todo { .. })));
    assert!(
        matches!(plan.writes.last(), Some(Write::Capture { .. })),
        "the capture's own change is last"
    );
    let closed = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(closed.status, Status::Processed);
    assert_eq!(closed.into, Some(Became::Todo("t1".into())));
    assert!(world.todos.get(&TodoId("t1".into())).is_some());
    assert_eq!(
        origin_of(&world.captures, &TodoId("t1".into())).map(|capture| &capture.id),
        Some(&card.capture.id),
        "and the to-do walks back to its words"
    );
}

#[test]
fn processed_todo_appears_on_the_list() {
    let (mut world, card) = stored();
    process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    assert!(world.todos.iter().any(|todo| todo.title == "Call the tuner" && todo.is_open()));
}

#[test]
fn failed_create_leaves_capture_open() {
    let (mut world, card) = stored();
    world.todos_down = true;
    let plan = plan(&card, &Outcome::Task { todo: a_todo() }, day("2026-12-11")).unwrap();
    let failed = carry_out(&plan.writes, &mut world).unwrap_err();
    assert_eq!(failed.at, 0);
    assert_eq!(failed.why, WriteError::Unavailable("to-dos".into()));
    let still = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(still.status, Status::Open, "the capture is still in the inbox");
    assert_eq!(still.into, None);
}

#[test]
fn a_refused_todo_leaves_the_capture_open_too() {
    let (mut world, card) = stored();
    world.todos = world.todos.apply(&TodoAction::Add { todo: a_todo() }).unwrap();
    let plan = plan(&card, &Outcome::Task { todo: a_todo() }, day("2026-12-11")).unwrap();
    let failed = carry_out(&plan.writes, &mut world).unwrap_err();
    assert!(matches!(failed.why, WriteError::Todo(TodoError::Exists { .. })), "{failed:?}");
    assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Open);
}

#[test]
fn waiting_outcome_sets_person_and_asked_date() {
    let (mut world, card) = stored();
    process(
        &mut world,
        &card,
        &Outcome::Waiting {
            todo: a_todo(),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-09"),
        },
    );
    let todo = world.todos.get(&TodoId("t1".into())).unwrap();
    assert_eq!(todo.status, TodoStatus::Waiting);
    let waiting = todo.waiting.as_ref().unwrap();
    assert_eq!((waiting.person.name(), waiting.asked_on), ("Sam", day("2026-12-09")));
    assert_eq!(waiting.days(day("2026-12-11")), 2);
}

#[test]
fn do_it_now_creates_todo_and_starts_timer() {
    let (mut world, card) = stored();
    // Something else was running: switching closes it.
    world.timers = world
        .timers
        .apply(&TimerAction::Start {
            id: EntryId("old".into()),
            at: Instant(1_800_000_000),
            description: String::new(),
            on: For::None,
        })
        .unwrap();
    process(
        &mut world,
        &card,
        &Outcome::DoNow {
            todo: a_todo(),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
    );
    assert!(world.todos.get(&TodoId("t1".into())).is_some());
    assert_eq!(world.timers.running().map(|entry| entry.id), Some(EntryId("e1".into())));
    assert!(
        world.timers.in_progress(&For::Todo("t1".into())),
        "in progress is derived from the running entry"
    );
    assert_eq!(world.timers.get(&EntryId("old".into())).unwrap().end, Some(Instant(1_800_000_100)));
    assert_eq!(world.captures.get(&card.capture.id).unwrap().into, Some(Became::Todo("t1".into())));
}

#[test]
fn pause_stops_timer_and_reopens() {
    let (mut world, card) = stored();
    process(
        &mut world,
        &card,
        &Outcome::DoNow {
            todo: a_todo(),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
    );
    let paused = follow(&Follow::Pause {
        todo: TodoId("t1".into()),
        at: Instant(1_800_000_400),
    });
    carry_out(&paused.writes, &mut world).unwrap();
    assert!(!world.timers.in_progress(&For::Todo("t1".into())));
    assert!(
        world.todos.get(&TodoId("t1".into())).unwrap().is_open(),
        "back to the list, still to do"
    );
    assert_eq!(
        world.timers.tracked(&For::Todo("t1".into()), Instant(1_900_000_000)).as_seconds(),
        300
    );
}

#[test]
fn done_stops_timer_and_completes() {
    let (mut world, card) = stored();
    process(
        &mut world,
        &card,
        &Outcome::DoNow {
            todo: a_todo(),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
    );
    let finished = follow(&Follow::Done {
        todo: TodoId("t1".into()),
        at: Instant(1_800_000_400),
        on: day("2026-12-11"),
    });
    carry_out(&finished.writes, &mut world).unwrap();
    assert!(world.timers.running().is_none());
    assert_eq!(world.todos.get(&TodoId("t1".into())).unwrap().status, TodoStatus::Done);
}

#[test]
fn project_outcome_links_back() {
    let (mut world, card) = stored();
    process(
        &mut world,
        &card,
        &Outcome::Project {
            id: ProjectId("p1".into()),
            name: "Tuning".into(),
            created: 1_800_000_000,
        },
    );
    assert_eq!(
        world
            .portfolio
            .get(&ProjectId("p1".into()))
            .map(|project| project.core.name.as_str()),
        Some("Tuning")
    );
    let closed = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(closed.into.as_ref().map(ToString::to_string), Some("project:p1".into()));
    assert_eq!(
        world.captures.origin_of(&Became::Project("p1".into())).map(|capture| &capture.id),
        Some(&card.capture.id)
    );
}

#[test]
fn event_outcome_creates_event_and_closes_capture() {
    let (mut world, card) = stored();
    process(
        &mut world,
        &card,
        &Outcome::Event {
            event: Event::new("ev1", "Tuner", event_when()),
        },
    );
    assert!(world.calendar.get(&event::EventId("ev1".into())).is_some());
    assert_eq!(
        world.captures.get(&card.capture.id).unwrap().into,
        Some(Became::Event("ev1".into()))
    );
}

#[test]
fn done_is_recorded_not_deleted() {
    let (mut world, card) = stored();
    process(&mut world, &card, &Outcome::Done);
    let done = world.captures.get(&card.capture.id).unwrap();
    assert_eq!((done.status, &done.into), (Status::Processed, &None));
    assert!(!done.is_due(day("2026-12-11")));
}

#[test]
fn later_snoozes_and_stays_open() {
    let (mut world, card) = stored();
    process(&mut world, &card, &Outcome::Later { response: Response::Easy });
    let later = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(later.status, Status::Open);
    assert!(later.resurface_on.unwrap() > day("2026-12-11"));
    assert_eq!(later.reviews, 1);
    assert!(world.captures.due_queue(day("2026-12-11")).is_empty());
}

#[test]
fn delete_removes() {
    let (mut world, card) = stored();
    process(&mut world, &card, &Outcome::Delete);
    assert!(world.captures.is_empty());
}

// ── a card on words not yet written ─────────────────────────────────────

#[test]
fn first_decision_writes_once() {
    let (mut world, card) = unstored();
    let plan = process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    let adds = plan
        .writes
        .iter()
        .filter(|write| {
            matches!(
                write,
                Write::Capture {
                    action: CaptureAction::Add { .. }
                }
            )
        })
        .count();
    assert_eq!(adds, 1, "the capture is written once");
    assert_eq!(world.captures.len(), 1);
    assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Processed);
}

#[test]
fn closing_an_unstored_capture_files_it_open() {
    let (mut world, card) = unstored();
    let closing = close_undecided(&card);
    carry_out(&closing.writes, &mut world).unwrap();
    assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Open, "In your inbox");
    assert!(
        close_undecided(&Card { stored: true, ..card }).writes.is_empty(),
        "a stored one is left alone"
    );
}

#[test]
fn deleting_unstored_writes_nothing() {
    let (mut world, card) = unstored();
    let plan = process(&mut world, &card, &Outcome::Delete);
    assert!(plan.writes.is_empty());
    assert!(!plan.undoable());
    assert!(world.captures.is_empty());
}

// ── suggestions ─────────────────────────────────────────────────────────

fn suggested() -> (World, Card) {
    let card = Card {
        capture: Capture {
            status: Status::Suggested,
            source: Source::Mcp,
            ..capture()
        },
        stored: true,
    };
    let world = World {
        captures: CaptureList::from_captures([card.capture.clone()]),
        ..World::default()
    };
    (world, card)
}

#[test]
fn keep_opens_a_suggestion() {
    let (mut world, card) = suggested();
    process(&mut world, &card, &Outcome::Keep);
    assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Open);
}

#[test]
fn keeping_a_suggestion_twice_is_no_error() {
    // The laptop's card still shows the suggestion the phone has kept.
    let (mut world, card) = suggested();
    process(&mut world, &card, &Outcome::Keep);
    let kept = world.captures.clone();
    process(&mut world, &card, &Outcome::Keep);
    assert_eq!(world.captures, kept, "it was an ordinary capture already, and stays one");
}

#[test]
fn dismiss_removes_it() {
    let (mut world, card) = suggested();
    process(&mut world, &card, &Outcome::Delete);
    assert!(world.captures.is_empty());
}

#[test]
fn any_decision_accepts_it() {
    let (mut world, card) = suggested();
    process(&mut world, &card, &Outcome::Later { response: Response::Easy });
    assert_eq!(
        world.captures.get(&card.capture.id).unwrap().status,
        Status::Open,
        "put off, and accepted in passing"
    );
    let (mut world, card) = suggested();
    process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Processed);
}

// ── undo ────────────────────────────────────────────────────────────────

#[test]
fn undo_restores_exactly() {
    for outcome in [Outcome::Later { response: Response::Good }, Outcome::Done, Outcome::Delete] {
        let (mut world, card) = stored();
        let before = world.captures.clone();
        let plan = process(&mut world, &card, &outcome);
        assert_ne!(world.captures, before, "{outcome:?} changed something");
        let undo = plan.undo.expect("it offers Undo");
        carry_out(&undo, &mut world).unwrap();
        assert_eq!(world.captures, before, "{outcome:?}: written back exactly, recreated if deleted");
    }
}

#[test]
fn undoing_an_unstored_decision_takes_it_back_out() {
    let (mut world, card) = unstored();
    let plan = process(&mut world, &card, &Outcome::Done);
    carry_out(&plan.undo.unwrap(), &mut world).unwrap();
    assert!(world.captures.is_empty());
}

#[test]
fn task_outcome_is_not_undoable() {
    let (_, card) = stored();
    for outcome in every_outcome() {
        let offers = plan(
            &Card {
                capture: Capture {
                    status: if matches!(outcome, Outcome::Keep) {
                        Status::Suggested
                    } else {
                        Status::Open
                    },
                    ..card.capture.clone()
                },
                stored: true,
            },
            &outcome,
            day("2026-12-11"),
        )
        .unwrap()
        .undoable();
        let expected = matches!(outcome, Outcome::Later { .. } | Outcome::Done | Outcome::Delete);
        assert_eq!(offers, expected, "{outcome:?}: only what made nothing elsewhere can be undone");
    }
}

// ── refusals ────────────────────────────────────────────────────────────

#[test]
fn what_cannot_be_decided_is_refused_before_any_write() {
    let (mut world, card) = stored();
    process(&mut world, &card, &Outcome::Done);
    let processed = Card {
        capture: world.captures.get(&card.capture.id).unwrap().clone(),
        stored: true,
    };
    for outcome in [
        Outcome::Done,
        Outcome::Later { response: Response::Hard },
        Outcome::Task { todo: a_todo() },
    ] {
        assert!(
            matches!(
                plan(&processed, &outcome, day("2026-12-11")),
                Err(ProcessError::Capture(CaptureError::NotWaiting { .. }))
            ),
            "{outcome:?}"
        );
    }
    let (_, open) = stored();
    assert_eq!(
        plan(
            &open,
            &Outcome::Task {
                todo: Todo::new("t", " ", Instant(0))
            },
            day("2026-12-11")
        ),
        Err(ProcessError::NoTitle)
    );
    let done_todo = Todo {
        status: TodoStatus::Done,
        ..a_todo()
    };
    assert_eq!(
        plan(&open, &Outcome::Task { todo: done_todo }, day("2026-12-11")),
        Err(ProcessError::NotOpen { status: TodoStatus::Done })
    );
}

#[test]
fn a_plan_is_data_a_surface_can_send() {
    let (_, card) = stored();
    let outcome = Outcome::Later { response: Response::Good };
    let json = serde_json::to_string(&outcome).unwrap();
    assert!(json.contains("\"outcome\":\"later\""), "{json}");
    let plan = plan(&card, &outcome, day("2026-12-11")).unwrap();
    let back: Plan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
    assert_eq!(back, plan);
}
