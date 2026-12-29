//! The to-do board, as plain values: what the Active and Relevant chips and
//! the filter sheet hold back, which column a card is in and what dropping it
//! on another does, what each key does, when a press becomes a drag, and how
//! a row is read. No screen here, so every rule is a test.
//!
//! Ported from old Task's `task_board.rs`, `task_proto::relevance` (the gates
//! of `@home`, `@evening`), `tasks.rs`' filter facets, `kanban.rs` and the
//! board's key model in `tasks_app.rs`.

use std::collections::{BTreeMap, BTreeSet};

use project::ProjectId;
use time::{Date, Duration, Weekday};
use timer::{For, TimerLog};
use todo::{Priority, Status, Todo, TodoAction, TodoId, TodoList};

// ── Relevance: what fits where I am ─────────────────────────────────

/// Where and when I am, for the gates a to-do names (`@home`, `@morning`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Here {
    /// `home`, `studio`, `out`: matched against `@<location>` contexts.
    pub location: String,
    /// `phone`, `computer`: matched against `@<device>` contexts.
    pub device: String,
    /// Minutes since midnight on the person's clock.
    pub minute: u16,
}

/// The "I'm at" choices.
pub const LOCATIONS: [&str; 3] = ["home", "studio", "out"];

/// Time-window contexts: name, and the `[start, end)` minutes it is in.
const TIME_WINDOWS: [(&str, &[(u16, u16)]); 3] = [
    ("morning", &[(5 * 60, 10 * 60)]),
    ("mealprep", &[(11 * 60, 13 * 60), (17 * 60, 19 * 60)]),
    ("evening", &[(20 * 60, 24 * 60)]),
];

/// `@Morning` as `morning`.
pub fn context_name(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

fn gate_matches(name: &str, here: &Here) -> bool {
    if let Some((_, spans)) = TIME_WINDOWS.iter().find(|(window, _)| *window == name) {
        return spans.iter().any(|&(from, to)| here.minute >= from && here.minute < to);
    }
    name.eq_ignore_ascii_case(&here.location) || name.eq_ignore_ascii_case(&here.device)
}

/// Whether a to-do fits where I am. A deadline today or past always shows
/// (a plan, `scheduled`, never overrides: routines carry stale dates);
/// work in hand shows wherever I am; no gate means no restriction; else
/// any one gate met is enough.
pub fn is_relevant(todo: &Todo, moving: bool, today: Date, here: &Here) -> bool {
    if todo.is_due_by(today) || moving {
        return true;
    }
    let gates: Vec<String> = todo.contexts.iter().map(|context| context_name(context)).collect();
    gates.is_empty() || gates.iter().any(|gate| gate_matches(gate, here))
}

// ── Filters ─────────────────────────────────────────────────────────

/// What the header chips and the filter sheet say. The chips and the
/// location live per device (`Device`); the picks are this visit's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filters {
    /// Hide what is finished.
    pub active: bool,
    /// Hide what doesn't fit where I am.
    pub relevant: bool,
    pub location: String,
    /// The filter sheet's picks, as `ctx:@home`, `proj:<id>`, `pri:high`.
    pub picks: BTreeSet<String>,
}

impl Default for Filters {
    fn default() -> Filters {
        Filters {
            active: true,
            relevant: true,
            location: String::new(),
            picks: BTreeSet::new(),
        }
    }
}

/// The sheet's sections, in order: key prefix and title.
pub const FACET_KINDS: [(&str, &str); 3] = [("ctx:", "Context"), ("proj:", "Project"), ("pri:", "Priority")];

/// The sheet's keys a to-do carries.
pub fn facet_keys(todo: &Todo) -> Vec<String> {
    let mut keys: Vec<String> = todo
        .contexts
        .iter()
        .map(|context| format!("ctx:@{}", context_name(context)))
        .collect();
    if let Some(project) = &todo.project {
        keys.push(format!("proj:{}", project.0));
    }
    keys.push(format!("pri:{}", priority_word(todo.priority)));
    keys
}

