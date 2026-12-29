//! The list of to-dos, the action on it, and the rule for each action.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};

use link::Link;
use people::Person;
use project::ProjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Rule};

use crate::{Anchor, ById, Placed, Priority, Repeat, Status, Todo, TodoId, Waiting};

/// Every to-do, by id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TodoList {
    todos: ById,
}

/// Everything a person does to the to-dos. As JSON
/// `{"action": "complete", "id": "t1", "on": "2026-12-11"}`. Today's date
/// travels in the action (`on`, `asked_on`): `apply` reads no clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TodoAction {
    /// A new to-do.
    Add {
        todo: Todo,
    },
    /// Put this to-do there: add it, or replace the one with its id. What
    /// was written once (who made it, when) is kept from the old one.
    Replace {
        todo: Todo,
    },
    Delete {
        id: TodoId,
    },
    SetTitle {
        id: TodoId,
        title: String,
    },
    SetNotes {
        id: TodoId,
        notes: String,
    },
    SetPriority {
        id: TodoId,
        priority: Priority,
    },
    SetDue {
        id: TodoId,
        due: Option<Date>,
    },
    SetScheduled {
        id: TodoId,
        scheduled: Option<Date>,
    },
    /// Put it in a time slot of the calendar, or take it out.
    Place {
        id: TodoId,
        placed: Option<Placed>,
    },
    SetEstimate {
        id: TodoId,
        estimate: Option<Duration>,
    },
    SetTag {
        id: TodoId,
        tag: String,
        on: bool,
    },
    SetContext {
        id: TodoId,
        context: String,
        on: bool,
    },
    SetProject {
        id: TodoId,
        project: Option<ProjectId>,
    },
    /// Make it a subtask of another, or a root again.
    SetParent {
        id: TodoId,
        parent: Option<TodoId>,
    },
    SetLink {
        id: TodoId,
        link: Link,
        on: bool,
    },
    SetRepeat {
        id: TodoId,
        repeat: Option<Repeat>,
    },
    /// Wait on someone, from the day I asked.
    WaitOn {
        id: TodoId,
        person: Person,
        asked_on: Date,
    },
    StopWaiting {
        id: TodoId,
    },
    /// Finish it as of `on`. A repeating one rolls forward instead.
    Complete {
        id: TodoId,
        on: Date,
    },
    Cancel {
        id: TodoId,
    },
    /// Open a finished one again.
    Reopen {
        id: TodoId,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum TodoError {
    #[error("no to-do {id}")]
    NoSuchTodo { id: TodoId },
    #[error("to-do {id} already exists")]
    Exists { id: TodoId },
    #[error("a to-do needs a title")]
    EmptyTitle,
    #[error("to-do {parent} (the parent of {id}) doesn't exist")]
    NoSuchParent { id: TodoId, parent: TodoId },
    #[error("{id} can't be under {parent}: that would make it its own ancestor")]
    Cycle { id: TodoId, parent: TodoId },
    #[error("{id} is already finished")]
    AlreadyFinished { id: TodoId },
    #[error("{id} isn't finished")]
    NotFinished { id: TodoId },
    #[error("{id} isn't waiting on anyone")]
    NotWaiting { id: TodoId },
    #[error("a finished to-do can't be waited on ({id})")]
    FinishedCantWait { id: TodoId },
    #[error("a to-do is waiting exactly when it says who on ({id})")]
    WaitingMismatch { id: TodoId },
    #[error("a time slot needs a length")]
    EmptySlot,
    #[error("an empty {what} is not one")]
    Empty { what: String },
    #[error("that repeat can't be used: {why}")]
    BadRepeat { why: String },
}

/// What a query asks for (`todo.query`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub project: Option<ProjectId>,
    pub status: Option<Status>,
    /// Only to-dos that aren't finished.
    pub open_only: bool,
    /// Due or scheduled on or before this day.
    pub due_on_or_before: Option<Date>,
    pub limit: Option<usize>,
    pub offset: usize,
}

