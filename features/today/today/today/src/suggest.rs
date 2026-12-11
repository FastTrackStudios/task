//! The one thing most worth doing now.
//!
//! One suggestion, never a list: a second card is a dashboard. [`suggest`]
//! walks a fixed order and stops at the first that applies:
//!
//! 1. **A to-do placed in the calendar for now** that isn't being done:
//!    start it.
//! 2. **Work in hand**: time has been tracked on it, it is still open, and
//!    no clock runs on it now: pick up where you left off.
//! 3. **Overdue**: the oldest late to-do.
//! 4. **Captures to process**: drain the inbox.
//! 5. **Due today**.
//!
//! What is running now needs no suggestion. "Not now" sets a suggestion aside
//! (by [`Suggestion::key`]) and the next one shows; hiding it for the day on
//! this device is the screen's. Pure, so every client suggests the same thing
//! at the same minute.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use time::{Date, Instant};
use timer::{For, TimerLog};
use todo::{Status, Todo, TodoList};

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
                format!("Overdue · since {}", todo.occurrence_date().map(short).unwrap_or_default()),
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

/// Every suggestion that applies, in the order they would be offered.
pub fn candidates<'a>(todos: &'a TodoList, timers: &TimerLog, to_process: usize, today: Date, now: Instant) -> Vec<Suggestion<'a>> {
    let open: Vec<&Todo> = todos
        .iter()
        .filter(|todo| todo.is_open() && todo.status != Status::Waiting)
        .collect();
    let on = |todo: &Todo| For::Todo(todo.id.0.clone());
    let being_timed = |todo: &Todo| timers.in_progress(&on(todo));
    let had_time = |todo: &Todo| timers.iter().any(|entry| entry.on == on(todo));
    let mut out = Vec::new();
    // `todos.iter()` is in id order, and each pick below keeps it.
    out.extend(
        open.iter()
            .copied()
            .filter(|todo| !being_timed(todo) && todo.placed.as_ref().is_some_and(|placed| placed.interval().contains(now)))
            .map(Suggestion::StartPlanned),
    );
    out.extend(
        open.iter()
            .copied()
            .filter(|todo| !being_timed(todo) && had_time(todo))
            .map(Suggestion::Continue),
    );
    let mut late: Vec<&Todo> = open
        .iter()
        .copied()
        .filter(|todo| todo.occurrence_date().is_some_and(|due| due < today))
        .collect();
    late.sort_by(|a, b| a.occurrence_date().cmp(&b.occurrence_date()).then_with(|| a.id.cmp(&b.id)));
    out.extend(late.into_iter().map(Suggestion::Overdue));
    if to_process > 0 {
        out.push(Suggestion::Process(to_process));
    }
    out.extend(
        open.iter()
            .copied()
            .filter(|todo| todo.occurrence_date() == Some(today) && !being_timed(todo))
            .map(Suggestion::DueToday),
    );
    out
}

/// The first suggestion not set aside (`declined` are [`Suggestion::key`]s).
pub fn suggest<'a>(
    todos: &'a TodoList,
    timers: &TimerLog,
    to_process: usize,
    today: Date,
    now: Instant,
    declined: &[String],
) -> Option<Suggestion<'a>> {
    candidates(todos, timers, to_process, today, now)
        .into_iter()
        .find(|suggestion| !declined.contains(&suggestion.key()))
}
