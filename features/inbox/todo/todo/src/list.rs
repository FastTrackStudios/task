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
use time::{Date, Duration};

use crate::{
    ById, Placed, Priority, Repeat, Status, Todo, TodoId, Waiting, context_word,
    repeating::{rolled_forward, taken_back},
};

/// Every to-do, by id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TodoList {
    pub(crate) todos: ById,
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
    /// Put these to-dos back as they were, exactly, in one go: how an undo
    /// takes back an action that changed a whole family
    /// ([`TodoList::undo_of`] makes one).
    Restore {
        todos: Vec<Todo>,
    },
    Delete {
        id: TodoId,
    },
    SetTitle {
        id: TodoId,
        title: String,
    },
    /// Write the notes. `was` is what they said when the writing began: a
    /// store that merges keeps what arrived from elsewhere since then.
    SetNotes {
        id: TodoId,
        notes: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<String>,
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
    /// Open a finished one again. A repeating one that has rolled on goes
    /// back to the last date it was done for.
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
    /// changed here. The list is settled first and after ([`TodoList::settled`]),
    /// so the action acts on what the person sees, and its family follows:
    ///
    /// - a **parent finished** finishes its still-open subtasks, the same
    ///   way (cancelled stays cancelled);
    /// - the **last open subtask finished** completes its parent;
    /// - a **subtask reopened**, added or moved under a finished parent
    ///   reopens the parent;
    /// - taking the last open subtask away, deleted or moved, finishes
    ///   nothing: its parent stays open;
    /// - reopening a parent leaves its subtasks as they are (which of them
    ///   wasn't really done is the person's call), and so does adding a
    ///   finished one leave the parent;
    /// - a **repeating** to-do rolls forward when it is completed
    ///   ([`crate::Anchor`]), and its checklist starts again; its subtasks
    ///   never finish it.
    ///
    /// # Errors
    ///
    /// One [`TodoError`] for each way an action can be refused.
    pub fn apply(&self, action: &TodoAction) -> Result<TodoList, TodoError> {
        let mut next = self.settled();
        next.act(action)?;
        Ok(next.settled())
    }

    /// What takes `action` back, asked before it is done: every to-do it
    /// changes as it is now, the subtasks it finishes or lets go of and the
    /// parent it completes with it. None when it is refused or changes
    /// nothing, and when it adds a to-do (deleting that takes it back).
    pub fn undo_of(&self, action: &TodoAction) -> Option<TodoAction> {
        let before = self.settled();
        let after = self.apply(action).ok()?;
        let changed = |todo: &&Todo| after.get(&todo.id) != Some(*todo);
        let todos: Vec<Todo> = before.iter().filter(changed).cloned().collect();
        (!todos.is_empty() && after.len() <= before.len()).then_some(TodoAction::Restore { todos })
    }

    /// `undo` of a tick, a won't-do or a delete ([`TodoList::undo_of`]), for the
    /// list as it is by now: words written in a to-do since then stay, and one
    /// that is gone comes back whole.
    #[must_use]
    pub fn undo_over(&self, undo: &TodoAction) -> TodoAction {
        let TodoAction::Restore { todos } = undo else {
            return undo.clone();
        };
        let todos = todos
            .iter()
            .map(|before| self.get(&before.id).map_or_else(|| before.clone(), |now| now.as_far_as(before)))
            .collect();
        TodoAction::Restore { todos }
    }

    /// Do `action` to this settled list. What follows for its family, other
    /// than finishing everything under it, is [`TodoList::settled`]'s.
    fn act(&mut self, action: &TodoAction) -> Result<(), TodoError> {
        let turn = self.next_turn();
        match action {
            TodoAction::Add { todo } => self.add(todo)?,
            TodoAction::Replace { todo } => self.replace(todo, turn)?,
            TodoAction::Restore { todos } => self.restore(todos)?,
            TodoAction::Delete { id } => {
                let gone = self.todos.remove(id).ok_or_else(|| TodoError::NoSuchTodo { id: id.clone() })?;
                self.stays_open(gone.parent.as_ref().filter(|_| gone.is_open()), turn);
            }
            TodoAction::SetTitle { id, title } => {
                if title.trim().is_empty() {
                    return Err(TodoError::EmptyTitle);
                }
                self.edit(id)?.title = title.trim().to_string();
            }
            TodoAction::SetNotes { id, notes, .. } => self.edit(id)?.notes.clone_from(notes),
            TodoAction::SetPriority { id, priority } => self.edit(id)?.priority = *priority,
            TodoAction::SetDue { id, due } => {
                let todo = self.edit(id)?;
                todo.due = *due;
                todo.ask_again();
            }
            TodoAction::SetScheduled { id, scheduled } => {
                let todo = self.edit(id)?;
                todo.scheduled = *scheduled;
                todo.ask_again();
            }
            TodoAction::Place { id, placed } => {
                if placed.as_ref().is_some_and(|placed| placed.length <= Duration::ZERO) {
                    return Err(TodoError::EmptySlot);
                }
                self.edit(id)?.placed.clone_from(placed);
            }
            TodoAction::SetEstimate { id, estimate } => self.edit(id)?.estimate = *estimate,
            TodoAction::SetTag { id, tag, on } => self.set_tag(id, tag, *on)?,
            TodoAction::SetContext { id, context, on } => self.set_context(id, context, *on)?,
            TodoAction::SetProject { id, project } => self.edit(id)?.project.clone_from(project),
            TodoAction::SetParent { id, parent } => self.set_parent(id, parent.as_ref(), turn)?,
            TodoAction::SetLink { id, link, on } => self.set_link(id, link, *on)?,
            TodoAction::SetRepeat { id, repeat } => {
                let todo = self.edit(id)?;
                todo.repeat.clone_from(repeat);
                if todo.is_open() {
                    todo.ask_again();
                }
            }
            TodoAction::WaitOn { id, person, asked_on } => {
                let todo = self.edit(id)?;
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
                let todo = self.edit(id)?;
                if todo.status != Status::Waiting {
                    return Err(TodoError::NotWaiting { id: id.clone() });
                }
                todo.status = Status::Open;
                todo.waiting = None;
            }
            TodoAction::Complete { id, on } => self.complete(id, *on, turn)?,
            TodoAction::Cancel { id } => {
                self.unfinished(id)?;
                self.finish(id, Status::Cancelled, None, turn);
            }
            TodoAction::Reopen { id } => self.reopen(id, turn)?,
        }
        Ok(())
    }

    /// A new to-do comes with no turns, so a finished one added under an open
    /// parent (an import does that) leaves the parent as it is.
    fn add(&mut self, todo: &Todo) -> Result<(), TodoError> {
        if self.todos.contains_key(&todo.id) {
            return Err(TodoError::Exists { id: todo.id.clone() });
        }
        self.check(todo)?;
        let todo = Todo {
            finished_turn: 0,
            reopened_turn: 0,
            ..todo.clone()
        };
        self.todos.insert(todo.id.clone(), todo);
        Ok(())
    }

    fn replace(&mut self, todo: &Todo, turn: u64) -> Result<(), TodoError> {
        let Some(before) = self.todos.get(&todo.id) else {
            return self.add(todo);
        };
        self.check(todo)?;
        let was_finished = before.status.is_terminal();
        let asked = (before.occurrence_date(), &before.repeat) != (todo.occurrence_date(), &todo.repeat);
        let mut todo = Todo {
            // Finished under another parent, it says nothing about this one.
            finished_turn: if before.parent == todo.parent { before.finished_turn } else { 0 },
            reopened_turn: before.reopened_turn,
            ..written_once(todo, before)
        };
        if asked && todo.is_open() {
            todo.ask_again();
        }
        let left = before.parent.clone().filter(|_| before.is_open() && before.parent != todo.parent);
        // Its links are the ones it says, however they came to be there.
        let links = &todo.links;
        todo.links_added.retain(|link| links.contains(link));
        todo.links_removed.retain(|link| !links.contains(link));
        let (id, status, on) = (todo.id.clone(), todo.status, todo.completed_on);
        self.todos.insert(id.clone(), todo);
        match (was_finished, status.is_terminal()) {
            (false, true) => self.finish(&id, status, on, turn),
            (true, false) => self.edit(&id)?.reopened_turn = turn,
            _ => {}
        }
        self.stays_open(left.as_ref(), turn);
        Ok(())
    }

    /// Each as it was, its turns too: as if what is undone was never done.
    /// Whatever became of its family since is settled afterwards.
    fn restore(&mut self, todos: &[Todo]) -> Result<(), TodoError> {
        for todo in todos {
            check_fields(todo)?;
            let todo = match self.todos.get(&todo.id) {
                Some(now) => written_once(todo, now),
                None => todo.clone(),
            };
            self.todos.insert(todo.id.clone(), todo);
        }
        Ok(())
    }

    fn set_tag(&mut self, id: &TodoId, tag: &str, on: bool) -> Result<(), TodoError> {
        let tag = tag.trim().trim_start_matches('#').to_string();
        if tag.is_empty() {
            return Err(TodoError::Empty { what: "tag".into() });
        }
        let todo = self.edit(id)?;
        if on {
            todo.tags.insert(tag);
        } else {
            todo.tags.remove(&tag);
        }
        Ok(())
    }

    /// `@home`, `home` and `Home` are one context, to add and to take off.
    fn set_context(&mut self, id: &TodoId, context: &str, on: bool) -> Result<(), TodoError> {
        let word = context_word(context);
        if word.is_empty() {
            return Err(TodoError::Empty { what: "context".into() });
        }
        let todo = self.edit(id)?;
        if !on {
            todo.contexts.retain(|have| have.to_lowercase() != word.to_lowercase());
        } else if !todo.contexts.iter().any(|have| have.to_lowercase() == word.to_lowercase()) {
            todo.contexts.insert(word.to_string());
        }
        Ok(())
    }

    fn set_parent(&mut self, id: &TodoId, parent: Option<&TodoId>, turn: u64) -> Result<(), TodoError> {
        if let Some(parent) = parent {
            self.check_parent(id, parent)?;
        }
        let todo = self.edit(id)?;
        if todo.parent.as_ref() == parent {
            return Ok(());
        }
        let left = todo.parent.clone().filter(|_| todo.is_open());
        todo.parent = parent.cloned();
        // Finished under another parent, it says nothing about this one.
        if todo.status.is_terminal() {
            todo.finished_turn = 0;
        }
        self.stays_open(left.as_ref(), turn);
        Ok(())
    }

    /// A parent whose last open subtask was taken away, and not finished, is
    /// as open as it was.
    fn stays_open(&mut self, parent: Option<&TodoId>, turn: u64) {
        let Some(parent) = parent else { return };
        let any_open = self.children(parent).iter().any(|child| child.is_open());
        if let Some(todo) = self.todos.get_mut(parent).filter(|todo| !any_open && todo.is_open()) {
            todo.reopened_turn = turn;
        }
    }

    fn set_link(&mut self, id: &TodoId, link: &Link, on: bool) -> Result<(), TodoError> {
        let todo = self.edit(id)?;
        todo.links.retain(|have| have != link);
        if on {
            todo.links.push(link.clone());
            todo.links_added.insert(link.clone());
            todo.links_removed.remove(link);
        } else {
            todo.links_added.remove(link);
            todo.links_removed.insert(link.clone());
        }
        Ok(())
    }

    fn complete(&mut self, id: &TodoId, on: Date, turn: u64) -> Result<(), TodoError> {
        let todo = self.unfinished(id)?;
        if let Some(rolled) = rolled_forward(todo, on) {
            *todo = rolled;
            self.restart_checklist(id, turn);
            return Ok(());
        }
        // A repeat that has run out ends here: that occurrence counts.
        if todo.repeat.is_some() {
            let date = todo.occurrence_date().unwrap_or(on);
            todo.completed.insert(date);
        }
        self.finish(id, Status::Done, Some(on), turn);
        Ok(())
    }

    fn reopen(&mut self, id: &TodoId, turn: u64) -> Result<(), TodoError> {
        let todo = self.edit(id)?;
        if todo.status.is_terminal() {
            todo.reopen(turn);
            todo.ask_again();
        } else {
            *todo = taken_back(todo).ok_or_else(|| TodoError::NotFinished { id: id.clone() })?;
        }
        Ok(())
    }

    /// Finish `id` and everything still open under it, the same way.
    fn finish(&mut self, id: &TodoId, status: Status, on: Option<Date>, turn: u64) {
        let mut finished = self.below(id);
        finished.retain(|below| self.todos.get(below).is_some_and(Todo::is_open));
        finished.push(id.clone());
        for id in &finished {
            if let Some(todo) = self.todos.get_mut(id) {
                todo.finish(status, on, turn);
            }
        }
    }

    /// A repeating parent that rolled forward starts its checklist again:
    /// what was done under it, however deep, is open for the new round. A
    /// cancelled one stays cancelled, with all under it.
    fn restart_checklist(&mut self, parent: &TodoId, turn: u64) {
        let kept: Vec<TodoId> = self
            .children(parent)
            .into_iter()
            .filter(|child| child.status != Status::Cancelled)
            .map(|child| child.id.clone())
            .collect();
        for id in &kept {
            if let Some(child) = self.todos.get_mut(id).filter(|child| child.status == Status::Done) {
                child.reopen(turn);
            }
            self.restart_checklist(id, turn);
        }
    }

    /// Every open to-do with no time slot, for a tray to place them from:
    /// the soonest due first, then those with no deadline, oldest first.
    pub fn unplaced(&self) -> Vec<&Todo> {
        let mut found: Vec<&Todo> = self.todos.values().filter(|todo| todo.is_open() && todo.placed.is_none()).collect();
        found.sort_by_key(|todo| (todo.due.is_none(), todo.due, todo.created));
        found
    }

    /// The to-do `id`, to change.
    fn edit(&mut self, id: &TodoId) -> Result<&mut Todo, TodoError> {
        self.todos.get_mut(id).ok_or_else(|| TodoError::NoSuchTodo { id: id.clone() })
    }

    /// The to-do `id`, to change while it isn't finished.
    fn unfinished(&mut self, id: &TodoId) -> Result<&mut Todo, TodoError> {
        let todo = self.edit(id)?;
        if todo.status.is_terminal() {
            return Err(TodoError::AlreadyFinished { id: id.clone() });
        }
        Ok(todo)
    }

    /// Whether `todo` may be in the list as it stands.
    fn check(&self, todo: &Todo) -> Result<(), TodoError> {
        check_fields(todo)?;
        match &todo.parent {
            Some(parent) => self.check_parent(&todo.id, parent),
            None => Ok(()),
        }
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
}

/// Whether a to-do says what one must, whatever list it is in.
fn check_fields(todo: &Todo) -> Result<(), TodoError> {
    if todo.title.trim().is_empty() {
        return Err(TodoError::EmptyTitle);
    }
    if (todo.status == Status::Waiting) != todo.waiting.is_some() {
        return Err(TodoError::WaitingMismatch { id: todo.id.clone() });
    }
    if todo.placed.as_ref().is_some_and(|placed| placed.length <= Duration::ZERO) {
        return Err(TodoError::EmptySlot);
    }
    Ok(())
}

/// `todo` with what is written once (who made it, and when) as `before` has it.
fn written_once(todo: &Todo, before: &Todo) -> Todo {
    Todo {
        creator: before.creator.written_once(&todo.creator),
        created: before.created,
        ..todo.clone()
    }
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

/// Arrange a flat list into families: roots keep their order, each is
/// followed by its subtasks (in their order) and each of those by its own,
/// and the depth is 0 for a root, 1 for a subtask, 2 for one under that. A
/// child whose parent isn't in the list shows as a root, and so does one in
/// a loop of parents: every row handed in comes out once, so a view never
/// drops one without a word.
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
        push_family(root, 0, &id_of, &mut children, &mut out);
    }
    // What is left hangs from no root: its parents run in a loop.
    while let Some((_, looped)) = children.pop_first() {
        for row in looped {
            push_family(row, 0, &id_of, &mut children, &mut out);
        }
    }
    out
}

/// `row` at `depth`, then everything under it, taken out of `children`.
fn push_family<T, K: Ord>(row: T, depth: u8, id_of: &impl Fn(&T) -> K, children: &mut BTreeMap<K, Vec<T>>, out: &mut Vec<(u8, T)>) {
    let below = children.remove(&id_of(&row)).unwrap_or_default();
    out.push((depth, row));
    for child in below {
        push_family(child, depth.saturating_add(1), id_of, children, out);
    }
}

impl TodoList {
    /// A list of just these to-dos, as they are. A document that read them
    /// settles them next ([`TodoList::settled`]); a view that keeps some of a
    /// settled list must not, because a subtask left out says nothing.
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