impl TodoList {
    pub fn new() -> TodoList {
        TodoList::default()
    }

    pub fn get(&self, id: &TodoId) -> Option<&Todo> {
        self.todos.get(id)
    }

    pub fn len(&self) -> usize {
        self.todos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.todos.is_empty()
    }

    /// Every to-do, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Todo> {
        self.todos.values()
    }

    /// The subtasks of `id`, by id.
    pub fn children(&self, id: &TodoId) -> Vec<&Todo> {
        self.todos.values().filter(|todo| todo.parent.as_ref() == Some(id)).collect()
    }

    /// Those that match, oldest first (ties by id), so a page is stable.
    pub fn query(&self, filter: &Filter) -> Vec<&Todo> {
        let mut found: Vec<&Todo> = self
            .todos
            .values()
            .filter(|todo| filter.project.as_ref().is_none_or(|project| todo.project.as_ref() == Some(project)))
            .filter(|todo| filter.status.is_none_or(|status| todo.status == status))
            .filter(|todo| !filter.open_only || todo.is_open())
            .filter(|todo| filter.due_on_or_before.is_none_or(|day| todo.is_due_or_scheduled_by(day)))
            .collect();
        found.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
        found
            .into_iter()
            .skip(filter.offset)
            .take(filter.limit.unwrap_or(usize::MAX))
            .collect()
    }

    /// The list after `action`, or why it can't be done. Pure: nothing is
    /// changed here.
    ///
    /// Besides the action itself: a change of status carries across the
    /// family ([`TodoList::cascade`]), and completing a repeating to-do rolls
    /// it forward ([`Anchor`]).
    ///
    /// # Errors
    ///
    /// One [`TodoError`] for each way an action can be refused.
    pub fn apply(&self, action: &TodoAction) -> Result<TodoList, TodoError> {
        let mut next = self.clone();
        let mut flipped: Vec<TodoId> = Vec::new();
        let mut on: Option<Date> = None;
        match action {
            TodoAction::Add { todo } => {
                if self.todos.contains_key(&todo.id) {
                    return Err(TodoError::Exists { id: todo.id.clone() });
                }
                next.check(todo)?;
                flipped.push(todo.id.clone());
                on = todo.completed_on;
                next.todos.insert(todo.id.clone(), todo.clone());
            }
            TodoAction::Replace { todo } => {
                let mut todo = todo.clone();
                let before = self.todos.get(&todo.id);
                if let Some(before) = before {
                    todo.creator = before.creator.written_once(&todo.creator);
                    todo.created = before.created;
                }
                next.check(&todo)?;
                if before.is_none_or(|before| before.status != todo.status) {
                    flipped.push(todo.id.clone());
                    on = todo.completed_on;
                }
                next.todos.insert(todo.id.clone(), todo);
            }
            TodoAction::Delete { id } => {
                next.todos.remove(id).ok_or_else(|| TodoError::NoSuchTodo { id: id.clone() })?;
                for child in next.todos.values_mut().filter(|todo| todo.parent.as_ref() == Some(id)) {
                    child.parent = None;
                }
            }
            TodoAction::SetTitle { id, title } => {
                if title.trim().is_empty() {
                    return Err(TodoError::EmptyTitle);
                }
                next.edit(id)?.title = title.trim().to_string();
            }
            TodoAction::SetNotes { id, notes } => next.edit(id)?.notes = notes.clone(),
            TodoAction::SetPriority { id, priority } => next.edit(id)?.priority = *priority,
            TodoAction::SetDue { id, due } => next.edit(id)?.due = *due,
            TodoAction::SetScheduled { id, scheduled } => next.edit(id)?.scheduled = *scheduled,
            TodoAction::Place { id, placed } => {
                if placed.as_ref().is_some_and(|placed| placed.length <= Duration::ZERO) {
                    return Err(TodoError::EmptySlot);
                }
                next.edit(id)?.placed = placed.clone();
            }
            TodoAction::SetEstimate { id, estimate } => next.edit(id)?.estimate = *estimate,
            TodoAction::SetTag { id, tag, on } => {
                let tag = tag.trim().trim_start_matches('#').to_string();
                if tag.is_empty() {
                    return Err(TodoError::Empty { what: "tag".into() });
                }
                let todo = next.edit(id)?;
                if *on {
                    todo.tags.insert(tag);
                } else {
                    todo.tags.remove(&tag);
                }
            }
            TodoAction::SetContext { id, context, on } => {
                let word = context.trim().trim_start_matches('@');
                if word.is_empty() {
                    return Err(TodoError::Empty { what: "context".into() });
                }
                let context = alloc::format!("@{word}");
                let todo = next.edit(id)?;
                // Quick-add keeps it without its sign.
                todo.contexts.retain(|have| have.trim().trim_start_matches('@') != word);
                if *on {
                    todo.contexts.insert(context);
                }
            }
            TodoAction::SetProject { id, project } => next.edit(id)?.project = project.clone(),
            TodoAction::SetParent { id, parent } => {
                if let Some(parent) = parent {
                    next.check_parent(id, parent)?;
                }
                next.edit(id)?.parent = parent.clone();
                flipped.push(id.clone());
            }
            TodoAction::SetLink { id, link, on } => {
                let todo = next.edit(id)?;
                todo.links.retain(|have| have != link);
                if *on {
                    todo.links.push(link.clone());
                }
            }
            TodoAction::SetRepeat { id, repeat } => next.edit(id)?.repeat = repeat.clone(),
            TodoAction::WaitOn { id, person, asked_on } => {
                let todo = next.edit(id)?;
                if todo.status.is_terminal() {
                    return Err(TodoError::FinishedCantWait { id: id.clone() });
                }
                todo.status = Status::Waiting;
                todo.waiting = Some(Waiting {
                    person: person.clone(),
                    asked_on: *asked_on,
                });
            }
            TodoAction::StopWaiting { id } => {
                let todo = next.edit(id)?;
                if todo.status != Status::Waiting {
                    return Err(TodoError::NotWaiting { id: id.clone() });
                }
                todo.status = Status::Open;
                todo.waiting = None;
            }
            TodoAction::Complete { id, on: day } => {
                on = Some(*day);
                let todo = next.edit(id)?;
                if todo.status.is_terminal() {
                    return Err(TodoError::AlreadyFinished { id: id.clone() });
                }
                if let Some(rolled) = rolled_forward(todo, *day) {
                    *todo = rolled;
                    next.reopen_subtasks(id);
                } else {
                    // A repeat that has run out ends here: that occurrence counts.
                    if todo.repeat.is_some() {
                        todo.completed.insert(todo.occurrence_date().unwrap_or(*day));
                    }
                    todo.status = Status::Done;
                    todo.waiting = None;
                    todo.completed_on = Some(*day);
                    flipped.push(id.clone());
                }
            }
            TodoAction::Cancel { id } => {
                let todo = next.edit(id)?;
                if todo.status.is_terminal() {
                    return Err(TodoError::AlreadyFinished { id: id.clone() });
                }
                todo.status = Status::Cancelled;
                todo.waiting = None;
                flipped.push(id.clone());
            }
            TodoAction::Reopen { id } => {
                let todo = next.edit(id)?;
                if !todo.status.is_terminal() {
                    return Err(TodoError::NotFinished { id: id.clone() });
                }
                todo.status = Status::Open;
                todo.completed_on = None;
                flipped.push(id.clone());
            }
        }
        next.cascade(flipped, on);
        Ok(next)
    }

    /// The to-do `id`, to change.
    fn edit(&mut self, id: &TodoId) -> Result<&mut Todo, TodoError> {
        self.todos.get_mut(id).ok_or_else(|| TodoError::NoSuchTodo { id: id.clone() })
    }

    /// Whether `todo` may be in the list as it stands.
    fn check(&self, todo: &Todo) -> Result<(), TodoError> {
        if todo.title.trim().is_empty() {
            return Err(TodoError::EmptyTitle);
        }
        if (todo.status == Status::Waiting) != todo.waiting.is_some() {
            return Err(TodoError::WaitingMismatch { id: todo.id.clone() });
        }
        if todo.placed.as_ref().is_some_and(|placed| placed.length <= Duration::ZERO) {
            return Err(TodoError::EmptySlot);
        }
        if let Some(parent) = &todo.parent {
            self.check_parent(&todo.id, parent)?;
        }
        Ok(())
    }

    /// Whether `id` may be a subtask of `parent`: it exists, and isn't below `id`.
    fn check_parent(&self, id: &TodoId, parent: &TodoId) -> Result<(), TodoError> {
        if parent == id {
            return Err(TodoError::Cycle {
                id: id.clone(),
                parent: parent.clone(),
            });
        }
        if !self.todos.contains_key(parent) {
            return Err(TodoError::NoSuchParent {
                id: id.clone(),
                parent: parent.clone(),
            });
        }
        let mut above = self.todos.get(parent).and_then(|todo| todo.parent.clone());
        let mut steps = 0;
        while let Some(ancestor) = above {
            if &ancestor == id || steps > self.todos.len() {
                return Err(TodoError::Cycle {
                    id: id.clone(),
                    parent: parent.clone(),
                });
            }
            above = self.todos.get(&ancestor).and_then(|todo| todo.parent.clone());
            steps += 1;
        }
        Ok(())
    }

    /// A repeating parent that rolled forward starts its checklist again:
    /// its finished subtasks are open for the new round.
    fn reopen_subtasks(&mut self, parent: &TodoId) {
        for child in self
            .todos
            .values_mut()
            .filter(|todo| todo.parent.as_ref() == Some(parent) && todo.status == Status::Done)
        {
            child.status = Status::Open;
            child.completed_on = None;
        }
    }

    /// Carry each status change across its family, until nothing more moves
    /// (`todo.subtasks`; old Task's `cascade_status`):
    ///
    /// - a **parent finished** finishes its still-open subtasks, the same
    ///   way (cancelled stays cancelled);
    /// - the **last open subtask finished** completes its parent;
    /// - a **subtask reopened** under a finished parent reopens the parent;
    /// - reopening a parent leaves its subtasks as they are (which of them
    ///   wasn't really done is the person's call);
    /// - a **repeating parent** is not finished by its subtasks: it rolls
    ///   forward only when it is itself completed.
    ///
    /// Each step only flips whether something is finished, so it ends, and
    /// the answer doesn't depend on the order two devices' changes arrive
    /// in: the family converges.
    fn cascade(&mut self, mut queue: Vec<TodoId>, on: Option<Date>) {
        while let Some(changed) = queue.pop() {
            for (id, status) in self.follow_ups(&changed) {
                if let Some(todo) = self.todos.get_mut(&id) {
                    todo.status = status;
                    todo.waiting = None;
                    todo.completed_on = if status == Status::Done { on } else { None };
                    queue.push(id);
                }
            }
        }
    }

    /// The statuses to write after `changed` was written.
    fn follow_ups(&self, changed: &TodoId) -> Vec<(TodoId, Status)> {
        let Some(todo) = self.todos.get(changed) else { return Vec::new() };
        let finished = todo.status.is_terminal();
        let mut out = Vec::new();
        if finished {
            for child in self.children(changed).into_iter().filter(|child| child.is_open()) {
                out.push((child.id.clone(), todo.status));
            }
        }
        if let Some(parent) = todo.parent.as_ref().and_then(|parent| self.todos.get(parent)) {
            let all_finished = self.children(&parent.id).iter().all(|child| child.status.is_terminal());
            if finished && all_finished && !parent.status.is_terminal() && parent.repeat.is_none() {
                out.push((parent.id.clone(), Status::Done));
            } else if !finished && parent.status.is_terminal() {
                out.push((parent.id.clone(), Status::Open));
            }
        }
        out
    }
}

