//! Replaying a [`Plan`] into the stores, or rehearsing it.
//!
//! **Idempotent**: a record whose id is already in the store is left exactly
//! as it is (counted as `already_there`), never written over, so importing
//! twice changes nothing (time that an import stopped half way left out is the
//! one thing added to it), and importing after the new Task has been used
//! never undoes a person's edits. (A record the person deleted in the new
//! Task comes back on the next import: the old data still has it.)
//!
//! **A dry run** applies the same actions with the contracts' own pure
//! `apply` to a copy of what the stores hold now, so it gives the numbers a
//! real run would, refusals included, and writes nothing.
//!
//! **Families arrive as they were.** The new to-do rules run as the to-dos
//! are added one by one: the first finished subtask finishes its parent, the
//! next open one opens it again, and who it waited on is gone. So once they
//! are all in, each to-do the rules moved is written once more, subtasks
//! before parents, with the status it had. That goes for a to-do that was
//! there before too: adding a subtask never finishes one a person has open.
//! What the rules still don't allow (a finished parent with an open subtask)
//! stays as they left it, and the report says which to-do and which fields.

use std::collections::{BTreeMap, BTreeSet};

use capture::{CaptureAction, CaptureId, CaptureList, Captures};
use event::{Calendar, EventAction, EventId, Events};
use project::{App, Portfolio, ProjectAction, ProjectId, Projects};
use time::{Interval, Zones};
use timer::{EntryId, TimerAction, TimerLog, Timers};
use todo::{Todo, TodoAction, TodoId, TodoList, Todos};

use crate::{
    plan::{Item, Plan},
    report::{Kind, Note, Reason, Report},
    timers::left_of,
};

/// Where the import writes: the five stores.
pub struct Sinks<'a> {
    pub projects: &'a dyn Projects,
    pub todos: &'a dyn Todos,
    pub captures: &'a dyn Captures,
    pub events: &'a dyn Events,
    pub timers: &'a dyn Timers,
}

/// A store, as far as replaying goes: has it this id, and do this to it.
trait Target<A> {
    fn has(&self, id: &str) -> bool;

    /// Why it was refused, in words.
    fn run(&mut self, action: &A) -> Result<(), String>;
}

/// Replay `plan` into `sinks` (or, for a dry run, into a copy of what they
/// hold). `zones` is the zone rules the events are checked with.
pub fn replay<Z: Zones>(plan: Plan, sinks: &Sinks<'_>, zones: &Z) -> Report {
    let Plan {
        projects,
        todos,
        captures,
        events,
        timers,
        mut report,
    } = plan;
    if report.dry_run {
        // Everything on a copy, so a refusal is found the way a real run finds it.
        let mut portfolio = Rehearsal(sinks.projects.portfolio());
        let mut list = Rehearsal(sinks.todos.list());
        let mut inbox = Rehearsal(sinks.captures.list());
        let mut calendar = RehearsalEvents {
            calendar: sinks.events.calendar(),
            zones,
        };
        let mut log = Rehearsal(sinks.timers.log());
        replay_kind(projects, &mut portfolio, &mut report);
        replay_todos(todos, &mut list, &mut report);
        replay_kind(captures, &mut inbox, &mut report);
        replay_kind(events, &mut calendar, &mut report);
        replay_time(timers, &mut log, &mut report);
    } else {
        replay_kind(projects, &mut LiveProjects(sinks.projects), &mut report);
        replay_todos(todos, &mut LiveTodos(sinks.todos), &mut report);
        replay_kind(captures, &mut LiveCaptures(sinks.captures), &mut report);
        replay_kind(events, &mut LiveEvents(sinks.events), &mut report);
        replay_time(timers, &mut LiveTimers(sinks.timers), &mut report);
    }
    report
}

/// Replay one kind. Returns the ids this run added.
fn replay_kind<A, T: Target<A>>(items: Vec<Item<A>>, target: &mut T, report: &mut Report) -> Vec<String> {
    let mut added = Vec::new();
    for item in items {
        if target.has(&item.id) {
            report.counts_mut(item.kind).already_there += 1;
            continue;
        }
        let refused = item.actions.iter().find_map(|action| target.run(action).err());
        match refused {
            None => {
                report.counts_mut(item.kind).imported += 1;
                added.push(item.id);
            }
            Some(why) => report.skip(item.kind, &item.id, &item.origin, Reason::Refused(why)),
        }
    }
    added
}

