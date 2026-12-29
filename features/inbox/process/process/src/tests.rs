use alloc::{string::ToString, vec, vec::Vec};

use capture::{Source, Status};
use people::Creator;
use project::Portfolio;
use time::FixedZones;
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

/// The to-do as a person fills it in on the card. The id is whatever the
/// screen gave it: what is written is named after the capture.
fn a_todo() -> Todo {
    Todo::new("t1", "Call the tuner", Instant(1_800_000_000))
}

/// The to-do the capture becomes.
fn the_todo() -> TodoId {
    todo_id(&capture().id)
}

fn process(world: &mut World, card: &Card, outcome: &Outcome) -> Plan {
    let plan = plan(card, outcome, day("2026-12-11")).expect("it can be decided");
    carry_out(&plan.writes, world).expect("the stores take it");
    plan
}

/// Whether a write only asks if the capture still waits.
fn is_a_question(write: &Write) -> bool {
    matches!(
        write,
        Write::Capture {
            action: CaptureAction::StillWaiting { .. }
        }
    )
}

/// A log with one entry running, started at `start`.
fn running_on(on: For, start: Instant) -> TimerLog {
    TimerLog::new()
        .apply(&TimerAction::Start {
            id: EntryId("old".into()),
            at: start,
            description: String::new(),
            on,
        })
        .expect("nothing else runs")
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
    let changes: Vec<&Write> = plan.writes.iter().filter(|write| !is_a_question(write)).collect();
    assert!(
        matches!(changes.as_slice(), [Write::Todo { .. }, Write::Capture { .. }]),
        "the capture's own change is last"
    );
    assert_eq!(plan.made, Some(Became::Todo(the_todo().0)), "and the plan says what was made");
    let closed = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(closed.status, Status::Processed);
    assert_eq!(closed.into, Some(Became::Todo(the_todo().0)));
    assert!(world.todos.get(&the_todo()).is_some());
    assert_eq!(
        origin_of(&world.captures, &the_todo()).map(|capture| &capture.id),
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
    assert!(
        matches!(plan.writes[failed.at], Write::Todo { .. }),
        "the to-do is the write that failed"
    );
    assert_eq!(failed.why, WriteError::Unavailable("to-dos".into()));
    assert_eq!(failed.to_string(), "the capture stays in the inbox: couldn't write: to-dos");
    let still = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(still.status, Status::Open, "the capture is still in the inbox");
    assert_eq!(still.into, None);
}

#[test]
fn trying_again_after_a_half_finished_decision_makes_no_second_todo_and_closes_the_capture() {
    let (mut world, card) = stored();
    // A clock started on a device that is ahead: "do it now" makes the to-do
    // and is then refused the clock.
    world.timers = running_on(For::None, Instant(1_800_009_999));
    let now = Outcome::DoNow {
        todo: a_todo(),
        entry: EntryId("e1".into()),
        at: Instant(1_800_000_100),
    };
    for _press in 0..2 {
        let plan = plan(&card, &now, day("2026-12-11")).unwrap();
        let failed = carry_out(&plan.writes, &mut world).unwrap_err();
        assert_eq!(failed.why, WriteError::Timer(TimerError::EndsBeforeStart));
        assert_eq!(world.todos.len(), 1, "each press leaves the one to-do");
        assert_eq!(world.captures.get(&card.capture.id).unwrap().status, Status::Open);
    }
    process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    assert_eq!(world.todos.len(), 1);
    assert_eq!(
        world.captures.get(&card.capture.id).unwrap().into,
        Some(Became::Todo(the_todo().0)),
        "and the capture can still be closed"
    );
}

// ── one capture, one thing ──────────────────────────────────────────────

#[test]
fn a_card_opened_before_the_capture_was_processed_makes_nothing_more() {
    for late in every_outcome().into_iter().chain([Outcome::Delete]) {
        let (mut world, card) = stored();
        // The phone made it a to-do; the laptop's deck still shows the card.
        process(&mut world, &card, &Outcome::Task { todo: a_todo() });
        let (captures, todos, calendar) = (world.captures.clone(), world.todos.clone(), world.calendar.clone());
        let (timers, portfolio) = (world.timers.clone(), world.portfolio.clone());

        let late_plan = plan(&card, &late, day("2026-12-11")).expect("the card doesn't know yet");
        let failed = carry_out(&late_plan.writes, &mut world).expect_err("it is no longer waiting");
        assert_eq!(failed.at, 0, "{late:?}: refused before anything is written");
        assert_eq!(failed.to_string(), "this capture was already processed", "{late:?}");
        assert_eq!(
            (world.captures, world.todos, world.calendar, world.timers, world.portfolio),
            (captures, todos, calendar, timers, portfolio),
            "{late:?}"
        );
    }
}

#[test]
fn two_devices_that_process_one_capture_while_apart_make_the_same_thing() {
    // Each device's form gives the to-do an id of its own.
    let from = |id: &str| Todo::new(id, "Call the tuner", Instant(1_800_000_000));
    let (mut phone, card) = stored();
    let (mut laptop, _) = stored();
    process(&mut phone, &card, &Outcome::Task { todo: from("phone-1") });
    process(
        &mut laptop,
        &card,
        &Outcome::DoNow {
            todo: from("laptop-7"),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
    );
    let ids = |world: &World| world.todos.iter().map(|todo| todo.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&phone), ids(&laptop), "one to-do when they meet, not two");
    assert_eq!(phone.captures, laptop.captures, "and the capture names it on both");

    let event = |id: &str| Outcome::Event {
        event: Event::new(id, "Tuner", event_when()),
    };
    let project = |id: &str| Outcome::Project {
        id: ProjectId(id.into()),
        name: "Tuning".into(),
        created: 1_800_000_000,
    };
    for (one, other) in [(event("a"), event("b")), (project("a"), project("b"))] {
        let made = |outcome: &Outcome| plan(&card, outcome, day("2026-12-11")).unwrap().made;
        assert!(made(&one).is_some());
        assert_eq!(made(&one), made(&other));
    }
}

#[test]
fn a_card_is_planned_on_the_capture_as_it_is_now() {
    let (mut world, card) = stored();
    // Since the laptop's deck opened, the phone snoozed the capture.
    process(&mut world, &card, &Outcome::Later { response: Response::Good });
    let snoozed = world.captures.clone();
    let now = card.as_of_now(world.captures.get(&card.capture.id).cloned()).unwrap();
    let done = process(&mut world, &now, &Outcome::Done);
    carry_out(&done.undo.unwrap(), &mut world).unwrap();
    assert_eq!(world.captures, snoozed, "Undo keeps the phone's snooze");

    let gone = card.as_of_now(None).unwrap_err();
    assert_eq!(gone.to_string(), "this capture is not here any more");
    let (_, fresh) = unstored();
    assert_eq!(fresh.as_of_now(None), Ok(fresh.clone()), "words not written yet are not missing");
}

// ── what was written beyond the first line ──────────────────────────────

#[test]
fn what_was_written_beyond_the_first_line_becomes_the_notes() {
    let words = "Dentist\n14 High St\nbring the x-rays";
    let card = Card {
        capture: Capture::new("c1", words, Source::Ui, Instant(1_800_000_000), Creator::nobody()),
        stored: false,
    };
    let mut world = World::default();
    process(
        &mut world,
        &card,
        &Outcome::Event {
            event: Event::new("ev1", "Dentist", event_when()),
        },
    );
    let event = world.calendar.get(&event_id(&card.capture.id)).unwrap();
    assert_eq!(event.notes, "14 High St\nbring the x-rays");
    assert_eq!(event.place, "", "a line that looks like an address is not taken for one");

    let mut world = World::default();
    process(&mut world, &card, &Outcome::Task { todo: a_todo() });
    let notes = &world.todos.get(&the_todo()).unwrap().notes;
    assert_eq!(notes, "", "the form of a to-do shows them, so none is none");
}

#[test]
fn what_is_said_the_second_time_is_what_the_todo_becomes() {
    let (mut world, card) = stored();
    // Started on a device whose clock is ahead: this one can't start before.
    world.timers = running_on(For::None, Instant(1_800_009_999));
    let now = Outcome::DoNow {
        todo: a_todo(),
        entry: EntryId("e1".into()),
        at: Instant(1_800_000_100),
    };
    let first = plan(&card, &now, day("2026-12-11")).unwrap();
    carry_out(&first.writes, &mut world).unwrap_err();
    let waiting = Outcome::Waiting {
        todo: Todo {
            due: Some(day("2026-12-18")),
            ..a_todo()
        },
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-12-11"),
    };
    process(&mut world, &card, &waiting);
    let todo = world.todos.get(&the_todo()).unwrap();
    assert_eq!((todo.status, todo.due), (TodoStatus::Waiting, Some(day("2026-12-18"))));
}

#[test]
fn notes_the_person_filled_in_are_left_as_they_are() {
    let (mut world, card) = stored();
    let todo = Todo {
        notes: "before noon".into(),
        ..a_todo()
    };
    process(&mut world, &card, &Outcome::Task { todo });
    assert_eq!(world.todos.get(&the_todo()).unwrap().notes, "before noon");
}

// ── the rest of the outcomes ────────────────────────────────────────────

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
    let todo = world.todos.get(&the_todo()).unwrap();
    assert_eq!(todo.status, TodoStatus::Waiting);
    let waiting = todo.waiting.as_ref().unwrap();
    assert_eq!((waiting.person.name(), waiting.asked_on), ("Sam", day("2026-12-09")));
    assert_eq!(waiting.days(day("2026-12-11")), 2);
}