/// The to-do after one occurrence is completed on `on`, if it repeats and
/// there is a next one; none when it doesn't (so it is simply done).
fn rolled_forward(todo: &Todo, on: Date) -> Option<Todo> {
    let repeat = todo.repeat.as_ref()?;
    let rule = repeat.rule()?;
    let current = todo.occurrence_date().unwrap_or(on);
    let next = match repeat.anchor {
        // The calendar decides: the first date after today, or after the one
        // just finished when that was still ahead.
        Anchor::Scheduled => rule.next_after(current, current.max(on))?,
        // The interval counts from now: so many days, weeks… after I did it.
        Anchor::Completion => rule.next_after(on, on)?,
    };
    let moved_by = next.days_after(current);
    let mut rolled = todo.clone();
    // A `COUNT` is what is left of it: this occurrence is used up.
    if let Some(count) = rule.count {
        let rest = Rule {
            count: Some(count.saturating_sub(1)),
            ..rule
        };
        rolled.repeat = Some(Repeat {
            rule: rest.to_string(),
            anchor: repeat.anchor,
        });
    }
    rolled.completed.insert(current);
    rolled.completed_on = Some(on);
    rolled.status = Status::Open;
    rolled.waiting = None;
    // A time slot was for that occurrence; the next one is the person's to place.
    rolled.placed = None;
    rolled.scheduled = todo.scheduled.and_then(|scheduled| scheduled.plus_days(moved_by));
    rolled.due = match todo.due {
        Some(_) => Some(next),
        None if todo.scheduled.is_none() => Some(next),
        None => None,
    };
    Some(rolled)
}

