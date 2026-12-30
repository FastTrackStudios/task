//! Today, once.
//!
//! Every surface that says what's on today (the Today screen, the tab badge,
//! the brief, the watch) asks this crate, so a count and the list under it
//! cannot disagree. Everything here is derived from the stores on the
//! device, never stored.
//!
//! - **The rule** (`todo.today.rule`): a to-do is Today's work when it is
//!   being done now (a timer runs on it) or due on or before today; the queue
//!   is the open ones. A to-do waiting on someone is not work to do: it
//!   shows in [`Today::waiting`] with how long, not in the queue.
//!   `scheduled` is a soft plan and never makes a to-do due.
//! - **The order** (`todo.today.order`): work in hand first; then work in
//!   the project of what is being timed; then everything else due. Within a
//!   rank the oldest due first (so overdue leads), then priority, then
//!   title ignoring case, then id, so equal rows never swap between
//!   surfaces. (Old Task's "focus" rank belonged to modes, which are left
//!   behind.)
//! - **The badge** (`today.badge`): the captures due for processing. The tab
//!   badge, the count on Today and the length of the deck are this one
//!   number.
//! - **The sections** of the to-do list: Today (the queue, in its order),
//!   Waiting, Upcoming, Anytime (by project, the unfiled last), Done.
//! - **The suggestion** (`todo.suggested`): one thing, never a list, the
//!   first that applies: a to-do placed in the calendar for now, work in
//!   hand, the oldest overdue, captures to process, due today. What is
//!   running is not suggested; "Not now" sets one aside by its key.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod sections;
mod suggest;

use alloc::{string::String, vec::Vec};
use core::cmp::Ordering;

use capture::CaptureList;
use event::{Calendar, Shown, Window};
use project::ProjectId;
use time::{Date, DateTime, Instant, Interval, TimeOfDay, Zone, Zones};
use timer::{Entry, For, TimerLog};
use todo::{Status, Todo, TodoList};

pub use sections::{Section, Sections, classify, sections, sort_bucket};
pub use suggest::{Card, Suggestion, candidates, suggest};

/// Whether a timer is running on `todo`: it is being worked on now.
pub fn is_moving(todo: &Todo, timers: &TimerLog) -> bool {
    timers.in_progress(&For::Todo(todo.id.0.clone()))
}

/// Today's work, open or not: being done now, or due on or before `today`.
pub fn is_today_work(todo: &Todo, moving: bool, today: Date) -> bool {
    moving || todo.is_due_by(today)
}

/// Due now: open, not waiting on someone, and Today's work.
pub fn is_due_now(todo: &Todo, moving: bool, today: Date) -> bool {
    todo.is_open() && todo.status != Status::Waiting && is_today_work(todo, moving, today)
}

/// The project of what is being timed: a project entry's own, or the project
/// of the to-do it is for.
fn timed_project(todos: &TodoList, timers: &TimerLog) -> Option<ProjectId> {
    match timers.running()?.on {
        For::Project(id) => Some(ProjectId(id)),
        For::Todo(id) => todos.get(&todo::TodoId(id)).and_then(|todo| todo.project.clone()),
        For::Event(_) | For::None => None,
    }
}

fn rank(todo: &Todo, moving: bool, timed: Option<&ProjectId>) -> u8 {
    if moving {
        0
    } else if timed.is_some() && todo.project.as_ref() == timed {
        1
    } else {
        2
    }
}

fn order(a: (&Todo, u8), b: (&Todo, u8)) -> Ordering {
    let (a, rank_a) = a;
    let (b, rank_b) = b;
    rank_a
        .cmp(&rank_b)
        // Undated (work in hand) after dated within a rank, then the oldest due.
        .then_with(|| a.due.is_none().cmp(&b.due.is_none()))
        .then_with(|| a.due.cmp(&b.due))
        .then_with(|| a.priority.rank().cmp(&b.priority.rank()))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

/// The due queue on `today`: [`is_due_now`], in the order above.
pub fn queue<'a>(todos: &'a TodoList, timers: &TimerLog, today: Date) -> Vec<&'a Todo> {
    let mut queue: Vec<&Todo> = todos
        .iter()
        .filter(|todo| is_due_now(todo, is_moving(todo, timers), today))
        .collect();
    sort_queue(&mut queue, todos, timers);
    queue
}