/// Whether a to-do passes the sheet's picks: within a section any pick
/// matches (OR), across sections all must (AND).
pub fn passes_picks(keys: &[String], picked: &BTreeSet<String>) -> bool {
    FACET_KINDS.iter().all(|(kind, _)| {
        let mine: Vec<&String> = picked.iter().filter(|pick| pick.starts_with(kind)).collect();
        mine.is_empty() || mine.iter().any(|pick| keys.contains(pick))
    })
}

/// A facet section: its title and `(key, label)` entries.
pub type Facet = (&'static str, Vec<(String, String)>);

/// What the sheet offers, from the to-dos on the board before its picks
/// narrow them.
pub fn facets_of(todos: &[&Todo], names: &[(ProjectId, String)]) -> Vec<Facet> {
    let mut by_kind: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for todo in todos {
        for key in facet_keys(todo) {
            let Some((kind, _)) = FACET_KINDS.iter().find(|(prefix, _)| key.starts_with(prefix)) else {
                continue;
            };
            let rest = &key[kind.len()..];
            let label = match *kind {
                "proj:" => names
                    .iter()
                    .find(|(id, _)| id.0 == rest)
                    .map_or_else(|| rest.to_string(), |(_, name)| name.clone()),
                "pri:" => title_case(rest),
                _ => rest.to_string(),
            };
            by_kind.entry(kind).or_default().insert(key.clone(), label);
        }
    }
    FACET_KINDS
        .iter()
        .filter_map(|(kind, title)| by_kind.remove(kind).map(|entries| (*title, entries.into_iter().collect())))
        .collect()
}

fn title_case(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// What the chips and picks held back, and why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Held {
    pub done: usize,
    pub elsewhere: usize,
    /// The contexts the relevant filter waits for, `@home`, each once.
    pub waiting_for: Vec<String>,
}

impl Held {
    /// The header's line: "1 done hidden", "2 for later or elsewhere".
    pub fn note(&self) -> Option<String> {
        match (self.done, self.elsewhere) {
            (0, 0) => None,
            (done, 0) => Some(format!("{done} done hidden")),
            (0, elsewhere) => Some(format!("{elsewhere} for later or elsewhere")),
            (done, elsewhere) => Some(format!("{done} done hidden · {elsewhere} for later or elsewhere")),
        }
    }

    /// The foot of the list: "2 to-dos wait for @errands, @home."
    pub fn phrase(&self) -> Option<String> {
        if self.elsewhere == 0 {
            return None;
        }
        let what = if self.elsewhere == 1 { "to-do waits" } else { "to-dos wait" };
        let places = self.waiting_for.join(", ");
        Some(if places.is_empty() {
            format!("{} {what}.", self.elsewhere)
        } else {
            format!("{} {what} for {places}.", self.elsewhere)
        })
    }
}

/// An open to-do that belongs to nothing yet and has no date: it is not an
/// answer to "what should I do now", it is "what haven't I sorted", so the
/// list routes it to the triage strip instead of mixing it in.
pub fn is_unfiled(todo: &Todo) -> bool {
    todo.is_open()
        && todo.project.is_none()
        && todo.parent.is_none()
        && todo.contexts.is_empty()
        && todo.due.is_none()
        && todo.status != Status::Waiting
}

/// The to-dos to show, and what was held back.
#[derive(Debug, Clone, PartialEq)]
pub struct Visible<'a> {
    pub shown: Vec<&'a Todo>,
    pub triage: Vec<&'a Todo>,
    pub held: Held,
}

