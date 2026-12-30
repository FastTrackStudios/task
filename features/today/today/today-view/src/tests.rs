//! Today rendered against the fakes, and what it draws worked out at one
//! moment.

use std::sync::Arc;

use capture::{Capture, CaptureAction, Captures as _, Source};
use capture_fake::MemoryCaptures;
use event::{Color, Event, EventAction, Events as _};
use event_fake::MemoryEvents;
use kit::{Device, Environment, KitProvider, check::Edge, loaded::LoadedNow};
use people::{Creator, Person};
use time::{Date, Duration, FixedZones, When, Zone, Zoned};
use timer::Timers as _;
use timer_fake::MemoryTimers;
use todo::{Anchor, Placed, Priority, Repeat, Todo, TodoAction, TodoError, Todos as _};
use todo_fake::MemoryTodos;

use super::{
    shown::{late_words, length_words, was_due},
    *,
};

/// A Friday.
const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

#[derive(Default)]
struct Fakes {
    todos: Arc<MemoryTodos>,
    timers: Arc<MemoryTimers>,
    captures: Arc<MemoryCaptures>,
    events: Arc<MemoryEvents>,
}

impl Fakes {
    fn services(&self) -> TodayServices {
        TodayServices {
            todos: self.todos.clone(),
            timers: self.timers.clone(),
            captures: self.captures.clone(),
            events: self.events.clone(),
        }
    }

    fn todo(&self, id: &str, title: &str, due: &str) {
        let mut todo = Todo::new(id, title, at(NOW));
        todo.due = Some(day(due));
        self.todos.execute(TodoAction::Add { todo }).expect("added");
    }

    /// The clock started on this at 17:00, in place of the one that ran.
    fn clock(&self, id: &str, on: For) {
        let action = TimerAction::Switch {
            id: EntryId(id.into()),
            at: at("2026-12-11T17:00:00Z"),
            description: String::new(),
            on,
        };
        self.timers.execute(action).expect("started");
    }

    fn finish(&self, id: &str) -> Result<Finish, TodoError> {
        finish(
            &self.todos.list(),
            &self.timers.log(),
            &TodoId(id.into()),
            at(NOW),
            day("2026-12-11"),
        )
    }

    fn event(&self, id: &str, title: &str, from: &str, to: &str) {
        let hour = |text: &str| Zoned::utc(at(&format!("2026-12-11T{text}:00Z")));
        let when = When::timed(hour(from), hour(to)).expect("a span");
        self.events
            .execute(EventAction::Add {
                event: Event::new(id, title, when),
            })
            .expect("added");
    }

    fn stores(&self) -> Stores {
        Stores {
            todos: self.todos.list(),
            captures: self.captures.list(),
            log: self.timers.log(),
            calendar: self.events.calendar(),
        }
    }

    fn shown(&self, declined: &[String], now: &str) -> Shown {
        shown(&self.stores(), declined, at(now), &Zone::utc(), &FixedZones)
    }

