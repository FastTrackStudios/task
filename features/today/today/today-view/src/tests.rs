//! Today rendered against the fakes, and what it draws worked out at one
//! moment.

use std::sync::Arc;

use capture::{Capture, CaptureAction, Captures as _, Source};
use capture_fake::MemoryCaptures;
use event::{Color, Event, EventAction, Events as _};
use event_fake::MemoryEvents;
use kit::{Device, Environment, KitProvider, check::Edge, loaded::LoadedNow};
use people::Creator;
use time::{FixedZones, When, Zone, Zoned};
use timer::Timers as _;
use timer_fake::MemoryTimers;
use todo::{Priority, Todo, Todos as _};
use todo_fake::MemoryTodos;

use super::{shown::late_words, *};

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
fn captures_are_said_once() {
    let fakes = Fakes::default();
    let capture = Capture::new("c1", "Ring Ana back", Source::Ui, at(NOW), Creator::nobody());
    fakes.captures.execute(CaptureAction::Add { capture }).expect("added");
    let alone = fakes.shown(&[], NOW);
    assert_eq!(alone.suggested.as_ref().map(|card| card.step.clone()), Some(Step::Process));
    assert_eq!(alone.to_process(), None, "the card says it");
    let aside = fakes.shown(&["process".to_string()], NOW);
    assert_eq!(aside.to_process(), Some(1));
}

#[test]
fn a_running_clock_is_named_and_the_circle_says_how_urgent() {
    let fakes = Fakes::default();
    let mut todo = Todo::new("a", "Plan the set", at(NOW));
    todo.due = Some(day("2026-12-11"));
    todo.priority = Priority::High;
    fakes.todos.execute(TodoAction::Add { todo }).expect("added");
    let start = |id: &str, on: For| {
        let action = TimerAction::Switch {
            id: EntryId(id.into()),
            at: at("2026-12-11T17:00:00Z"),
            description: String::new(),
            on,
        };
        fakes.timers.execute(action).expect("started");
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
