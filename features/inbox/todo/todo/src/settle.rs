//! What two devices that were apart leave behind, made sense of.
//!
//! A to-do's fields merge one by one, the last writer's value for each, so a
//! merge can leave what no action would: every subtask done under an open
//! parent, two to-dos under each other, a finished one that still waits on
//! someone. [`TodoList::settled`] is the one answer to all of it, worked out
//! from the fields alone, so every device that holds the same fields reads
//! the same list.
//!
//! **Turns.** Whether a parent with every subtask finished is finished
//! depends on what came last: the last subtask finished, or the person who
//! opened the parent again. Each change of status takes a turn, one above
//! every turn on the list as that device knew it
//! ([`Todo::finished_turn`], [`Todo::reopened_turn`]), so a change made
//! knowing another always has the greater one. What older apps wrote has no
//! turns, and is left as they wrote it: when in doubt, open.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};

use time::Date;

use crate::{Status, Todo, TodoId, TodoList, context_word, repeating::rolled_forward};

/// The subtasks of each to-do that has any.
type Families = BTreeMap<TodoId, Vec<TodoId>>;

impl TodoList {
    /// The list with the contract's rules true of it, whatever a merge left:
    ///
    /// - a subtask whose parent is gone is a to-do of its own, and where
    ///   parents run in a loop the oldest to-do in it is let loose;
    /// - a finished to-do with an open subtask is open;
    /// - one whose subtasks are all finished is finished too, when one of
    ///   them was finished after a person last opened it again (one that
    ///   repeats never is: it rolls on only when it is itself completed);
    /// - a repeating to-do on a date it already records as done rolls on;
    /// - it waits on someone exactly when its status says so;
    /// - each context is there once, as its bare word, and every link that
    ///   was added and not taken off is there.
    ///
    /// Pure, and settling twice changes nothing.
    pub fn settled(&self) -> TodoList {
        let mut next = self.clone();
        for todo in next.todos.values_mut() {
            agree_with_itself(todo);
        }
        next.hang_from_real_parents();
        let families = next.families();
        for id in next.subtasks_first(&families) {
            let subtasks = families.get(&id).into_iter().flatten();
            let subtasks = Subtasks::of(subtasks.filter_map(|subtask| next.todos.get(subtask)));
            if let Some(todo) = next.todos.get_mut(&id) {
                subtasks.settle(todo);
            }
        }
        next
    }

    /// The turn a change made now takes: later than all on the list.
    pub(crate) fn next_turn(&self) -> u64 {
        let latest = self.todos.values().map(|todo| todo.finished_turn.max(todo.reopened_turn)).max();
        latest.unwrap_or(0).saturating_add(1)
    }

    /// Everything under `id`, however deep. The list must be settled: a loop
    /// of parents has no end.
    pub(crate) fn below(&self, id: &TodoId) -> Vec<TodoId> {
        let families = self.families();
        let subtasks = families.get(id).cloned().unwrap_or_default();
        with_everything_below(subtasks, &families)
    }

    fn families(&self) -> Families {
        let mut families = Families::new();
        for todo in self.todos.values() {
            if let Some(parent) = &todo.parent {
                families.entry(parent.clone()).or_default().push(todo.id.clone());
            }
        }
        families
    }

    /// Every to-do, each after everything under it.
    fn subtasks_first(&self, families: &Families) -> Vec<TodoId> {
        let roots = self.todos.values().filter(|todo| todo.parent.is_none());
        let mut order = with_everything_below(roots.map(|todo| todo.id.clone()).collect(), families);
        order.reverse();
        order
    }

    /// Follow any to-do up and it ends at one with no parent.
    fn hang_from_real_parents(&mut self) {
        let mut loose = self.loops();
        let gone = |todo: &&Todo| todo.parent.as_ref().is_some_and(|parent| !self.todos.contains_key(parent));
        loose.extend(self.todos.values().filter(gone).map(|todo| todo.id.clone()));
        for id in &loose {
            if let Some(todo) = self.todos.get_mut(id) {
                todo.parent = None;
            }
        }
    }

