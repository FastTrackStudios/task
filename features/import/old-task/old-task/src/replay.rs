//! Replaying a [`Plan`] into the stores, or rehearsing it.
//!
//! **Idempotent**: a record whose id is already in the store is left exactly
//! as it is (counted as `already_there`), never written over, so importing
//! twice changes nothing, and importing after the new Task has been used
//! never undoes a person's edits. (A record the person deleted in the new
//! Task comes back on the next import: the old data still has it.)
//!
//! **A dry run** applies the same actions with the contracts' own pure
//! `apply` to a copy of what the stores hold now, so it gives the numbers a
//! real run would, refusals included, and writes nothing.
//!
//! The new to-do rules are applied as the to-dos are added (completing the
//! last subtask finishes its parent, and so on). When they change what the
//! old file said, the report says which to-do and which fields.

use capture::{CaptureAction, CaptureId, CaptureList, Captures};
use event::{Calendar, EventAction, EventId, Events};
use project::{App, Portfolio, ProjectAction, ProjectId, Projects};
use time::Zones;
use timer::{EntryId, TimerAction, TimerLog, Timers};
use todo::{Todo, TodoAction, TodoId, TodoList, Todos};

use crate::{
    plan::{Item, Plan},
    report::{Kind, Note, Reason, Report},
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
        let added = replay_kind(todos.clone(), &mut list, &mut report);
        check_todos(&todos, &added, &list.0, &mut report);
        replay_kind(captures, &mut inbox, &mut report);
        replay_kind(events, &mut calendar, &mut report);
        replay_kind(timers, &mut log, &mut report);
    } else {
        replay_kind(projects, &mut LiveProjects(sinks.projects), &mut report);
        let added = replay_kind(todos.clone(), &mut LiveTodos(sinks.todos), &mut report);
        check_todos(&todos, &added, &sinks.todos.list(), &mut report);
        replay_kind(captures, &mut LiveCaptures(sinks.captures), &mut report);
        replay_kind(events, &mut LiveEvents(sinks.events), &mut report);
        replay_kind(timers, &mut LiveTimers(sinks.timers), &mut report);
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

/// Whether the to-do rules left a to-do as the old file had it.
fn check_todos(planned: &[Item<TodoAction>], added: &[String], after: &TodoList, report: &mut Report) {
    for item in planned.iter().filter(|item| added.contains(&item.id)) {
        let (Some(TodoAction::Add { todo: wanted }), Some(got)) = (item.actions.first(), after.get(&TodoId(item.id.clone()))) else {
            continue;
        };
        let changed = differing(wanted, got);
        if !changed.is_empty() {
            report.note(Kind::Todo, &item.id, Note::AdjustedByRules(changed.join(", ")));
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