/// Apply the chips and the picks to the list.
pub fn filter<'a>(todos: &'a TodoList, timers: &TimerLog, filters: &Filters, today: Date, here: &Here) -> Visible<'a> {
    let mut held = Held::default();
    let mut waiting_for = BTreeSet::new();
    let mut shown = Vec::new();
    let mut triage = Vec::new();
    for todo in todos.iter() {
        if filters.active && !todo.is_open() {
            held.done += 1;
            continue;
        }
        if !passes_picks(&facet_keys(todo), &filters.picks) {
            continue;
        }
        let moving = timers.in_progress(&For::Todo(todo.id.0.clone()));
        if filters.relevant && todo.is_open() && !is_relevant(todo, moving, today, here) {
            held.elsewhere += 1;
            waiting_for.extend(todo.contexts.iter().map(|context| format!("@{}", context_name(context))));
            continue;
        }
        if is_unfiled(todo) && !moving {
            triage.push(todo);
        } else {
            shown.push(todo);
        }
    }
    triage.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
    held.waiting_for = waiting_for.into_iter().collect();
    Visible { shown, triage, held }
}

// ── The board's columns ─────────────────────────────────────────────

/// The columns of the board: a status each, with "in progress" being a
/// timer running on the card (it is not stored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    Open,
    InProgress,
    Waiting,
    Done,
    Cancelled,
}

/// Left to right.
pub const COLUMNS: [Column; 5] = [Column::Open, Column::InProgress, Column::Waiting, Column::Done, Column::Cancelled];

impl Column {
    pub fn label(self) -> &'static str {
        match self {
            Column::Open => "Open",
            Column::InProgress => "In progress",
            Column::Waiting => "Waiting",
            Column::Done => "Done",
            Column::Cancelled => "Won't do",
        }
    }

    pub fn dot(self) -> &'static str {
        match self {
            Column::Open => "bg-slate-400",
            Column::InProgress => "bg-sky-400",
            Column::Waiting => "bg-amber-400",
            Column::Done => "bg-emerald-400",
            Column::Cancelled => "bg-rose-400",
        }
    }

    /// The column to the left (`-1`) or right (`1`), if there is one.
    pub fn step(self, by: i8) -> Option<Column> {
        let at = COLUMNS.iter().position(|column| *column == self)?;
        let next = if by < 0 { at.checked_sub(1)? } else { at + 1 };
        COLUMNS.get(next).copied()
    }
}

/// The column a to-do is in.
pub fn column_of(todo: &Todo, moving: bool) -> Column {
    match todo.status {
        Status::Done => Column::Done,
        Status::Cancelled => Column::Cancelled,
        Status::Waiting => Column::Waiting,
        Status::Open if moving => Column::InProgress,
        Status::Open => Column::Open,
    }
}

/// What dropping a card on a column does.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "short-lived values, built and consumed in one gesture")]
pub enum Move {
    /// Change the to-do.
    Todo(TodoAction),
    /// Start working on it: a timer on it (switching from what ran).
    Start(TodoId),
    /// Stop the clock on it.
    Stop,
    /// Nothing to do: already there.
    Stay,
    /// Waiting needs a person: open the to-do to say who.
    NeedsPerson,
}

/// The actions that put `todo` in `to`, from the column it is in.
pub fn drop_on(todo: &Todo, from: Column, to: Column, today: Date) -> Vec<Move> {
    let id = todo.id.clone();
    if from == to {
        return vec![Move::Stay];
    }
    let reopen = |first: Option<Move>| -> Vec<Move> {
        let mut moves: Vec<Move> = first.into_iter().collect();
        moves.push(Move::Todo(TodoAction::Reopen { id: id.clone() }));
        moves
    };
    match (from, to) {
        (_, Column::Waiting) => vec![Move::NeedsPerson],
        (Column::Done | Column::Cancelled, Column::Open) => reopen(None),
        (Column::Waiting, Column::Open) => vec![Move::Todo(TodoAction::StopWaiting { id })],
        (Column::InProgress, Column::Open) => vec![Move::Stop],
        (Column::Done | Column::Cancelled, Column::InProgress) => {
            let mut moves = reopen(None);
            moves.push(Move::Start(todo.id.clone()));
            moves
        }
        (Column::Waiting, Column::InProgress) => vec![Move::Todo(TodoAction::StopWaiting { id: id.clone() }), Move::Start(id)],
        (_, Column::InProgress) => vec![Move::Start(id)],
        (Column::InProgress, Column::Done) => vec![Move::Stop, Move::Todo(TodoAction::Complete { id, on: today })],
        (_, Column::Done) => vec![Move::Todo(TodoAction::Complete { id, on: today })],
        (Column::InProgress, Column::Cancelled) => vec![Move::Stop, Move::Todo(TodoAction::Cancel { id })],
        (_, Column::Cancelled) => vec![Move::Todo(TodoAction::Cancel { id })],
        (_, Column::Open) => vec![Move::Stay],
    }
}

