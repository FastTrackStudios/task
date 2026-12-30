//! The one thing most worth doing now.
//!
//! One suggestion, never a list: a second card is a dashboard. [`suggest`]
//! walks a fixed order and stops at the first that applies:
//!
//! 1. **A to-do placed in the calendar for now** that isn't being done:
//!    start it.
//! 2. **Work in hand**: time has been tracked on it, it is still open, and
//!    no clock runs on it now: pick up where you left off, the last first. For
//!    a to-do that repeats only the time since it was last done counts: last
//!    week's round is finished.
//! 3. **Overdue**: the oldest late to-do. Late is past its deadline; a day it
//!    was only planned for does not make it late.
//! 4. **Captures to process**: drain the inbox.
//! 5. **Due today**.
//!
//! What is running now needs no suggestion. A to-do is offered once, for the
//! first of these that applies. "Not now" sets a suggestion aside (by
//! [`Suggestion::key`]) and the next one shows; hiding it for the day on this
//! device is the screen's. Pure, so every client suggests the same thing at
//! the same minute.

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use time::{Date, Instant, Zones};
use timer::{For, TimerLog};
use todo::{Status, Todo, TodoList};

use crate::{Clock, is_moving};

#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion<'a> {
    /// A to-do placed for now.
    StartPlanned(&'a Todo),
    /// Work started and not finished, with no clock running on it now.
    Continue(&'a Todo),
    Overdue(&'a Todo),
    /// This many captures to process.
    Process(usize),
    DueToday(&'a Todo),
}

/// What a suggestion says on its card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub eyebrow: String,
    pub title: String,
    pub detail: String,
    /// The eyebrow and detail on one line.
    pub why: String,
    /// The one pill action: Start, Process, Done.
    pub action: &'static str,
}

impl Suggestion<'_> {
    /// What "Not now" sets aside.
    pub fn key(&self) -> String {
        match self {
            Suggestion::StartPlanned(todo) => format!("planned:{}", todo.id),
            Suggestion::Continue(todo) => format!("continue:{}", todo.id),
            Suggestion::Overdue(todo) => format!("overdue:{}", todo.id),
            Suggestion::Process(_) => "process".to_string(),
            Suggestion::DueToday(todo) => format!("today:{}", todo.id),
        }
    }

    pub fn todo(&self) -> Option<&Todo> {
        match self {
            Suggestion::StartPlanned(todo) | Suggestion::Continue(todo) | Suggestion::Overdue(todo) | Suggestion::DueToday(todo) => {
                Some(todo)
            }
            Suggestion::Process(_) => None,
        }
    }

    pub fn card(&self) -> Card {
        let (eyebrow, title, detail, action) = match self {
            Suggestion::StartPlanned(todo) => ("Planned for now".to_string(), todo.title.clone(), String::new(), "Start"),
            Suggestion::Continue(todo) => (
                "In progress".to_string(),
                todo.title.clone(),
                "Pick up where you left off".to_string(),
                "Done",
            ),
            Suggestion::Overdue(todo) => (
                format!("Overdue · since {}", todo.due.map(short).unwrap_or_default()),
                todo.title.clone(),
                "The oldest late to-do".to_string(),
                "Done",
            ),
            Suggestion::Process(count) => (
                "Inbox".to_string(),
                if *count == 1 {
                    "Process 1 capture".to_string()
                } else {
                    format!("Process {count} captures")
                },
                "Decide what each one is".to_string(),
                "Process",
            ),
            Suggestion::DueToday(todo) => ("Due today".to_string(), todo.title.clone(), String::new(), "Done"),
        };
        let why = if detail.is_empty() {
            eyebrow.clone()
        } else {
            format!("{eyebrow} · {detail}")
        };
        Card {
            eyebrow,
            title,
            detail,
            why,
            action,
        }
    }
}

/// `Sep 24`.
fn short(date: Date) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {}", MONTHS[usize::from(date.month() - 1)], date.day())
}

/// Every suggestion that applies, in the order they would be offered, a to-do
/// once.
pub fn candidates<'a, Z: Zones>(todos: &'a TodoList, timers: &TimerLog, to_process: usize, clock: &Clock<'_, Z>) -> Vec<Suggestion<'a>> {
    // In id order, and each pick below keeps it where nothing else decides.
    let idle: Vec<&Todo> = todos
        .iter()
        .filter(|todo| todo.is_open() && todo.status != Status::Waiting && !is_moving(todo, timers))
        .collect();
    let (planned, rest): (Vec<&Todo>, Vec<&Todo>) = idle
        .into_iter()
        .partition(|todo| todo.placed.as_ref().is_some_and(|placed| placed.interval().contains(clock.now)));
    let (in_hand, rest) = split_in_hand(rest, timers, clock);
    let mut late: Vec<&Todo> = rest
        .iter()
        .copied()
        .filter(|todo| todo.due.is_some_and(|due| due < clock.today))
        .collect();
    late.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.id.cmp(&b.id)));
    let due_today = rest.into_iter().filter(|todo| todo.due == Some(clock.today));

    let mut out: Vec<Suggestion<'a>> = planned.into_iter().map(Suggestion::StartPlanned).collect();
    out.extend(in_hand.into_iter().map(Suggestion::Continue));
    out.extend(late.into_iter().map(Suggestion::Overdue));
    if to_process > 0 {
        out.push(Suggestion::Process(to_process));
    }
    out.extend(due_today.map(Suggestion::DueToday));
    out
}

/// The to-dos that were worked on and not finished since, the last worked on
/// first, and the others.
fn split_in_hand<'a, Z: Zones>(todos: Vec<&'a Todo>, timers: &TimerLog, clock: &Clock<'_, Z>) -> (Vec<&'a Todo>, Vec<&'a Todo>) {
    let worked_on = last_worked_on(timers);
    let since_done = |todo: &Todo| {
        let at = *worked_on.get(todo.id.0.as_str())?;
        let done = todo.completed_on.filter(|_| todo.repeat.is_some());
        let is_since = done.is_none_or(|done| clock.day_of(at).is_none_or(|day| day > done));
        is_since.then_some(at)
    };
    let (mut in_hand, rest): (Vec<&Todo>, Vec<&Todo>) = todos.into_iter().partition(|todo| since_done(todo).is_some());
    in_hand.sort_by_key(|todo| core::cmp::Reverse(since_done(todo)));
    (in_hand, rest)
}

/// When a clock was last started on each to-do, by its id.
fn last_worked_on(timers: &TimerLog) -> BTreeMap<&str, Instant> {
    let mut last: BTreeMap<&str, Instant> = BTreeMap::new();
    for entry in timers.iter() {
        if let For::Todo(id) = &entry.on {
            let at = last.entry(id.as_str()).or_insert(entry.start);
            *at = entry.start.max(*at);
        }
    }
    last
}

/// The first suggestion not set aside (`declined` are [`Suggestion::key`]s).
pub fn suggest<'a, Z: Zones>(
    todos: &'a TodoList,
    timers: &TimerLog,
    to_process: usize,
    clock: &Clock<'_, Z>,
    declined: &[String],
) -> Option<Suggestion<'a>> {
    candidates(todos, timers, to_process, clock)
        .into_iter()
        .find(|suggestion| !declined.contains(&suggestion.key()))
}