/// Replay the time. An earlier import may have stopped half way, or read a
/// copy in which a stretch was left out: what it wrote keeps its minutes, and
/// only what is missing is written.
fn replay_time<T: TimeTarget>(items: Vec<Item<TimerAction>>, target: &mut T, report: &mut Report) {
    let there = time_there(&items, &target.log());
    for item in items {
        let known = target.has(&item.id);
        let missing: Vec<TimerAction> = item
            .actions
            .into_iter()
            .filter(|action| entry_of(action).is_none_or(|id| !target.has(&id.0)))
            .collect();
        let left: Vec<TimerAction> = missing.iter().flat_map(|action| around(action, &there)).collect();
        let by = || "an earlier import".to_string();
        if left.is_empty() && known {
            report.counts_mut(item.kind).already_there += 1;
            continue;
        }
        if left.is_empty() {
            report.skip(item.kind, &item.id, &item.origin, Reason::AlreadyCounted { by: by() });
            continue;
        }
        if left != missing {
            report.note(item.kind, &item.id, Note::SharedTimeCutOut(by()));
        }
        match left.iter().find_map(|action| target.run(action).err()) {
            None => report.counts_mut(item.kind).imported += 1,
            Some(why) => report.skip(item.kind, &item.id, &item.origin, Reason::Refused(why)),
        }
    }
}

/// The time an earlier import of these `items` wrote, earliest first.
fn time_there(items: &[Item<TimerAction>], log: &TimerLog) -> Vec<Interval> {
    let mut there: Vec<Interval> = items
        .iter()
        .flat_map(|item| &item.actions)
        .filter_map(|action| log.get(entry_of(action)?))
        .filter_map(|entry| Interval::new(entry.start, entry.end?))
        .filter(|span| !span.is_empty())
        .collect();
    there.sort_by_key(|span| span.start);
    there
}

/// The entry an action writes.
fn entry_of(action: &TimerAction) -> Option<&EntryId> {
    match action {
        TimerAction::Log { id, .. } | TimerAction::Start { id, .. } => Some(id),
        _ => None,
    }
}

/// The action without the time that is `there` already.
fn around(action: &TimerAction, there: &[Interval]) -> Vec<TimerAction> {
    let TimerAction::Log {
        id,
        start,
        end,
        description,
        on,
    } = action
    else {
        return vec![action.clone()];
    };
    let span = Interval { start: *start, end: *end };
    let taken: Vec<Interval> = there.iter().copied().filter(|other| other.overlaps(&span)).collect();
    if taken.is_empty() {
        return vec![action.clone()];
    }
    left_of((*start, Some(*end)), &taken)
        .into_iter()
        .enumerate()
        .map(|(at, (from, to))| TimerAction::Log {
            id: if at == 0 { id.clone() } else { EntryId(format!("{id}:{}", from.0)) },
            start: from,
            end: to.unwrap_or(*end),
            description: description.clone(),
            on: on.clone(),
        })
        .collect()
}

/// Replay the to-dos, and leave every family as the old files (or, for one
/// that was there, the person) had it.
fn replay_todos<T: TodoTarget>(items: Vec<Item<TodoAction>>, target: &mut T, report: &mut Report) {
    let before = target.list();
    let items = beside_finished_parents(items, &before, report);
    let planned: Vec<Todo> = items.iter().filter_map(added_todo).cloned().collect();
    let added: BTreeSet<String> = replay_kind(items, target, report).into_iter().collect();
    // Subtasks first: a parent is planned before them, and one that was
    // there is above them all.
    let mut wanted: Vec<Todo> = planned.into_iter().rev().filter(|todo| added.contains(&todo.id.0)).collect();
    wanted.extend(above(&wanted, &before));
    put_back(&wanted, target);
    check_todos(&wanted, &target.list(), report);
}

/// The to-do an item adds.
fn added_todo(item: &Item<TodoAction>) -> Option<&Todo> {
    match item.actions.first() {
        Some(TodoAction::Add { todo }) => Some(todo),
        _ => None,
    }
}

