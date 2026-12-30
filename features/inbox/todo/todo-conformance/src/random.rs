//! Things a person might do to their to-dos, picked at random but the same
//! ones every time, and what must be true of the list whatever was done.

use people::Person;
use time::{Date, Instant};
use todo::{Anchor, Repeat, Status, Todo, TodoAction, TodoId, TodoList};

/// The same numbers every time, so a failure can be run again.
pub struct Dice(pub u64);

impl Dice {
    /// A number below `below`, which is at least 1.
    pub fn roll(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    /// One of `choices`, which has at least one.
    pub fn pick<T: Clone>(&mut self, choices: &[T]) -> T {
        choices[self.roll(choices.len() as u64) as usize].clone()
    }

    /// A day of the month the tests play in.
    pub fn day(&mut self) -> Date {
        Date::new(2027, 1, 1 + self.roll(31) as u8).expect("January has 31 days")
    }
}

/// Something to do to `list` next: often allowed, sometimes refused (a store
/// must refuse it too). A to-do it adds is called `fresh`.
pub fn action(dice: &mut Dice, list: &TodoList, fresh: &str) -> TodoAction {
    let ids = list.ids();
    if ids.is_empty() || dice.roll(5) == 0 {
        return TodoAction::Add {
            todo: new_todo(dice, &ids, fresh),
        };
    }
    let id = dice.pick(&ids);
    let on = dice.day();
    match dice.roll(17) {
        0..=4 => TodoAction::Complete { id, on },
        5 | 6 => TodoAction::Reopen { id },
        7 => TodoAction::Cancel { id },
        8 => TodoAction::Delete { id },
        9 | 10 => TodoAction::SetParent {
            id,
            parent: Some(dice.pick(&ids)),
        },
        11 => TodoAction::SetParent { id, parent: None },
        12 => TodoAction::SetDue { id, due: Some(on) },
        13 => TodoAction::SetTitle {
            id,
            title: format!("called {fresh}"),
        },
        14 => TodoAction::WaitOn {
            id,
            person: Person::named("Sam").expect("a name"),
            asked_on: on,
        },
        15 => TodoAction::SetContext {
            id,
            context: dice.pick(&["@home", "home", "Home", "phone"]).to_string(),
            on: dice.roll(3) > 0,
        },
        _ => TodoAction::SetRepeat {
            id,
            repeat: a_repeat(dice),
        },
    }
}

fn new_todo(dice: &mut Dice, ids: &[TodoId], fresh: &str) -> Todo {
    let under_another = !ids.is_empty() && dice.roll(3) > 0;
    let mut todo = Todo::new(fresh, fresh, Instant(dice.roll(4) as i64));
    todo.parent = under_another.then(|| dice.pick(ids));
    todo.due = (dice.roll(2) == 0).then(|| dice.day());
    todo.repeat = if dice.roll(3) == 0 { a_repeat(dice) } else { None };
    if dice.roll(6) == 0 {
        todo.status = Status::Done;
        todo.completed_on = Some(dice.day());
    }
    todo
}

fn a_repeat(dice: &mut Dice) -> Option<Repeat> {
    let rule = dice.pick(&[
        "",
        "FREQ=DAILY",
        "FREQ=WEEKLY",
        "FREQ=WEEKLY;COUNT=2",
        "FREQ=MONTHLY",
        "FREQ=DAILY;COUNT=1",
    ]);
    let anchor = dice.pick(&[Anchor::Scheduled, Anchor::Completion]);
    (!rule.is_empty()).then(|| Repeat::new(rule, anchor).expect("a rule"))
}

/// The rules of the list as a person would check them on the screen. Panics
/// with the to-do that breaks one.
pub fn the_rules_hold(list: &TodoList) {
    assert_eq!(list.settled(), *list, "settling what is settled changes nothing");
    for todo in list.iter() {
        it_hangs_from_a_root(list, todo);
        it_agrees_with_itself(todo);
        it_agrees_with_its_subtasks(list, todo);
    }
}

fn it_hangs_from_a_root(list: &TodoList, todo: &Todo) {
    let mut at = todo;
    for _ in 0..list.len() {
        let Some(parent) = &at.parent else { return };
        at = list.get(parent).unwrap_or_else(|| panic!("the parent of {at:?} is gone"));
    }
    panic!("{todo:?} is in a loop of parents, so no list shows it");
}

fn it_agrees_with_itself(todo: &Todo) {
    assert_eq!(todo.status == Status::Waiting, todo.waiting.is_some(), "{todo:?}");
    if let Some(date) = todo.occurrence_date().filter(|_| todo.is_open() && todo.repeat.is_some()) {
        assert!(!todo.completed.contains(&date), "asked for again: {todo:?}");
    }
    let mut seen = std::collections::BTreeSet::new();
    for context in &todo.contexts {
        assert!(!context.starts_with('@') && seen.insert(context.to_lowercase()), "{todo:?}");
    }
}

fn it_agrees_with_its_subtasks(list: &TodoList, todo: &Todo) {
    let subtasks = list.children(&todo.id);
    let any_open = subtasks.iter().any(|subtask| subtask.is_open());
    if !todo.is_open() {
        assert!(!any_open, "finished with work left under it: {todo:?}");
    } else if !any_open && todo.repeat.is_none() {
        let last = subtasks.iter().map(|subtask| subtask.finished_turn).max().unwrap_or(0);
        assert!(
            last <= todo.reopened_turn.max(todo.finished_turn),
            "open with everything under it finished: {todo:?}"
        );
    }
}