    fn render(&self, loaded: Loaded) -> String {
        let mut dom = VirtualDom::new_with_props(
            harness,
            Harness {
                services: self.services(),
                loaded,
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TodayServices,
    loaded: Loaded,
}

fn harness(props: Harness) -> Element {
    let loaded = use_signal(|| props.loaded);
    use_context_provider(|| LoadedNow(loaded));
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            TodayView { services: props.services.clone(), on_open_inbox: |()| {}, on_open: |_| {} }
        }
    }
}

#[test]
fn overdue_is_loudest_and_leads() {
    let fakes = Fakes::default();
    fakes.todo("a", "Plan the set", "2026-12-11");
    fakes.todo("b", "Send the invoice", "2026-12-04");
    fakes.todo("c", "Later thing", "2026-12-30");
    let html = fakes.render(Loaded::Ready);
    assert!(html.find("Send the invoice") < html.find("Plan the set"), "{html}");
    assert!(html.contains("7d late") && html.contains("1 overdue"));
    assert!(!html.contains("Later thing"), "not due yet");
    assert!(html.contains("Fri, December 11"), "which day it is: {html}");
}

#[test]
fn an_empty_day_says_so_once_the_copies_are_read() {
    let fakes = Fakes::default();
    assert!(fakes.render(Loaded::Ready).contains("Nothing due"));
    let loading = fakes.render(Loaded::Loading);
    assert!(!loading.contains("Nothing due"), "nobody knows yet: {loading}");
    assert!(loading.contains("animate-pulse"));
    fakes.event("a", "Standup", "09:30", "09:45");
    let first_come = fakes.render(Loaded::Loading);
    assert!(
        first_come.contains("Standup") && !first_come.contains("Nothing due"),
        "the events came before the to-dos: {first_come}"
    );
}

#[test]
fn lateness_reads_in_days_then_weeks() {
    assert_eq!(
        [1, 13, 14, 30].map(late_words),
        ["1d late", "13d late", "2w late", "4w late"].map(String::from)
    );
}

#[test]
fn a_long_queue_shows_eight_and_how_many_more() {
    let fakes = Fakes::default();
    for at in 0..11 {
        fakes.todo(&format!("t{at:02}"), &format!("Number {at:02}"), "2026-12-11");
    }
    let html = fakes.render(Loaded::Ready);
    assert!(html.contains("3 more"), "{html}");
    assert!(html.contains("Number 07") && !html.contains("Number 08"));
}

#[test]
fn an_event_is_over_on_or_ahead_by_the_clock() {
    let fakes = Fakes::default();
    fakes.event("a", "Standup", "09:30", "09:45");
    fakes.event("b", "Rehearsal", "17:00", "18:30");
    fakes.event("c", "Dinner", "20:00", "21:00");
    let phases = |now: &str| {
        let events = fakes.shown(&[], now).events;
        events.iter().map(|event| event.phase).collect::<Vec<_>>()
    };
    assert_eq!(phases(NOW), [Phase::Past, Phase::Now, Phase::Ahead]);
    assert_eq!(
        phases("2026-12-11T09:45:00Z"),
        [Phase::Past, Phase::Ahead, Phase::Ahead],
        "it ends as it ends"
    );
    let row = &fakes.shown(&[], NOW).events[1];
    assert_eq!((row.starts.as_str(), row.ends.as_deref()), ("5 PM", Some("6:30 PM")));
    assert!(
        fakes.shown(&[], "2026-12-12T00:01:00Z").events.is_empty(),
        "tomorrow has none of them"
    );
}

#[test]
fn an_all_day_event_has_no_hours_and_a_colour() {
    let fakes = Fakes::default();
    let mut event = Event::new("a", "Holiday", When::all_day(day("2026-12-11")));
    event.color = Color::Success;
    fakes.events.execute(EventAction::Add { event }).expect("added");
    let row = &fakes.shown(&[], NOW).events[0];
    assert_eq!((row.starts.as_str(), row.ends.as_deref()), ("All day", None));
    assert_eq!((row.phase, row.bar), (Phase::Ahead, "bg-emerald-400"));
}

#[test]
fn one_thing_is_suggested_and_not_now_brings_the_next() {
    let fakes = Fakes::default();
    fakes.todo("a", "Plan the set", "2026-12-11");
    fakes.todo("b", "Send the invoice", "2026-12-04");
    let first = fakes.shown(&[], NOW).suggested.expect("something to do");
    assert_eq!((first.title.as_str(), first.action), ("Send the invoice", "Done"));
    assert_eq!(first.step, Step::Done("b".into()));
    let next = fakes.shown(&[first.key], NOW).suggested.expect("the next one");
    assert_eq!((next.title.as_str(), next.why), ("Plan the set", Why::DueToday));
}

#[test]
fn what_is_set_aside_is_back_tomorrow() {
    let (today, tomorrow) = (day("2026-12-11"), day("2026-12-12"));
    let kept = declining(&declining("", today, "overdue:b"), today, "process");
    assert_eq!(kept, "2026-12-11|overdue:b|process");
    assert_eq!(declined_on(&kept, today), ["overdue:b", "process"]);
    assert!(declined_on(&kept, tomorrow).is_empty());
    assert_eq!(declining(&kept, tomorrow, "process"), "2026-12-12|process");
}

#[test]
fn a_desk_says_the_captures_once_and_a_phone_in_a_row() {
    let fakes = Fakes::default();
    let capture = Capture::new("c1", "Ring Ana back", Source::Ui, at(NOW), Creator::nobody());
    fakes.captures.execute(CaptureAction::Add { capture }).expect("added");
    let alone = fakes.shown(&[], NOW);
    assert_eq!(alone.suggested.as_ref().map(|card| card.step.clone()), Some(Step::Process));
    assert!(alone.suggests_inbox() && !alone.is_bare_on_a_phone());
    let aside = fakes.shown(&["process".to_string()], NOW);
    assert!(aside.badge == 1 && !aside.suggests_inbox(), "the line says it");
    let html = fakes.render(Loaded::Ready);
    assert!(html.contains("1 to process") && html.contains("1 capture to process"), "{html}");
}

#[test]
fn a_phone_leaves_out_what_its_lists_show() {
    let fakes = Fakes::default();
    let listed = || fakes.shown(&[], NOW).suggested.map(|card| (card.title, card.listed));
    // Tracked, still open, and due some other day: only the suggestion has it.
    fakes.todo("a", "Mix the single", "2026-12-30");
    fakes.clock("e1", For::Todo("a".into()));
    fakes.timers.execute(TimerAction::Stop { at: at(NOW) }).expect("stopped");
    assert_eq!(listed(), Some(("Mix the single".to_string(), false)));
    fakes
        .todos
        .execute(TodoAction::SetDue {
            id: TodoId("a".into()),
            due: Some(day("2026-12-11")),
        })
        .expect("moved");
    assert_eq!(listed(), Some(("Mix the single".to_string(), true)));
    // Placed for now: Start is what is new about it.
    let place = TodoAction::Place {
        id: TodoId("a".into()),
        placed: Some(Placed {
            start: Zoned::utc(at("2026-12-11T17:00:00Z")),
            length: Duration::minutes(30),
        }),
    };
    fakes.todos.execute(place).expect("placed");
    assert_eq!(listed(), Some(("Mix the single".to_string(), false)));
}

#[test]
fn a_phone_with_only_the_past_and_a_clock_has_nothing_to_show() {
    let fakes = Fakes::default();
    fakes.event("a", "Standup", "09:30", "09:45");
    fakes.clock("e1", For::None);
    let shown = fakes.shown(&[], NOW);
    assert!(!shown.is_bare() && shown.is_bare_on_a_phone());
    fakes.event("b", "Rehearsal", "17:00", "18:30");
    assert!(!fakes.shown(&[], NOW).is_bare_on_a_phone());
}

#[test]
fn a_late_day_is_named_in_the_fewest_words() {
    let today = day("2026-12-29");
    assert_eq!(
        ["2026-12-28", "2026-12-25", "2026-12-20", "2026-12-01", "2025-11-03"].map(|due| was_due(day(due), today)),
        ["Yesterday", "Friday", "Sunday 20", "Dec 1", "Nov 3, 2025"].map(String::from)
    );
    assert_eq!([10, 60, 90].map(length_words), ["10 min", "1 h", "1 h 30"].map(String::from));
}

#[test]
fn the_facts_are_late_urgent_when_how_long_and_where() {
    let fakes = Fakes::default();
    let mut todo = Todo::new("a", "Renew the library card", at(NOW));
    todo.due = Some(day("2026-12-04"));
    todo.priority = Priority::High;
    todo.estimate = Some(Duration::minutes(10));
    todo.contexts.insert("@town".into());
    todo.placed = Some(Placed {
        start: Zoned::utc(at("2026-12-11T19:30:00Z")),
        length: Duration::minutes(30),
    });
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    fakes.todo("b", "Water the seedlings", "2026-12-11");
    let queue = fakes.shown(&[], NOW).queue;
    let said: Vec<(&str, bool)> = queue[0].facts.iter().map(|fact| (fact.words.as_str(), fact.loud)).collect();
    assert_eq!(
        said,
        [
            ("Friday 4", true),
            ("High", true),
            ("7:30 PM", false),
            ("10 min", false),
            ("@town", false)
        ]
    );
    assert!(queue[1].facts.is_empty(), "nothing to say, so no line");
    let (late, due) = parted(queue);
    assert_eq!((late.len(), due.len()), (1, 1));
    let html = fakes.render(Loaded::Ready);
    let (overdue, to_do) = (html.find(">Overdue<"), html.find(">To do<"));
    assert!(overdue.is_some() && overdue < to_do, "{html}");
}

#[test]
fn one_more_is_shown_and_not_counted() {
    assert_eq!([0, 5, 6, 7, 300].map(|count| left_out(count, 5)), [0, 0, 0, 2, 295]);
}

#[test]
fn an_event_on_a_phone_says_until_when_and_where() {
    let fakes = Fakes::default();
    fakes.event("a", "Budget call", "17:00", "18:00");
    fakes.event("b", "School run", "20:00", "20:30");
    fakes.event("c", "Late show", "22:30", "23:30");
    let when = When::timed(Zoned::utc(at("2026-12-11T17:00:00Z")), Zoned::utc(at("2026-12-12T00:00:00Z"))).expect("a span");
    let mut party = Event::new("d", "Party", when);
    party.place = "Hall, small door".into();
    fakes.events.execute(EventAction::Add { event: party }).expect("added");
    let events = fakes.shown(&[], NOW).events;
    let said = |id: &str| {
        let row = events.iter().find(|row| row.id == id).expect("on the day");
        (row.clock.as_str(), row.fact.as_deref())
    };
    assert_eq!(said("a"), ("5:00", Some("until 6")));
    assert_eq!(said("b"), ("8:00", None));
    assert_eq!(said("c"), ("10:30", None));
    assert_eq!(
        said("d"),
        ("5:00", Some("until 12 · Hall, small door")),
        "midnight is the end of this day"
    );
}

#[test]
fn a_to_do_waits_on_someone_by_name() {
    let fakes = Fakes::default();
    let mut todo = Todo::new("a", "Send the key", at(NOW));
    todo.status = todo::Status::Waiting;
    todo.waiting = Some(todo::Waiting {
        person: Person::named("Ana").expect("a name"),
        asked_on: day("2026-12-08"),
    });
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    assert_eq!(fakes.shown(&[], NOW).waiting[0].fact, "Ana · 3 days");
}

#[test]
fn finishing_stops_the_clock_that_ran_on_it_and_undo_puts_both_back() {
    let fakes = Fakes::default();
    fakes.todo("a", "Pay rent", "2026-12-11");
    let mut part = Todo::new("b", "Find the letter", at(NOW));
    part.parent = Some(TodoId("a".into()));
    fakes.todos.execute(TodoAction::Add { todo: part }).expect("added");
    // On the subtask, which goes along with its parent.
    fakes.clock("e1", For::Todo("b".into()));
    let (todos, log) = (fakes.todos.list(), fakes.timers.log());
    let Finish {
        said,
        next,
        action,
        stop,
        back,
        resume,
    } = fakes.finish("a").expect("finished");
    assert_eq!((said.as_str(), next), ("Completed: Pay rent", None));
    assert_eq!(stop, Some(TimerAction::Stop { at: at(NOW) }));
    fakes.todos.execute(action).expect("done");
    fakes.timers.execute(stop.expect("it ran")).expect("stopped");
    assert!(fakes.timers.log().running().is_none());
    for action in back {
        fakes.todos.execute(action).expect("put back");
    }
    fakes.timers.execute(resume.expect("it ran")).expect("runs on");
    assert_eq!((fakes.todos.list(), fakes.timers.log()), (todos, log));
}

#[test]
fn a_clock_on_something_else_runs_on() {
    let fakes = Fakes::default();
    fakes.todo("a", "Pay rent", "2026-12-11");
    fakes.todo("b", "Plan the set", "2026-12-11");
    fakes.clock("e1", For::Todo("b".into()));
    let other = fakes.finish("a").expect("finished");
    assert_eq!((other.stop, other.resume), (None, None));
}

#[test]
fn one_that_repeats_moves_on_and_its_clock_stops_too() {
    let fakes = Fakes::default();
    let mut todo = Todo::new("a", "Water the seedlings", at(NOW));
    todo.due = Some(day("2026-12-11"));
    todo.repeat = Some(Repeat::new("FREQ=WEEKLY", Anchor::Scheduled).expect("a rule"));
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    fakes.clock("e1", For::Todo("a".into()));
    let finished = fakes.finish("a").expect("finished");
    assert_eq!(finished.next.as_deref(), Some("Next one Dec 18"));
    assert!(finished.stop.is_some());
}

#[test]
fn what_is_gone_cannot_be_finished() {
    assert!(matches!(Fakes::default().finish("a"), Err(TodoError::NoSuchTodo { .. })));
}

#[test]
fn a_running_clock_is_named_and_the_circle_says_how_urgent() {
    let fakes = Fakes::default();
    let mut todo = Todo::new("a", "Plan the set", at(NOW));
    todo.due = Some(day("2026-12-11"));
    todo.priority = Priority::High;
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    let start = |id: &str, on: For| {
        fakes.clock(id, on);
        fakes.shown(&[], NOW)
    };
    let on_it = start("e1", For::Todo("a".into()));
    assert_eq!(on_it.running.map(|running| running.title).as_deref(), Some("Plan the set"));
    assert_eq!((on_it.queue[0].moving, on_it.queue[0].edge), (true, Edge::High));
    let on_nothing = start("e2", For::None);
    assert_eq!(on_nothing.running.map(|running| running.title).as_deref(), Some("Working"));
    let html = fakes.render(Loaded::Ready);
    assert!(
        html.contains("00:07:00") && html.contains("aria-label=\"Stop the timer\""),
        "{html}"
    );
}

#[test]
fn a_day_is_bare_until_there_is_one_thing_in_it() {
    let fakes = Fakes::default();
    assert!(fakes.shown(&[], NOW).is_bare());
    fakes.event("a", "Standup", "09:30", "09:45");
    assert!(!fakes.shown(&[], NOW).is_bare());
}