/// The click on a to-do's checkbox: finishes an open one, opens a finished
/// one. Nothing else (starting work is a timer).
pub fn click(todo: &Todo, on: Date) -> TodoAction {
    if todo.status.is_terminal() {
        TodoAction::Reopen { id: todo.id.clone() }
    } else {
        TodoAction::Complete { id: todo.id.clone(), on }
    }
}

/// Arrange a flat list into parent-then-children order: roots keep their
/// order, each is followed by its subtasks (in their order), and the depth is
/// 0 for a root, 1 for a subtask. A child whose parent isn't in the list
/// shows as a root, so a filtered view never orphans a row invisibly.
pub fn arrange_families<T, K: Ord + Clone>(rows: Vec<T>, id_of: impl Fn(&T) -> K, parent_of: impl Fn(&T) -> Option<K>) -> Vec<(u8, T)> {
    let present: BTreeSet<K> = rows.iter().map(&id_of).collect();
    let mut children: BTreeMap<K, Vec<T>> = BTreeMap::new();
    let mut roots: Vec<T> = Vec::new();
    for row in rows {
        match parent_of(&row).filter(|parent| present.contains(parent)) {
            Some(parent) => children.entry(parent).or_default().push(row),
            None => roots.push(row),
        }
    }
    let mut out = Vec::with_capacity(present.len());
    for root in roots {
        let id = id_of(&root);
        out.push((0, root));
        if let Some(kids) = children.remove(&id) {
            out.extend(kids.into_iter().map(|kid| (1, kid)));
        }
    }
    out
}

impl TodoList {
    /// A list from to-dos that are already as they should be (a document
    /// loading).
    pub fn from_todos(todos: impl IntoIterator<Item = Todo>) -> TodoList {
        TodoList {
            todos: todos.into_iter().map(|todo| (todo.id.clone(), todo)).collect(),
        }
    }

    /// The ids, for a test that wants the order.
    pub fn ids(&self) -> Vec<TodoId> {
        self.todos.keys().cloned().collect::<Vec<_>>()
    }
}
