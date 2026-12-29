//! What a tick on Today does, and what takes it back: pure, so the same
//! answer is a test. The rule of finishing is `todo`'s; here it meets the
//! clock. A to-do nobody works on any more keeps no clock running, and an
//! Undo puts back all of it: the subtasks that went along, and the clock.

use kit::format::date_short;
use time::{Date, Instant};
use timer::{Entry, EntryChange, For, TimerAction, TimerLog};
use todo::{TodoAction, TodoError, TodoId, TodoList};

/// Everything finishing one to-do means.
#[derive(Debug, Clone, PartialEq)]
pub struct Finish {
    /// "Completed: Pay rent"
    pub said: String,
    /// "Next one Jan 5", when it repeats and only moved on.
    pub next: Option<String>,
    pub action: TodoAction,
    /// Stops the clock, when it runs on something this finishes.
    pub stop: Option<TimerAction>,
    /// Puts back every to-do this changes, as it was.
    pub back: Vec<TodoAction>,
    /// Lets the stopped clock run on as if nothing had happened. The timer
    /// refuses it once another one runs, and then the other one stays.
    pub resume: Option<TimerAction>,
}

/// What finishing `id` does to these to-dos and this clock.
///
/// # Errors
///
/// Why `todo` refuses it: it is gone, or finished already.
pub fn finish(todos: &TodoList, log: &TimerLog, id: &TodoId, now: Instant, today: Date) -> Result<Finish, TodoError> {
    let before = todos.get(id).ok_or_else(|| TodoError::NoSuchTodo { id: id.clone() })?;
    let action = TodoAction::Complete {
        id: id.clone(),
        on: today,
    };
    let after = todos.apply(&action)?;
    let clock = log.running().filter(|entry| is_ended(entry, todos, &after));
    Ok(Finish {
        said: format!("Completed: {}", before.title),
        next: after
            .get(id)
            .filter(|todo| todo.is_open())
            .and_then(|todo| todo.occurrence_date())
            .map(|day| format!("Next one {}", date_short(day))),
        stop: clock.as_ref().map(|entry| TimerAction::Stop { at: now.max(entry.start) }),
        resume: clock.map(|entry| TimerAction::Edit {
            id: entry.id,
            change: EntryChange {
                end: Some(None),
                ..EntryChange::default()
            },
        }),
        back: todos
            .iter()
            .filter(|todo| after.get(&todo.id) != Some(*todo))
            .map(|todo| TodoAction::Replace { todo: todo.clone() })
            .collect(),
        action,
    })
}

/// Whether what `entry` times was open and is finished now, or has moved on
/// to its next date.
fn is_ended(entry: &Entry, before: &TodoList, after: &TodoList) -> bool {
    let For::Todo(id) = &entry.on else { return false };
    let id = TodoId(id.clone());
    match (before.get(&id), after.get(&id)) {
        (Some(was), Some(is)) => was.is_open() && (!is.is_open() || is.completed != was.completed),
        _ => false,
    }
}