/// Put some to-dos in the due queue's order. `todos` is the whole list: it
/// says which project is being timed, also when the to-do the clock runs on is
/// not among them.
pub fn sort_queue(items: &mut [&Todo], todos: &TodoList, timers: &TimerLog) {
    let timed = timed_project(todos, timers);
    let mut ranked: Vec<(&Todo, u8)> = items
        .iter()
        .map(|todo| (*todo, rank(todo, is_moving(todo, timers), timed.as_ref())))
        .collect();
    ranked.sort_by(|a, b| order(*a, *b));
    for (place, (todo, _)) in items.iter_mut().zip(ranked) {
        *place = todo;
    }
}

/// How many of a queue are late: due before `today`.
pub fn overdue_count(queue: &[&Todo], today: Date) -> usize {
    queue.iter().filter(|todo| todo.due.is_some_and(|due| due < today)).count()
}

/// To-dos waiting on someone, with the days I've waited, the longest first.
pub fn waiting(todos: &TodoList, today: Date) -> Vec<(&Todo, i64)> {
    let mut out: Vec<(&Todo, i64)> = todos
        .iter()
        .filter(|todo| todo.status == Status::Waiting)
        .map(|todo| (todo, todo.waiting.as_ref().map_or(0, |waiting| waiting.days(today))))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
    out
}

/// To-dos given a place in time that overlaps `window`, earliest first
/// (`todo.placed-in-time`): what the calendar draws beside its events.
pub fn placed_in<'a>(todos: &'a TodoList, window: &Interval) -> Vec<&'a Todo> {
    let mut out: Vec<&Todo> = todos
        .iter()
        .filter(|todo| todo.is_open() && todo.placed.as_ref().is_some_and(|placed| placed.interval().overlaps(window)))
        .collect();
    out.sort_by(|a, b| {
        let start = |todo: &Todo| todo.placed.as_ref().map(|placed| placed.start.instant);
        start(a).cmp(&start(b)).then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// What Today shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Today<'a> {
    /// The captures due for processing: the badge, the count, the deck.
    pub badge: usize,
    pub queue: Vec<&'a Todo>,
    pub overdue: usize,
    pub waiting: Vec<(&'a Todo, i64)>,
    /// The timer running now.
    pub running: Option<Entry>,
    /// Events and series meetings today, laid out.
    pub events: Vec<Shown>,
}

/// Where and when: the day, the clock and the zone it is read in.
pub struct Clock<'a, Z: Zones> {
    pub today: Date,
    pub now: Instant,
    pub zone: Zone,
    pub zones: &'a Z,
}

impl<Z: Zones> Clock<'_, Z> {
    /// The day `at` falls on here.
    pub(crate) fn day_of(&self, at: Instant) -> Option<Date> {
        self.zones.zoned(&self.zone, at).map(|zoned| zoned.date())
    }
}

/// The window of one local day.
pub fn day_window(day: Date, zone: &Zone, zones: &impl Zones) -> Window {
    let start = |day: Date| {
        zones
            .at_local(zone, DateTime::new(day, TimeOfDay::MIDNIGHT))
            .map(|zoned| zoned.instant)
    };
    let from = start(day).unwrap_or(Instant(day.days_since_epoch() * 86_400));
    let to = day.plus_days(1).and_then(start).unwrap_or(Instant(from.0 + 86_400));
    Window::new(from, to, zone.clone())
}

/// Today as one value, from the stores.
pub fn today<'a, Z: Zones>(
    todos: &'a TodoList,
    captures: &CaptureList,
    timers: &TimerLog,
    calendar: &Calendar,
    clock: &Clock<'_, Z>,
) -> Today<'a> {
    let queue = queue(todos, timers, clock.today);
    Today {
        badge: captures.due_queue(clock.today).len(),
        overdue: overdue_count(&queue, clock.today),
        waiting: waiting(todos, clock.today),
        running: timers.running(),
        events: calendar.range(clock.zones, &day_window(clock.today, &clock.zone, clock.zones), &[]),
        queue,
    }
}

/// A project's name for a list heading, when it has one.
pub(crate) fn name_of<'a>(names: &'a [(ProjectId, String)], id: &ProjectId) -> Option<&'a str> {
    names.iter().find(|(known, _)| known == id).map(|(_, name)| name.as_str())
}

#[cfg(test)]
mod tests;
