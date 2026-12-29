//! The sections of the to-do list: Today, Waiting, Upcoming, Anytime, Done.

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use project::ProjectId;
use time::Date;
use timer::TimerLog;
use todo::{Status, Todo, TodoList};

use crate::{is_moving, is_today_work, name_of, sort_queue, waiting};

/// The heading of a project whose name this device has not heard yet.
const UNNAMED: &str = "Unnamed project";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// Overdue, due today, and being done now.
    Today,
    /// Waiting on someone: nothing to do about it now, whatever its date.
    Waiting,
    /// Dated, later.
    Upcoming,
    /// No date.
    Anytime,
    /// Finished (collapsed on screen).
    Done,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Section::Today => "Today",
            Section::Waiting => "Waiting",
            Section::Upcoming => "Upcoming",
            Section::Anytime => "Anytime",
            Section::Done => "Done",
        }
    }
}

/// Which section a to-do is in. Overdue work is Today's, never folded under
/// "no date"; work being done now is Today's whatever its date. What is in
/// Today here is exactly the due queue ([`crate::queue`]).
pub fn classify(todo: &Todo, moving: bool, today: Date) -> Section {
    if !todo.is_open() {
        Section::Done
    } else if todo.status == Status::Waiting {
        Section::Waiting
    } else if is_today_work(todo, moving, today) {
        Section::Today
    } else if todo.due.is_some() {
        Section::Upcoming
    } else {
        Section::Anytime
    }
}

/// Within a section other than Today (which has the due queue's order,
/// [`sort_queue`]) and Waiting (the longest wait first): dated before undated, the oldest date first, work in
/// hand before idle, then priority, then title ignoring case, then id.
pub fn sort_bucket(bucket: &mut [&Todo], timers: &TimerLog) {
    bucket.sort_by(|a, b| {
        a.due
            .is_none()
            .cmp(&b.due.is_none())
            .then_with(|| a.due.cmp(&b.due))
            .then_with(|| (!is_moving(a, timers)).cmp(&!is_moving(b, timers)))
            .then_with(|| a.priority.rank().cmp(&b.priority.rank()))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// The list as sections.
#[derive(Debug, Clone, PartialEq)]
pub struct Sections<'a> {
    /// The due queue, in its order.
    pub today: Vec<&'a Todo>,
    /// The longest wait first.
    pub waiting: Vec<&'a Todo>,
    pub upcoming: Vec<&'a Todo>,
    /// By project name (ignoring case), the unfiled last.
    pub anytime: Vec<(Option<String>, Vec<&'a Todo>)>,
    pub done: Vec<&'a Todo>,
}

/// Split `todos` into sections on `today`. `names` are the projects' names.
pub fn sections<'a>(todos: &'a TodoList, timers: &TimerLog, today: Date, names: &[(ProjectId, String)]) -> Sections<'a> {
    let mut out = Sections {
        today: Vec::new(),
        waiting: waiting(todos, today).into_iter().map(|(todo, _)| todo).collect(),
        upcoming: Vec::new(),
        anytime: Vec::new(),
        done: Vec::new(),
    };
    let mut anytime: Vec<&Todo> = Vec::new();
    for todo in todos.iter() {
        match classify(todo, is_moving(todo, timers), today) {
            Section::Today => out.today.push(todo),
            Section::Waiting => {}
            Section::Upcoming => out.upcoming.push(todo),
            Section::Anytime => anytime.push(todo),
            Section::Done => out.done.push(todo),
        }
    }
    sort_queue(&mut out.today, todos, timers);
    for bucket in [&mut out.upcoming, &mut out.done] {
        sort_bucket(bucket, timers);
    }
    sort_bucket(&mut anytime, timers);
    out.anytime = by_project(&anytime, names);
    out
}

fn by_project<'a>(todos: &[&'a Todo], names: &[(ProjectId, String)]) -> Vec<(Option<String>, Vec<&'a Todo>)> {
    let mut named: BTreeMap<String, (String, Vec<&Todo>)> = BTreeMap::new();
    let mut loose = Vec::new();
    for todo in todos {
        match todo.project.as_ref().map(|id| name_of(names, id).unwrap_or(UNNAMED).to_string()) {
            Some(name) => named.entry(name.to_lowercase()).or_insert_with(|| (name, Vec::new())).1.push(*todo),
            None => loose.push(*todo),
        }
    }
    let mut out: Vec<(Option<String>, Vec<&Todo>)> = named.into_values().map(|(name, items)| (Some(name), items)).collect();
    if !loose.is_empty() {
        out.push((None, loose));
    }
    out
}