#[test]
fn do_it_now_creates_todo_and_starts_timer() {
    let (mut world, card) = stored();
    // Something else was running: switching closes it.
    world.timers = running_on(For::None, Instant(1_800_000_000));
    process(
        &mut world,
        &card,
        &Outcome::DoNow {
            todo: a_todo(),
            entry: EntryId("e1".into()),
            at: Instant(1_800_000_100),
        },
    );
    assert!(world.todos.get(&the_todo()).is_some());
    assert_eq!(world.timers.running().map(|entry| entry.id), Some(EntryId("e1".into())));
    assert!(
        world.timers.in_progress(&For::Todo(the_todo().0)),
        "in progress is derived from the running entry"
    );
    assert_eq!(world.timers.get(&EntryId("old".into())).unwrap().end, Some(Instant(1_800_000_100)));
    assert_eq!(world.captures.get(&card.capture.id).unwrap().into, Some(Became::Todo(the_todo().0)));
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
    let pause = Follow::Pause {
        todo: the_todo(),
        at: Instant(1_800_000_400),
    };
    let paused = follow(&pause, &world.timers);
    carry_out(&paused.writes, &mut world).unwrap();
    assert!(!world.timers.in_progress(&For::Todo(the_todo().0)));
    assert!(world.todos.get(&the_todo()).unwrap().is_open(), "back to the list, still to do");
    assert_eq!(
        world.timers.tracked(&For::Todo(the_todo().0), Instant(1_900_000_000)).as_seconds(),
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
    let finished = follow(&done_at(1_800_000_400), &world.timers);
    carry_out(&finished.writes, &mut world).unwrap();
    assert!(world.timers.running().is_none());
    assert_eq!(world.todos.get(&the_todo()).unwrap().status, TodoStatus::Done);
}

fn done_at(at: i64) -> Follow {
    Follow::Done {
        todo: the_todo(),
        at: Instant(at),
        on: day("2026-12-11"),
    }
}

/// A to-do being done now, its clock running since 1_800_000_100.
fn doing_it_now() -> World {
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
    world
}

#[test]
fn finishing_works_when_the_clock_was_already_stopped_elsewhere() {
    let mut world = doing_it_now();
    let as_the_card_saw_it = world.timers.clone();
    world.timers = world
        .timers
        .apply(&TimerAction::Stop {
            at: Instant(1_800_000_200),
        })
        .unwrap();
    let pause = Follow::Pause {
        todo: the_todo(),
        at: Instant(1_800_000_400),
    };
    assert!(follow(&pause, &world.timers).writes.is_empty(), "there is nothing left to pause");

    // Stopped between the card reading the clock and writing: still finished.
    let finished = follow(&done_at(1_800_000_400), &as_the_card_saw_it);
    carry_out(&finished.writes, &mut world).unwrap();
    assert_eq!(world.todos.get(&the_todo()).unwrap().status, TodoStatus::Done);

    let mut world = doing_it_now();
    world.timers = world
        .timers
        .apply(&TimerAction::Stop {
            at: Instant(1_800_000_200),
        })
        .unwrap();
    let finished = follow(&done_at(1_800_000_400), &world.timers);
    carry_out(&finished.writes, &mut world).unwrap();
    assert_eq!(world.todos.get(&the_todo()).unwrap().status, TodoStatus::Done);
    assert_eq!(
        world.timers.tracked(&For::Todo(the_todo().0), Instant(1_900_000_000)).as_seconds(),
        100,
        "and the time tracked is what the clock ran"
    );
}

#[test]
fn finishing_leaves_another_running_clock_alone() {
    let mut world = doing_it_now();
    // The phone has switched to something else since.
    world.timers = world
        .timers
        .apply(&TimerAction::Switch {
            id: EntryId("e2".into()),
            at: Instant(1_800_000_200),
            description: "Mixing".into(),
            on: For::Todo("another".into()),
        })
        .unwrap();
    let running = world.timers.clone();
    for how in [
        Follow::Pause {
            todo: the_todo(),
            at: Instant(1_800_000_400),
        },
        done_at(1_800_000_400),
    ] {
        carry_out(&follow(&how, &world.timers).writes, &mut world).unwrap();
        assert_eq!(world.timers, running, "{how:?}");
    }
    assert_eq!(world.todos.get(&the_todo()).unwrap().status, TodoStatus::Done);
}

#[test]
fn finishing_works_when_the_clock_was_started_on_a_device_that_is_ahead() {
    let mut world = doing_it_now();
    let finished = follow(&done_at(1_800_000_050), &world.timers);
    carry_out(&finished.writes, &mut world).unwrap();
    assert!(world.timers.running().is_none());
    assert_eq!(world.todos.get(&the_todo()).unwrap().status, TodoStatus::Done);
}

#[test]
fn finishing_what_another_device_finished_is_no_error() {
    let mut world = doing_it_now();
    world.todos = world
        .todos
        .apply(&TodoAction::Complete {
            id: the_todo(),
            on: day("2026-12-11"),
        })
        .unwrap();
    carry_out(&follow(&done_at(1_800_000_400), &world.timers).writes, &mut world).unwrap();
    assert!(world.timers.running().is_none(), "and its clock stops");
}

/// "Do it now" on `t1`, and what the timer was made to do since.
fn doing_it_now(since: &[TimerAction]) -> World {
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
    for action in since {
        world.timers = world.timers.apply(action).unwrap();
    }
    world
}

fn done_on_the_card() -> Plan {
    follow(&Follow::Done {
        todo: TodoId("t1".into()),
        at: Instant(1_800_000_400),
        on: day("2026-12-11"),
    })
}

#[test]
fn done_on_the_card_leaves_another_todos_clock_running() {
    let mut world = doing_it_now(&[TimerAction::Switch {
        id: EntryId("mixing".into()),
        at: Instant(1_800_000_200),
        description: "Mixing".into(),
        on: For::Todo("t2".into()),
    }]);
    let pause = follow(&Follow::Pause {
        todo: TodoId("t1".into()),
        at: Instant(1_800_000_300),
    });
    assert!(
        carry_out(&pause.writes, &mut world).is_err(),
        "it isn't this to-do's clock to pause"
    );
    carry_out(&done_on_the_card().writes, &mut world).unwrap();
    assert_eq!(world.timers.running().map(|entry| entry.id), Some(EntryId("mixing".into())));
    assert_eq!(world.todos.get(&TodoId("t1".into())).unwrap().status, TodoStatus::Done);
}

#[test]
fn done_on_the_card_completes_it_when_the_clock_was_already_stopped() {
    let mut world = doing_it_now(&[TimerAction::Stop {
        at: Instant(1_800_000_200),
        id: None,
        on: None,
    }]);
    carry_out(&done_on_the_card().writes, &mut world).unwrap();
    assert_eq!(world.todos.get(&TodoId("t1".into())).unwrap().status, TodoStatus::Done);
    assert_eq!(
        world.timers.tracked(&For::Todo("t1".into()), Instant(1_900_000_000)).as_seconds(),
        100
    );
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
            .get(&project_id(&card.capture.id))
            .map(|project| project.core.name.as_str()),
        Some("Tuning")
    );
    let closed = world.captures.get(&card.capture.id).unwrap();
    assert_eq!(closed.into.as_ref().map(ToString::to_string), Some("project:c1-project".into()));
    assert_eq!(
        world
            .captures
            .origin_of(&Became::Project("c1-project".into()))
            .map(|capture| &capture.id),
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
    let id = event_id(&card.capture.id);
    assert!(world.calendar.get(&id).is_some());
    assert_eq!(world.captures.get(&card.capture.id).unwrap().into, Some(Became::Event(id.0)));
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
    assert_eq!(
        origin_of(&world.captures, &the_todo()).map(|capture| capture.words.as_str()),
        Some(WORDS),
        "the to-do still leads back to what was typed"
    );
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
fn undoing_a_decision_on_words_just_typed_files_them_open() {
    for outcome in [Outcome::Later { response: Response::Good }, Outcome::Done, Outcome::Delete] {
        let (mut world, card) = unstored();
        let plan = process(&mut world, &card, &outcome);
        carry_out(&plan.undo.expect("it offers Undo"), &mut world).unwrap();
        let back = world.captures.get(&card.capture.id).expect("the words are not lost");
        assert_eq!(back, &card.capture, "{outcome:?}: as they were typed");
        assert_eq!(back.status, Status::Open);
        assert_eq!(
            world.captures.due_queue(day("2026-12-11")).len(),
            1,
            "{outcome:?}: and in the inbox"
        );
    }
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