/// An open subtask of a to-do that is finished in the new Task would open it
/// again, which would undo what the person did there since: it becomes a
/// to-do of its own.
fn beside_finished_parents(mut items: Vec<Item<TodoAction>>, before: &TodoList, report: &mut Report) -> Vec<Item<TodoAction>> {
    let mut parents: BTreeMap<String, Option<TodoId>> = items
        .iter()
        .filter_map(added_todo)
        .map(|todo| (todo.id.0.clone(), todo.parent.clone()))
        .collect();
    for item in items.iter_mut().filter(|item| before.get(&TodoId(item.id.clone())).is_none()) {
        let Some(TodoAction::Add { todo }) = item.actions.first_mut() else {
            continue;
        };
        if todo.status.is_terminal() || !under_finished(todo.parent.as_ref(), before, &parents) {
            continue;
        }
        if let Some(parent) = todo.parent.take() {
            parents.insert(item.id.clone(), None);
            report.note(Kind::Todo, &item.id, Note::ParentFinished(parent.0));
        }
    }
    items
}

/// Whether the nearest one above that was there already is finished, looking
/// up through those that are new (the plan has cut every cycle).
fn under_finished(parent: Option<&TodoId>, before: &TodoList, parents: &BTreeMap<String, Option<TodoId>>) -> bool {
    let mut up = parent;
    while let Some(id) = up {
        if let Some(there) = before.get(id) {
            return there.status.is_terminal();
        }
        up = parents.get(&id.0).and_then(Option::as_ref);
    }
    false
}

/// The to-dos of `before` that the `added` ones went under, nearest first.
fn above(added: &[Todo], before: &TodoList) -> Vec<Todo> {
    let mut found: Vec<Todo> = Vec::new();
    for todo in added {
        let mut up = todo.parent.as_ref();
        while let Some(parent) = up.and_then(|id| before.get(id)) {
            if found.iter().any(|known| known.id == parent.id) {
                break;
            }
            found.push(parent.clone());
            up = parent.parent.as_ref();
        }
    }
    found
}

/// Give each of `wanted` back the status the rules took from it while its
/// subtasks went in. A finished one is left as the rules have it: finishing
/// it would finish its open subtasks.
fn put_back<T: TodoTarget>(wanted: &[Todo], target: &mut T) {
    let mut now = target.list();
    for wanted in wanted.iter().filter(|todo| !todo.status.is_terminal()) {
        let Some(moved) = now.get(&wanted.id).filter(|got| !same_status(wanted, got)) else {
            continue;
        };
        let todo = Todo {
            status: wanted.status,
            waiting: wanted.waiting.clone(),
            completed_on: wanted.completed_on,
            ..moved.clone()
        };
        // Refused, it stays as it is, and `check_todos` says so.
        if target.run(&TodoAction::Replace { todo }).is_ok() {
            now = target.list();
        }
    }
}

/// Whether the two agree on where the to-do stands: all the rules move.
fn same_status(wanted: &Todo, got: &Todo) -> bool {
    wanted.status == got.status && wanted.waiting == got.waiting && wanted.completed_on == got.completed_on
}

/// Say which to-dos the rules left otherwise than they were wanted.
fn check_todos(wanted: &[Todo], after: &TodoList, report: &mut Report) {
    for wanted in wanted {
        let changed = after.get(&wanted.id).map(|got| differing(wanted, got)).unwrap_or_default();
        if !changed.is_empty() {
            report.note(Kind::Todo, &wanted.id.0, Note::AdjustedByRules(changed.join(", ")));
        }
    }
}

/// The fields the to-do rules can move, that differ.
fn differing(wanted: &Todo, got: &Todo) -> Vec<&'static str> {
    let mut changed = Vec::new();
    if wanted.status != got.status {
        changed.push("status");
    }
    if wanted.completed_on != got.completed_on {
        changed.push("completed_on");
    }
    if wanted.waiting != got.waiting {
        changed.push("waiting");
    }
    if wanted.parent != got.parent {
        changed.push("parent");
    }
    if wanted.due != got.due || wanted.scheduled != got.scheduled {
        changed.push("dates");
    }
    changed
}

/// A to-do store, which can also be read whole.
trait TodoTarget: Target<TodoAction> {
    fn list(&self) -> TodoList;
}

/// The timer, which can also be read whole.
trait TimeTarget: Target<TimerAction> {
    fn log(&self) -> TimerLog;
}

