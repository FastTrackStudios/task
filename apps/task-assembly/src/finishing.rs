//! Finishing a to-do stops the clock that runs on it.
//!
//! Every front end (the app, the command line, MCP, the importer) finishes a
//! to-do through the one `execute` of the to-dos built here, so the rule
//! stands in front of that one and nowhere else: [`StopsClock`] is the
//! to-dos and, after an action that finished some of them, tells the timer
//! ([`TimerAction::Finish`]). A subtask finished with its parent, a repeating
//! to-do that rolled on to its next date and one that was deleted are
//! finished too. The timer keeps the moment, which is what ends the clock of
//! a device that was offline. Opening the to-do again starts nothing.
//!
//! A to-do that is deleted leaves its project on the time spent on it: the
//! report can't ask the to-do any more.

use architect::Subscription;
use time::Instant;
use timer::{EntryChange, For, TimerAction, Timers, TimersRef};
use todo::{Todo, TodoAction, TodoError, TodoId, TodoList, Todos};

/// To-dos whose clocks stop when they are finished.
pub(crate) struct StopsClock<T> {
    pub todos: T,
    pub timers: TimersRef,
    /// The time now, when a to-do is finished: the action only says the day.
    pub now: fn() -> Instant,
}

impl<T: Todos> Todos for StopsClock<T> {
    fn execute(&self, action: TodoAction) -> Result<(), TodoError> {
        if finishes_nothing(&action) {
            return self.todos.execute(action);
        }
        let before = self.todos.list();
        self.todos.execute(action)?;
        let after = self.todos.list();
        let at = (self.now)();
        for id in finished(&before, &after) {
            // Only refused when it names nothing, and this names a to-do.
            let _ = self.timers.execute(TimerAction::Finish { on: For::Todo(id.0), at });
        }
        for gone in before.iter().filter(|was| after.get(&was.id).is_none()) {
            self.keep_project(gone);
        }
        Ok(())
    }

    fn get(&self, id: TodoId) -> Option<Todo> {
        self.todos.get(id)
    }

    fn list(&self) -> TodoList {
        self.todos.list()
    }

    fn changes(&self) -> Subscription<TodoList> {
        self.todos.changes()
    }
}

impl<T> StopsClock<T> {
    /// Say on the time spent on a to-do that is gone which project it was in.
    fn keep_project(&self, gone: &Todo) {
        let Some(project) = &gone.project else { return };
        let on = For::Todo(gone.id.0.clone());
        let log = self.timers.log();
        for entry in log.iter().filter(|entry| entry.on == on) {
            let change = EntryChange {
                project: Some(project.0.clone()),
                ..EntryChange::default()
            };
            let id = entry.id.clone();
            // Refused when the entry is gone too, and then there is nothing to say.
            let _ = self.timers.execute(TimerAction::Edit { id, change });
        }
    }
}

/// Whether `action` can't have finished anything, so the list needn't be
/// read before and after it. One not named here is looked at.
fn finishes_nothing(action: &TodoAction) -> bool {
    match action {
        // A finished subtask can be the last its parent waited for.
        TodoAction::Add { todo } => todo.is_open() || todo.parent.is_none(),
        TodoAction::SetTitle { .. }
        | TodoAction::SetNotes { .. }
        | TodoAction::SetPriority { .. }
        | TodoAction::SetDue { .. }
        | TodoAction::SetScheduled { .. }
        | TodoAction::Place { .. }
        | TodoAction::SetEstimate { .. }
        | TodoAction::SetTag { .. }
        | TodoAction::SetContext { .. }
        | TodoAction::SetProject { .. }
        | TodoAction::SetLink { .. }
        | TodoAction::SetRepeat { .. }
        | TodoAction::WaitOn { .. }
        | TodoAction::StopWaiting { .. }
        | TodoAction::Reopen { .. } => true,
        _ => false,
    }
}

/// The to-dos that were finished between `before` and `after`, or are gone.
fn finished(before: &TodoList, after: &TodoList) -> Vec<TodoId> {
    before
        .iter()
        .filter(|was| after.get(&was.id).is_none_or(|now| finished_since(was, now)))
        .map(|was| was.id.clone())
        .collect()
}

/// Whether a to-do that `was` like this and is `now` like that was done or
/// cancelled, or done for one more of its dates.
fn finished_since(was: &Todo, now: &Todo) -> bool {
    (was.is_open() && !now.is_open()) || now.completed.len() > was.completed.len()
}