/// The board: each column with its to-dos, in the list's own order.
pub fn columns<'a>(visible: &[&'a Todo], timers: &TimerLog) -> Vec<(Column, Vec<&'a Todo>)> {
    let mut out: Vec<(Column, Vec<&Todo>)> = COLUMNS.iter().map(|column| (*column, Vec::new())).collect();
    for todo in visible {
        let moving = timers.in_progress(&For::Todo(todo.id.0.clone()));
        let column = column_of(todo, moving);
        if let Some((_, cards)) = out.iter_mut().find(|(have, _)| *have == column) {
            cards.push(*todo);
        }
    }
    out
}

// ── Gestures ────────────────────────────────────────────────────────

/// How far (CSS px) a press travels before it becomes a drag.
pub const LIFT_DISTANCE: f64 = 5.0;

/// A card pressed with a mouse or pen, and where the press began.
#[derive(Debug, Clone, PartialEq)]
pub struct Press {
    pub card: TodoId,
    pub from: Column,
    pub x: f64,
    pub y: f64,
}

impl Press {
    /// Whether the pointer at `(x, y)` has travelled far enough to lift the
    /// card. A press that never travels is a click.
    pub fn lifted_at(&self, x: f64, y: f64) -> bool {
        (x - self.x).hypot(y - self.y) >= LIFT_DISTANCE
    }

    /// What releasing over `over` does: a drop on another column moves the
    /// card; anywhere else it goes back.
    pub fn released_over(&self, lifted: bool, over: Option<Column>) -> Option<(Column, Column)> {
        over.filter(|column| lifted && *column != self.from)
            .map(|column| (self.from, column))
    }
}

/// What a key does on the focused row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Complete, or reopen.
    Toggle,
    /// Start, or stop, the clock on it.
    Track,
    Open,
    DueToday,
    DueTomorrow,
    Priority(Priority),
    /// Shift+arrow on a card: to the next (`1`) or previous (`-1`) column.
    Column(i8),
    Help,
}

/// What `key` means: `x` complete or reopen, `s` start or stop the clock,
/// `e` open, `t` due today, `T` tomorrow, `1`-`4` priority (critical, high,
/// normal, low), Shift+arrows move a card, `?` help.
pub fn key_for(key: &str, shift: bool) -> Option<Key> {
    Some(match (key, shift) {
        ("x", _) => Key::Toggle,
        ("s", _) => Key::Track,
        ("e", _) => Key::Open,
        ("t", _) => Key::DueToday,
        ("T", _) => Key::DueTomorrow,
        ("1", _) => Key::Priority(Priority::Critical),
        ("2", _) => Key::Priority(Priority::High),
        ("3", _) => Key::Priority(Priority::Normal),
        ("4", _) => Key::Priority(Priority::Low),
        ("ArrowLeft", true) => Key::Column(-1),
        ("ArrowRight", true) => Key::Column(1),
        ("?", _) => Key::Help,
        _ => return None,
    })
}

/// A write a key causes on a to-do.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "short-lived values, built and consumed in one gesture")]
pub enum Keyed {
    Todo(TodoAction),
    Track,
    Open,
    Help,
    Moves(Vec<Move>),
}