// ── the stores, as they are ─────────────────────────────────────────────

struct LiveProjects<'a>(&'a dyn Projects);
struct LiveTodos<'a>(&'a dyn Todos);
struct LiveCaptures<'a>(&'a dyn Captures);
struct LiveEvents<'a>(&'a dyn Events);
struct LiveTimers<'a>(&'a dyn Timers);

impl Target<ProjectAction> for LiveProjects<'_> {
    fn has(&self, id: &str) -> bool {
        self.0.get(ProjectId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &ProjectAction) -> Result<(), String> {
        self.0.execute(App::Task, action.clone()).map_err(|why| why.to_string())
    }
}

impl Target<TodoAction> for LiveTodos<'_> {
    fn has(&self, id: &str) -> bool {
        self.0.get(TodoId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &TodoAction) -> Result<(), String> {
        self.0.execute(action.clone()).map_err(|why| why.to_string())
    }
}

impl TodoTarget for LiveTodos<'_> {
    fn list(&self) -> TodoList {
        self.0.list()
    }
}

impl Target<CaptureAction> for LiveCaptures<'_> {
    fn has(&self, id: &str) -> bool {
        self.0.get(CaptureId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &CaptureAction) -> Result<(), String> {
        self.0.execute(action.clone()).map_err(|why| why.to_string())
    }
}

impl Target<EventAction> for LiveEvents<'_> {
    fn has(&self, id: &str) -> bool {
        self.0.get(EventId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &EventAction) -> Result<(), String> {
        self.0.execute(action.clone()).map_err(|why| why.to_string())
    }
}

impl Target<TimerAction> for LiveTimers<'_> {
    fn has(&self, id: &str) -> bool {
        self.0.get(EntryId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &TimerAction) -> Result<(), String> {
        self.0.execute(action.clone()).map_err(|why| why.to_string())
    }
}

impl TimeTarget for LiveTimers<'_> {
    fn log(&self) -> TimerLog {
        self.0.log()
    }
}

// ── a copy of them, for a dry run ───────────────────────────────────────

/// A store's contents, changed by the contract's own `apply` and nothing else.
struct Rehearsal<L>(L);

/// The calendar needs the zone rules to apply an action.
struct RehearsalEvents<'z, Z> {
    calendar: Calendar,
    zones: &'z Z,
}

impl Target<ProjectAction> for Rehearsal<Portfolio> {
    fn has(&self, id: &str) -> bool {
        self.0.get(&ProjectId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &ProjectAction) -> Result<(), String> {
        self.0 = self.0.apply(App::Task, action).map_err(|why| why.to_string())?;
        Ok(())
    }
}

impl Target<TodoAction> for Rehearsal<TodoList> {
    fn has(&self, id: &str) -> bool {
        self.0.get(&TodoId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &TodoAction) -> Result<(), String> {
        self.0 = self.0.apply(action).map_err(|why| why.to_string())?;
        Ok(())
    }
}

impl TodoTarget for Rehearsal<TodoList> {
    fn list(&self) -> TodoList {
        self.0.clone()
    }
}

impl Target<CaptureAction> for Rehearsal<CaptureList> {
    fn has(&self, id: &str) -> bool {
        self.0.get(&CaptureId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &CaptureAction) -> Result<(), String> {
        self.0 = self.0.apply(action).map_err(|why| why.to_string())?;
        Ok(())
    }
}

impl<Z: Zones> Target<EventAction> for RehearsalEvents<'_, Z> {
    fn has(&self, id: &str) -> bool {
        self.calendar.get(&EventId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &EventAction) -> Result<(), String> {
        self.calendar = self.calendar.apply(self.zones, action).map_err(|why| why.to_string())?;
        Ok(())
    }
}

impl Target<TimerAction> for Rehearsal<TimerLog> {
    fn has(&self, id: &str) -> bool {
        self.0.get(&EntryId(id.to_string())).is_some()
    }

    fn run(&mut self, action: &TimerAction) -> Result<(), String> {
        self.0 = self.0.apply(action).map_err(|why| why.to_string())?;
        Ok(())
    }
}

impl TimeTarget for Rehearsal<TimerLog> {
    fn log(&self) -> TimerLog {
        self.0.clone()
    }
}