    /// The oldest to-do of each loop of parents: the phone put A under B and
    /// the laptop B under A.
    fn loops(&self) -> Vec<TodoId> {
        let mut seen: BTreeSet<&TodoId> = BTreeSet::new();
        let mut oldest = Vec::new();
        for start in self.todos.values() {
            let mut path: Vec<&Todo> = Vec::new();
            let mut at = Some(start);
            while let Some(todo) = at.filter(|todo| !seen.contains(&todo.id)) {
                seen.insert(&todo.id);
                path.push(todo);
                at = todo.parent.as_ref().and_then(|parent| self.todos.get(parent));
            }
            // It stopped at one it had passed on this way up: that is a loop.
            let turned_back = at.and_then(|again| path.iter().position(|todo| todo.id == again.id));
            if let Some(from) = turned_back {
                let first = path[from..]
                    .iter()
                    .min_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
                oldest.extend(first.map(|todo| todo.id.clone()));
            }
        }
        oldest
    }
}

/// `ids`, then what is under each, a generation at a time.
fn with_everything_below(mut ids: Vec<TodoId>, families: &Families) -> Vec<TodoId> {
    let mut at = 0;
    while at < ids.len() {
        if let Some(subtasks) = families.get(&ids[at]) {
            ids.extend(subtasks.iter().cloned());
        }
        at += 1;
    }
    ids
}

/// The fields of one to-do that say one thing between them, brought in line.
fn agree_with_itself(todo: &mut Todo) {
    if todo.status != Status::Waiting {
        todo.waiting = None;
    } else if todo.waiting.is_none() {
        todo.status = Status::Open;
    }
    todo.contexts = in_one_spelling(&todo.contexts);
    let (added, removed) = (&todo.links_added, &todo.links_removed);
    todo.links.retain(|link| added.contains(link) || !removed.contains(link));
    for link in added {
        if !todo.links.contains(link) {
            todo.links.push(link.clone());
        }
    }
}

/// Each context once: `@home`, `home` and `Home` are one.
fn in_one_spelling(contexts: &BTreeSet<String>) -> BTreeSet<String> {
    let mut words: BTreeMap<String, String> = BTreeMap::new();
    for word in contexts.iter().map(|context| context_word(context)).filter(|word| !word.is_empty()) {
        words.entry(word.to_lowercase()).or_insert_with(|| word.to_string());
    }
    words.into_values().collect()
}

/// What a to-do's subtasks say about it.
#[derive(Default)]
struct Subtasks {
    /// One of them is still to do.
    any_open: bool,
    /// The turn the last of them was finished.
    finished_turn: u64,
    /// The latest day one was completed.
    completed_on: Option<Date>,
}

impl Subtasks {
    fn of<'a>(subtasks: impl Iterator<Item = &'a Todo>) -> Subtasks {
        subtasks.fold(Subtasks::default(), |all, one| Subtasks {
            any_open: all.any_open || one.is_open(),
            finished_turn: all.finished_turn.max(one.finished_turn),
            completed_on: all.completed_on.max(one.completed_on),
        })
    }

    /// Bring the to-do they are under in line with them.
    fn settle(&self, todo: &mut Todo) {
        if self.any_open && !todo.is_open() {
            todo.status = Status::Open;
            todo.completed_on = None;
            // So that an open one with a turn it was finished in is one an
            // older app opened, which writes no turns.
            todo.finished_turn = 0;
        }
        self.roll_past_what_is_done(todo);
        let opened = todo.reopened_turn.max(todo.finished_turn);
        let all_finished_since = !self.any_open && self.finished_turn > opened;
        if all_finished_since && todo.is_open() && todo.repeat.is_none() {
            todo.finish(Status::Done, self.completed_on, self.finished_turn);
        }
    }

    /// Move a repeating to-do on until it is for a date it wasn't done for.
    /// When there is none left it is finished, unless a subtask holds it open:
    /// then its last date isn't done after all.
    fn roll_past_what_is_done(&self, todo: &mut Todo) {
        let readable = todo.repeat.as_ref().is_some_and(|repeat| repeat.rule().is_some());
        if !readable {
            return;
        }
        while let Some(date) = todo
            .occurrence_date()
            .filter(|date| todo.is_open() && todo.completed.contains(date))
        {
            let on = todo.completed_on.map_or(date, |on| on.max(date));
            match rolled_forward(todo, on) {
                Some(rolled) => {
                    *todo = Todo {
                        completed_on: todo.completed_on,
                        ..rolled
                    };
                }
                // Nobody says when it was last done: a person opened it again
                // (an older app leaves the date in `completed` when they do).
                None if self.any_open || todo.completed_on.is_none() => {
                    todo.completed.remove(&date);
                }
                None => todo.finish(Status::Done, todo.completed_on.or(Some(date)), todo.finished_turn),
            }
        }
    }
}
