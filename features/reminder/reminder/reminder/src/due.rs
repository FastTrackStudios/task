//! What is due, as a pure function: the captures, the events and placed
//! to-dos about to start, the timer, and the time go in; the reminders that
//! should exist come out. It does not look at what was raised before: raising
//! is idempotent (`ReminderAction::Raise`), so the clock may ask as often as
//! it likes. What a person dismissed is [`crate::standing`]'s to leave out.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use capture::{Capture, CaptureId, CaptureList};
use event::{EventId, Shown};
use time::{Date, DateTime, Duration, Instant, TimeOfDay, When, Zone, Zones};
use timer::{Entry, For, TimerLog};
use todo::{Todo, TodoId, TodoList};

use crate::{About, Reminder, ReminderId, standing::LONG_PAST};

/// How soon, and how long after, things are reminded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// An event or a placed to-do is raised this long before it starts.
    pub event_lead: Duration,
    /// An event whose start is up to this long gone is still raised, for a
    /// peer that was down when it began. Older ones are not: a reminder for
    /// last week's meeting is noise. Over a day counts as a day.
    pub event_grace: Duration,
    /// A timer running this long is raised, and again at every multiple.
    pub timer_limit: Duration,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            event_lead: Duration::minutes(10),
            event_grace: Duration::minutes(15),
            timer_limit: Duration::hours(8),
        }
    }
}

/// What the clock looks at.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub now: Instant,
    /// The day it is for the owner, and when it began.
    pub today: Date,
    pub today_start: Instant,
    pub captures: &'a CaptureList,
    pub todos: &'a TodoList,
    /// The calendar laid out over [`crate::window`]; what is outside it is
    /// ignored.
    pub upcoming: &'a [Shown],
    pub timers: &'a TimerLog,
}

/// The day it is at `now` for a person in `zone`, and when that day began.
/// None for a zone `zones` doesn't know.
pub fn day_of(now: Instant, zone: &Zone, zones: &impl Zones) -> Option<(Date, Instant)> {
    let today = zones.zoned(zone, now)?.date();
    let began = zones.at_local(zone, DateTime::new(today, TimeOfDay::MIDNIGHT));
    Some((today, began.map_or(now, |midnight| midnight.instant)))
}

/// How much of a capture's words a reminder shows.
const WORDS: usize = 140;

/// What a timer nothing names is called.
pub(crate) const UNNAMED_TIMER: &str = "A timer is still running";

pub(crate) fn capture_id(capture: &CaptureId, day: Date) -> ReminderId {
    ReminderId(format!("capture:{capture}:{day}"))
}

fn event_id(event: &EventId, starts: Instant) -> ReminderId {
    ReminderId(format!("event:{event}:{}", starts.0))
}

fn todo_id(todo: &TodoId, starts: Instant) -> ReminderId {
    ReminderId(format!("todo:{todo}:{}", starts.0))
}

/// When a meeting starts, if it is one a person is reminded of: it has a
/// time, and it was not removed on the outside calendar.
pub(crate) fn meeting_start(shown: &Shown) -> Option<Instant> {
    match &shown.event.when {
        When::Timed { start, .. } if shown.event.tombstone.is_none() => Some(start.instant),
        _ => None,
    }
}

/// When a to-do starts, if it is one a person is reminded of: it has a slot
/// in the calendar, and it is not finished.
pub(crate) fn todo_start(todo: &Todo) -> Option<Instant> {
    todo.placed.as_ref().filter(|_| todo.is_open()).map(|placed| placed.start.instant)
}

/// The reminders that should exist now, whoever may have dismissed one.
pub fn due(inputs: &Inputs<'_>, rules: &Rules) -> Vec<Reminder> {
    // Never raised once another peer would call it long past.
    let from = inputs.now.plus(Duration(-rules.event_grace.min(LONG_PAST).0));
    let to = inputs.now.plus(rules.event_lead);
    let is_near = |starts: &Instant| (from..=to).contains(starts);

    let captures = inputs.captures.iter().filter_map(|capture| capture_due(capture, inputs));
    let meetings = inputs.upcoming.iter().filter_map(|shown| {
        let starts = meeting_start(shown).filter(is_near)?;
        Some(Reminder {
            id: event_id(&shown.id, starts),
            about: About::Event {
                event: shown.id.0.clone(),
                starts,
            },
            title: shown.event.title.clone(),
            due: starts,
            raised: inputs.now,
            seen: None,
        })
    });
    let todos = inputs.todos.iter().filter_map(|todo| {
        let starts = todo_start(todo).filter(is_near)?;
        Some(Reminder {
            id: todo_id(&todo.id, starts),
            about: About::Todo {
                todo: todo.id.0.clone(),
                starts,
            },
            title: todo.title.clone(),
            due: starts,
            raised: inputs.now,
            seen: None,
        })
    });
    captures.chain(meetings).chain(todos).chain(timer_due(inputs, rules)).collect()
}

/// A capture put off until a day that has come, and not processed yet.
fn capture_due(capture: &Capture, inputs: &Inputs<'_>) -> Option<Reminder> {
    let day = capture.resurface_on.filter(|_| capture.in_review_queue(inputs.today))?;
    Some(Reminder {
        id: capture_id(&capture.id, day),
        about: About::Capture {
            capture: capture.id.0.clone(),
        },
        title: first_line(&capture.words),
        due: inputs.today_start,
        raised: inputs.now,
        seen: None,
    })
}

fn first_line(words: &str) -> String {
    words.lines().next().unwrap_or_default().chars().take(WORDS).collect()
}

/// The running timer, once it has run for the limit, and again at every
/// multiple of it.
fn timer_due(inputs: &Inputs<'_>, rules: &Rules) -> Option<Reminder> {
    let limit = rules.timer_limit.as_seconds();
    let running = inputs.timers.running().filter(|_| limit > 0)?;
    let times = running.length(inputs.now).as_seconds() / limit;
    // Named by the moment it is due, as a meeting's is by its start: dismissed
    // at one limit, or before the timer's start was corrected, it says nothing
    // about another moment.
    let due = running.start.plus(Duration(limit * times));
    (times >= 1).then(|| Reminder {
        id: ReminderId(format!("timer:{}:{}", running.id.0, due.0)),
        about: About::Timer {
            entry: running.id.0.clone(),
        },
        title: timer_title(&running, inputs.todos),
        due,
        raised: inputs.now,
        seen: None,
    })
}

/// What the timer is running on: its own words, else the to-do it is for.
fn timer_title(entry: &Entry, todos: &TodoList) -> String {
    let words = entry.description.trim();
    if !words.is_empty() {
        return words.to_string();
    }
    let todo = match &entry.on {
        For::Todo(id) => todos.get(&TodoId(id.clone())),
        _ => None,
    };
    todo.map_or_else(|| UNNAMED_TIMER.to_string(), |todo| todo.title.clone())
}