/// What `key` does to `todo` on `today`.
pub fn apply_key(key: Key, todo: &Todo, moving: bool, today: Date) -> Keyed {
    match key {
        Key::Toggle => Keyed::Todo(todo::click(todo, today)),
        Key::Track => Keyed::Track,
        Key::Open => Keyed::Open,
        Key::Help => Keyed::Help,
        Key::DueToday => Keyed::Todo(TodoAction::SetDue {
            id: todo.id.clone(),
            due: Some(today),
        }),
        Key::DueTomorrow => Keyed::Todo(TodoAction::SetDue {
            id: todo.id.clone(),
            due: today.plus_days(1),
        }),
        Key::Priority(priority) => Keyed::Todo(TodoAction::SetPriority {
            id: todo.id.clone(),
            priority,
        }),
        Key::Column(by) => {
            let from = column_of(todo, moving);
            Keyed::Moves(from.step(by).map_or_else(Vec::new, |to| drop_on(todo, from, to, today)))
        }
    }
}

/// Take back a complete, a won't-do or a delete: put the whole row back as
/// it was.
pub fn undo_for(before: &Todo) -> TodoAction {
    TodoAction::Replace { todo: before.clone() }
}

/// What a finished action says in its toast, or nothing for one that is not
/// worth a toast (and has no Undo).
pub fn toast_for(action: &TodoAction, before: &Todo) -> Option<String> {
    match action {
        TodoAction::Complete { .. } if before.is_open() => Some(format!("Completed: {}", before.title)),
        TodoAction::Cancel { .. } if before.is_open() => Some(format!("Marked won't do: {}", before.title)),
        TodoAction::Delete { .. } => Some(format!("Deleted: {}", before.title)),
        _ => None,
    }
}

// ── Reading a row ───────────────────────────────────────────────────

/// "3d late", "5w late": the age that turns an overdue date into a priority.
pub fn late_label(days: i64) -> String {
    match days {
        0 => "late".to_string(),
        1..=13 => format!("{days}d late"),
        14..=89 => format!("{}w late", days / 7),
        _ => format!("{}mo late", days / 30),
    }
}

/// Whole days past due, none when it is not late or is finished.
pub fn days_late(todo: &Todo, today: Date) -> Option<i64> {
    if !todo.is_open() {
        return None;
    }
    let due = todo.due?;
    (due < today).then(|| today.days_after(due))
}

/// How a due date reads and how loud it is: "Today", "Tomorrow", the weekday
/// within the week, then "Dec 20".
pub fn due_pill(due: Date, today: Date, done: bool) -> (String, &'static str) {
    let days = due.days_after(today);
    let label = match days {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        2..=6 => kit::format::weekday_short(due.weekday()).to_string(),
        _ => kit::format::date_short(due),
    };
    let tone = if done {
        "bg-muted text-muted-foreground"
    } else if days < 0 {
        "bg-rose-500/15 text-rose-400"
    } else if days == 0 {
        "bg-amber-500/15 text-amber-400"
    } else {
        "bg-muted text-muted-foreground"
    };
    (label, tone)
}

/// The priority as a word (`high`).
pub fn priority_word(priority: Priority) -> &'static str {
    match priority {
        Priority::None => "none",
        Priority::Low => "low",
        Priority::Normal => "normal",
        Priority::High => "high",
        Priority::Critical => "critical",
    }
}

/// Pill classes for a priority.
pub fn priority_pill(priority: Priority) -> &'static str {
    match priority {
        Priority::None => "bg-transparent text-muted-foreground border border-border",
        Priority::Low => "bg-slate-700/50 text-slate-200 border border-slate-500",
        Priority::Normal => "bg-sky-700/40 text-sky-100 border border-sky-500",
        Priority::High => "bg-amber-700/50 text-amber-50 border border-amber-400",
        Priority::Critical => "bg-rose-700/60 text-rose-50 border border-rose-400 font-semibold",
    }
}

/// The weekday word of a date, for a header.
pub fn weekday_word(date: Date) -> &'static str {
    match date.weekday() {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// How long a to-do is estimated, as a short word.
pub fn estimate_word(estimate: Duration) -> String {
    kit::format::duration_short(u32::try_from(estimate.as_seconds() / 60).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use time::Instant;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn todo(id: &str, title: &str) -> Todo {
        Todo::new(id, title, Instant(0))
    }

    fn here(location: &str, minute: u16) -> Here {
        Here {
            location: location.into(),
            device: "computer".into(),
            minute,
        }
    }

    fn list(todos: impl IntoIterator<Item = Todo>) -> TodoList {
        TodoList::from_todos(todos)
    }

    const TODAY: &str = "2026-12-11";

    #[test]
    fn the_hidden_note_names_what_and_why() {
        let mut open = todo("a", "a");
        open.contexts.insert("@computer".into());
        let mut done = todo("b", "b");
        done.status = Status::Done;
        let todos = list([open, done]);
        let kept = filter(
            &todos,
            &TimerLog::new(),
            &Filters {
                relevant: false,
                ..Filters::default()
            },
            day(TODAY),
            &here("", 600),
        );
        assert_eq!(kept.shown.len(), 1);
        assert_eq!(kept.held.note().as_deref(), Some("1 done hidden"));
        let all = filter(
            &todos,
            &TimerLog::new(),
            &Filters {
                active: false,
                relevant: false,
                ..Filters::default()
            },
            day(TODAY),
            &here("", 600),
        );
        assert_eq!(all.held.note(), None);
    }

    #[test]
    fn relevant_names_the_contexts_it_holds_back() {
        let mut home = todo("1", "water plants");
        home.contexts.insert("@home".into());
        let mut errand = todo("2", "buy strings");
        errand.contexts.insert("errands".into());
        let mut late = todo("3", "mix");
        late.due = Some(day(TODAY));
        let todos = list([home, errand, late]);
        let seen = filter(&todos, &TimerLog::new(), &Filters::default(), day(TODAY), &here("studio", 600));
        assert_eq!(seen.shown.len(), 1);
        assert_eq!(seen.held.waiting_for, ["@errands", "@home"]);
        assert_eq!(seen.held.note().as_deref(), Some("2 for later or elsewhere"));
        assert_eq!(seen.held.phrase().as_deref(), Some("2 to-dos wait for @errands, @home."));
        let at_home = filter(&todos, &TimerLog::new(), &Filters::default(), day(TODAY), &here("home", 600));
        assert!(at_home.shown.iter().any(|todo| todo.id.0 == "1"), "being at home opens @home");
    }

    #[test]
    fn a_time_window_is_a_gate_and_a_deadline_beats_every_gate() {
        let mut routine = todo("r", "stretch");
        routine.contexts.insert("@morning".into());
        assert!(is_relevant(&routine, false, day(TODAY), &here("", 7 * 60)));
        assert!(!is_relevant(&routine, false, day(TODAY), &here("", 15 * 60)));
        routine.scheduled = Some(day(TODAY));
        assert!(
            !is_relevant(&routine, false, day(TODAY), &here("", 15 * 60)),
            "a plan never overrides"
        );
        routine.due = Some(day(TODAY));
        assert!(
            is_relevant(&routine, false, day(TODAY), &here("", 15 * 60)),
            "a deadline today always shows"
        );
        let mut gated = todo("g", "gated");
        gated.contexts.insert("@home".into());
        assert!(
            is_relevant(&gated, true, day(TODAY), &here("studio", 0)),
            "work in hand shows anywhere"
        );
    }

    #[test]
    fn the_unsorted_go_to_the_triage_strip() {
        let loose = todo("1", "something");
        let mut dated = todo("2", "dated");
        dated.due = Some(day("2026-12-20"));
        let mut filed = todo("3", "filed");
        filed.project = Some(ProjectId("house".into()));
        let todos = list([loose, dated, filed]);
        let seen = filter(&todos, &TimerLog::new(), &Filters::default(), day(TODAY), &here("", 600));
        assert_eq!(seen.triage.iter().map(|todo| todo.id.0.as_str()).collect::<Vec<_>>(), ["1"]);
        assert_eq!(seen.shown.len(), 2);
    }

    #[test]
    fn picks_are_or_within_and_and_across() {
        let mut errand = todo("1", "errand");
        errand.contexts.insert("@errands".into());
        errand.priority = Priority::High;
        let mut home = todo("2", "home");
        home.contexts.insert("@home".into());
        let keys = |todo: &Todo| facet_keys(todo);
        let picks = |picks: &[&str]| picks.iter().map(|pick| pick.to_string()).collect::<BTreeSet<_>>();
        assert!(passes_picks(&keys(&errand), &picks(&["ctx:@errands", "ctx:@home"])));
        assert!(passes_picks(&keys(&home), &picks(&["ctx:@errands", "ctx:@home"])));
        assert!(!passes_picks(&keys(&home), &picks(&["ctx:@home", "pri:high"])), "home is not high");
        assert!(passes_picks(&keys(&errand), &BTreeSet::new()));
        let facets = facets_of(&[&errand, &home], &[]);
        assert_eq!(facets.iter().map(|(title, _)| *title).collect::<Vec<_>>(), ["Context", "Priority"]);
    }

    #[test]
    fn a_card_dropped_on_a_column_does_what_the_column_says() {
        let item = todo("t", "Mix the bridge");
        let today = day(TODAY);
        let id = item.id.clone();
        assert_eq!(
            drop_on(&item, Column::Open, Column::Done, today),
            [Move::Todo(TodoAction::Complete { id: id.clone(), on: today })]
        );
        assert_eq!(
            drop_on(&item, Column::InProgress, Column::Done, today),
            [Move::Stop, Move::Todo(TodoAction::Complete { id: id.clone(), on: today })]
        );
        assert_eq!(
            drop_on(&item, Column::Done, Column::Open, today),
            [Move::Todo(TodoAction::Reopen { id: id.clone() })]
        );
        assert_eq!(drop_on(&item, Column::Open, Column::InProgress, today), [Move::Start(id.clone())]);
        assert_eq!(drop_on(&item, Column::Open, Column::Waiting, today), [Move::NeedsPerson]);
        assert_eq!(
            drop_on(&item, Column::Waiting, Column::Open, today),
            [Move::Todo(TodoAction::StopWaiting { id })]
        );
        assert_eq!(drop_on(&item, Column::Open, Column::Open, today), [Move::Stay]);
    }

    #[test]
    fn a_press_becomes_a_drag_only_after_it_travels() {
        let press = Press {
            card: TodoId("t".into()),
            from: Column::Open,
            x: 100.0,
            y: 100.0,
        };
        assert!(!press.lifted_at(102.0, 103.0), "a click stays a click");
        assert!(press.lifted_at(100.0, 106.0));
        assert_eq!(press.released_over(true, Some(Column::Done)), Some((Column::Open, Column::Done)));
        assert_eq!(press.released_over(true, Some(Column::Open)), None, "dropped where it started");
        assert_eq!(press.released_over(false, Some(Column::Done)), None, "never lifted");
        assert_eq!(press.released_over(true, None), None, "released between columns");
    }

    #[test]
    fn every_key_on_a_row_means_one_thing() {
        let today = day(TODAY);
        let item = todo("t", "Mix");
        let key = |key: &str, shift| key_for(key, shift).map(|key| apply_key(key, &item, false, today));
        assert_eq!(
            key("x", false),
            Some(Keyed::Todo(TodoAction::Complete {
                id: item.id.clone(),
                on: today
            }))
        );
        assert_eq!(
            key("t", false),
            Some(Keyed::Todo(TodoAction::SetDue {
                id: item.id.clone(),
                due: Some(today)
            }))
        );
        assert_eq!(
            key("T", false),
            Some(Keyed::Todo(TodoAction::SetDue {
                id: item.id.clone(),
                due: Some(day("2026-12-12"))
            }))
        );
        assert_eq!(
            key("2", false),
            Some(Keyed::Todo(TodoAction::SetPriority {
                id: item.id.clone(),
                priority: Priority::High
            }))
        );
        assert_eq!(key("s", false), Some(Keyed::Track));
        assert_eq!(key("e", false), Some(Keyed::Open));
        assert_eq!(key("?", false), Some(Keyed::Help));
        assert_eq!(key("ArrowRight", true), Some(Keyed::Moves(vec![Move::Start(item.id.clone())])));
        assert_eq!(key("ArrowRight", false), None, "an arrow alone moves focus, not the card");
        assert_eq!(key("z", false), None);
        let mut done = item.clone();
        done.status = Status::Done;
        assert_eq!(
            apply_key(Key::Toggle, &done, false, today),
            Keyed::Todo(TodoAction::Reopen { id: done.id.clone() })
        );
    }

    #[test]
    fn undo_puts_the_whole_row_back() {
        let mut before = todo("t", "Mix");
        before.priority = Priority::High;
        let action = TodoAction::Complete {
            id: before.id.clone(),
            on: day(TODAY),
        };
        assert_eq!(toast_for(&action, &before).as_deref(), Some("Completed: Mix"));
        assert_eq!(undo_for(&before), TodoAction::Replace { todo: before.clone() });
        assert_eq!(
            toast_for(&TodoAction::Delete { id: before.id.clone() }, &before).as_deref(),
            Some("Deleted: Mix")
        );
        before.status = Status::Done;
        assert_eq!(toast_for(&action, &before), None, "completing what is done says nothing");
    }

    #[test]
    fn lateness_reads_like_a_priority() {
        assert_eq!(
            [0, 3, 14, 100].map(late_label),
            ["late", "3d late", "2w late", "3mo late"].map(String::from)
        );
        let mut item = todo("t", "x");
        item.due = Some(day("2026-12-08"));
        assert_eq!(days_late(&item, day(TODAY)), Some(3));
        item.status = Status::Done;
        assert_eq!(days_late(&item, day(TODAY)), None);
        assert_eq!(due_pill(day(TODAY), day(TODAY), false).0, "Today");
        assert_eq!(due_pill(day("2026-12-13"), day(TODAY), false).0, "Sun");
        assert_eq!(due_pill(day("2026-12-30"), day(TODAY), false).0, "Dec 30");
    }

    #[test]
    fn the_columns_follow_the_status_and_the_clock() {
        let mut working = todo("a", "working");
        let mut waiting = todo("b", "waiting");
        waiting.status = Status::Waiting;
        working.status = Status::Open;
        let idle = todo("c", "idle");
        let log = timer::TimerLog::from_entries([timer::Entry {
            id: timer::EntryId("e".into()),
            start: Instant(0),
            end: None,
            description: String::new(),
            on: For::Todo("a".into()),
            clocked: None,
            project: None,
        }]);
        let all = [&working, &waiting, &idle];
        let board = columns(&all, &log);
        let ids = |column: Column| {
            board
                .iter()
                .find(|(have, _)| *have == column)
                .map(|(_, cards)| cards.iter().map(|todo| todo.id.0.clone()).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        assert_eq!(
            (ids(Column::InProgress), ids(Column::Waiting), ids(Column::Open)),
            (vec!["a".to_string()], vec!["b".to_string()], vec!["c".to_string()])
        );
        assert_eq!(Column::Open.step(-1), None);
        assert_eq!(Column::Open.step(1), Some(Column::InProgress));
    }
}
