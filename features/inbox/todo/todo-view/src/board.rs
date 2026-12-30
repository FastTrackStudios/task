//! The to-do list and board, as plain values: what the chips, the search and
//! the filter sheet hold back, in what order, which column a card is in, what
//! each gesture on a to-do does ([`moves`]) and how it is taken back, when a
//! press becomes a drag, and how a row is read. No screen here, so every rule
//! is a test.
//!
//! Ported from old Task's `task_board.rs`, `task_proto::relevance` (the gates
//! of `@home`, `@evening`), `tasks.rs`' filter facets, `kanban.rs` and the
//! board's key model in `tasks_app.rs`.
//!
//! Decided against: showing one next action per project and folding the rest
//! away. Old Task had given it up too, because work out of sight is work
//! forgotten; a long project folds under its own heading instead.

use std::{cmp::Reverse, collections::BTreeSet};

use people::Person;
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

/// What order the to-dos of a section are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// The oldest date first, then what matters most.
    #[default]
    Date,
    Priority,
    Title,
    /// The newest first.
    Added,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Date, Sort::Priority, Sort::Title, Sort::Added];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Date => "Due date",
            Sort::Priority => "Priority",
            Sort::Title => "Title",
            Sort::Added => "Newest",
        }
    }

    /// How a device remembers it.
    pub fn word(self) -> &'static str {
        match self {
            Sort::Date => "date",
            Sort::Priority => "priority",
            Sort::Title => "title",
            Sort::Added => "added",
        }
    }

    /// The order a device remembered, by due date for a word it doesn't know.
    pub fn from_word(word: &str) -> Sort {
        Sort::ALL.into_iter().find(|sort| sort.word() == word).unwrap_or_default()
    }

    /// Put a section, already by due date, in this order. Equal ones keep
    /// the order they had.
    pub fn arrange(self, todos: &mut [&Todo]) {
        match self {
            Sort::Date => {}
            Sort::Priority => todos.sort_by_key(|todo| todo.priority.rank()),
            Sort::Title => todos.sort_by_key(|todo| todo.title.to_lowercase()),
            Sort::Added => todos.sort_by_key(|todo| Reverse(todo.created)),
        }
    }
}

/// Which to-dos the list is about: the words under a phone's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// All there is to do, by when.
    #[default]
    Active,
    /// What someone else has to answer first.
    Waiting,
    /// What says no day at all.
    Someday,
    /// What is finished.
    Done,
}

impl View {
    pub const ALL: [View; 4] = [View::Active, View::Waiting, View::Someday, View::Done];

    pub fn label(self) -> &'static str {
        match self {
            View::Active => "Active",
            View::Waiting => "Waiting",
            View::Someday => "Someday",
            View::Done => "Done",
        }
    }

    /// How a device remembers it.
    pub fn word(self) -> &'static str {
        match self {
            View::Active => "active",
            View::Waiting => "waiting",
            View::Someday => "someday",
            View::Done => "done",
        }
    }

    /// The one a device remembered, Active for a word it doesn't know.
    pub fn from_word(word: &str) -> View {
        View::ALL.into_iter().find(|view| view.word() == word).unwrap_or_default()
    }

    /// What it says with nothing in it.
    pub fn nothing(self) -> &'static str {
        match self {
            View::Active => "Nothing to do right now",
            View::Waiting => "Waiting for nobody",
            View::Someday => "Nothing left for someday",
            View::Done => "Nothing done yet",
        }
    }
}

/// What the header chips and the filter sheet say. All of it is kept per
/// device (`remember`), so the list is as it was left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filters {
    /// Which to-dos it is about. The board has a column for each instead.
    pub view: View,
    /// Hide what is finished.
    pub active: bool,
    /// Hide what doesn't fit where I am.
    pub relevant: bool,
    pub location: String,
    /// The filter sheet's picks, as `ctx:@home`, `proj:<id>`, `pri:high`.
    pub picks: BTreeSet<String>,
    /// The words typed in the search field.
    pub search: String,
    pub sort: Sort,
}

impl Default for Filters {
    fn default() -> Filters {
        Filters {
            view: View::default(),
            active: true,
            relevant: true,
            location: String::new(),
            picks: BTreeSet::new(),
            search: String::new(),
            sort: Sort::default(),
        }
    }
}

impl Filters {
    /// How many filters narrow the list: the picks, and the search as one.
    pub fn on(&self) -> usize {
        self.picks.len() + usize::from(!self.search.trim().is_empty())
    }

    /// The same with no picks and no search, about the same to-dos: what
    /// Clear does.
    pub fn cleared(&self) -> Filters {
        Filters {
            picks: BTreeSet::new(),
            search: String::new(),
            ..self.clone()
        }
    }

    /// The same with one pick made, or taken back.
    pub fn with_pick(&self, key: &str, on: bool) -> Filters {
        let mut next = self.clone();
        if on {
            next.picks.insert(key.to_string());
        } else {
            next.picks.remove(key);
        }
        next
    }
}

/// The sheet's sections, in order: key prefix and title.
pub const FACET_KINDS: [(&str, &str); 4] = [("proj:", "Project"), ("tag:", "Tag"), ("ctx:", "Context"), ("pri:", "Priority")];

/// The sheet's keys a to-do carries.
pub fn facet_keys(todo: &Todo) -> Vec<String> {
    let mut keys: Vec<String> = todo
        .contexts
        .iter()
        .map(|context| format!("ctx:@{}", context_name(context)))
        .collect();
    keys.extend(todo.tags.iter().map(|tag| format!("tag:{tag}")));
    if let Some(project) = &todo.project {
        keys.push(format!("proj:{}", project.0));
    }
    keys.push(format!("pri:{}", priority_word(todo.priority)));
    keys
}

/// How a pick reads: a project by its name, `@home`, `#bills`, "High".
pub fn pick_label(key: &str, names: &[(ProjectId, String)]) -> String {
    if let Some(id) = key.strip_prefix("proj:") {
        name_in(names, id).unwrap_or("A project that is gone").to_string()
    } else if let Some(tag) = key.strip_prefix("tag:") {
        format!("#{tag}")
    } else if let Some(priority) = key.strip_prefix("pri:") {
        title_case(priority)
    } else {
        key.strip_prefix("ctx:").unwrap_or(key).to_string()
    }
}

fn name_in<'a>(names: &'a [(ProjectId, String)], id: &str) -> Option<&'a str> {
    names.iter().find(|(known, _)| known.0 == id).map(|(_, name)| name.as_str())
}

/// Whether every word typed is somewhere in the to-do: its title and notes,
/// its project, `#tag`, `@context`, or who it waits on.
pub fn has_words(todo: &Todo, project: Option<&str>, search: &str) -> bool {
    let typed = search.to_lowercase();
    if typed.trim().is_empty() {
        return true;
    }
    let mut text = format!("{}\n{}\n{}", todo.title, todo.notes, project.unwrap_or_default());
    for tag in &todo.tags {
        text.push_str(" #");
        text.push_str(tag);
    }
    for context in &todo.contexts {
        text.push_str(" @");
        text.push_str(&context_name(context));
    }
    if let Some(waiting) = &todo.waiting {
        text.push(' ');
        text.push_str(waiting.person.name());
    }
    let text = text.to_lowercase();
    typed.split_whitespace().all(|word| text.contains(word))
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

/// What the sheet offers, from the to-dos there are before its picks narrow
/// them: by name, and the priorities from the most urgent down.
pub fn facets_of(todos: &[&Todo], names: &[(ProjectId, String)]) -> Vec<Facet> {
    let keys: BTreeSet<String> = todos.iter().flat_map(|todo| facet_keys(todo)).collect();
    FACET_KINDS
        .iter()
        .filter_map(|(kind, title)| {
            let mut entries: Vec<(String, String)> = keys
                .iter()
                .filter(|key| key.starts_with(kind))
                .map(|key| (key.clone(), pick_label(key, names)))
                .collect();
            entries.sort_by_key(|(key, label)| {
                let rank = key.strip_prefix("pri:").and_then(Priority::parse).map_or(0, Priority::rank);
                (rank, label.to_lowercase())
            });
            (!entries.is_empty()).then_some((*title, entries))
        })
        .collect()
}

/// `high` as "High".
pub fn title_case(word: &str) -> String {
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

    /// The foot of the list: "2 to-dos wait for @errands, @home". At most
    /// three places are named, so it stays one line.
    pub fn phrase(&self) -> Option<String> {
        if self.elsewhere == 0 {
            return None;
        }
        let what = if self.elsewhere == 1 { "to-do waits" } else { "to-dos wait" };
        let mut places = self.waiting_for.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if self.waiting_for.len() > 3 {
            places.push_str(&format!(" and {} more", self.waiting_for.len() - 3));
        }
        Some(if places.is_empty() {
            format!("{} {what}", self.elsewhere)
        } else {
            format!("{} {what} for {places}", self.elsewhere)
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

/// Apply the view, the chips, the picks and the search to the list. What is
/// searched for is found wherever I am: a search looks past Relevant, and so
/// does every view but Active, which alone is about what to do now.
pub fn filter<'a>(
    todos: &'a TodoList,
    timers: &TimerLog,
    names: &[(ProjectId, String)],
    filters: &Filters,
    today: Date,
    here: &Here,
) -> Visible<'a> {
    let mut held = Held::default();
    let mut waiting_for = BTreeSet::new();
    let mut shown = Vec::new();
    let mut triage = Vec::new();
    let here_and_now = filters.relevant && filters.view == View::Active && filters.search.trim().is_empty();
    for todo in todos.iter() {
        let project = todo.project.as_ref().and_then(|id| name_in(names, &id.0));
        if !passes_picks(&facet_keys(todo), &filters.picks) || !has_words(todo, project, &filters.search) {
            continue;
        }
        let looks_at = match filters.view {
            View::Active => !filters.active || todo.is_open(),
            View::Waiting => todo.status == Status::Waiting,
            View::Someday => todo.is_open() && todo.status != Status::Waiting,
            View::Done => !todo.is_open(),
        };
        if !looks_at {
            held.done += usize::from(filters.view == View::Active);
            continue;
        }
        let moving = timers.in_progress(&For::Todo(todo.id.0.clone()));
        if here_and_now && todo.is_open() && !is_relevant(todo, moving, today, here) {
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

/// Where a to-do just added is to be found, for the line that says it was:
/// the section it is in, or what holds it back.
pub fn landing(todo: &Todo, names: &[(ProjectId, String)], filters: &Filters, today: Date, here: &Here) -> String {
    let project = todo.project.as_ref().and_then(|id| name_in(names, &id.0));
    if !passes_picks(&facet_keys(todo), &filters.picks) || !has_words(todo, project, &filters.search) {
        return "Hidden by the filter".to_string();
    }
    if filters.relevant && filters.search.trim().is_empty() && !is_relevant(todo, false, today, here) {
        let places: Vec<String> = todo.contexts.iter().map(|context| format!("@{}", context_name(context))).collect();
        return format!("Waits for {}", places.join(", "));
    }
    if is_unfiled(todo) {
        return "Unsorted".to_string();
    }
    today::classify(todo, false, today).label().to_string()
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

/// One thing a gesture does. What it asks for is an [`Act`].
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
    /// Waiting needs a person: ask who.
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

/// What a gesture on one to-do asks for: a tap, a key, a pick in its menu or
/// a card let go over a column. [`moves`] says what that does to this one.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Complete, or reopen.
    Toggle,
    /// Start, or stop, the clock on it.
    Track,
    Open,
    Due(Option<Date>),
    Priority(Priority),
    Project(Option<ProjectId>),
    /// Won't do.
    Cancel,
    Delete,
    /// To the next (`1`) or previous (`-1`) column.
    Step(i8),
    To(Column),
    WaitOn(Person),
}

/// What `act` does to `todo` on `today`. One that ends, goes or waits takes
/// its running clock with it, because nobody is working on it any more; and
/// one that is finished opens before it can end the other way, or wait.
/// Opening it in full changes nothing, so it has no moves.
pub fn moves(act: &Act, todo: &Todo, moving: bool, today: Date) -> Vec<Move> {
    let id = todo.id.clone();
    let from = column_of(todo, moving);
    let mut out = match act {
        Act::Toggle => vec![Move::Todo(todo::click(todo, today))],
        Act::Track if moving => vec![Move::Stop],
        Act::Track => drop_on(todo, from, Column::InProgress, today),
        Act::Open => Vec::new(),
        Act::Due(due) => vec![Move::Todo(TodoAction::SetDue { id, due: *due })],
        Act::Priority(priority) => vec![Move::Todo(TodoAction::SetPriority { id, priority: *priority })],
        Act::Project(project) => vec![Move::Todo(TodoAction::SetProject {
            id,
            project: project.clone(),
        })],
        Act::Cancel => drop_on(todo, from, Column::Cancelled, today),
        Act::Delete => vec![Move::Todo(TodoAction::Delete { id })],
        Act::Step(by) => from.step(*by).map_or_else(Vec::new, |to| drop_on(todo, from, to, today)),
        Act::To(to) => drop_on(todo, from, *to, today),
        Act::WaitOn(person) => vec![Move::Todo(TodoAction::WaitOn {
            id,
            person: person.clone(),
            asked_on: today,
        })],
    };
    let ends = |step: &Move| {
        matches!(
            step,
            Move::Todo(TodoAction::Complete { .. } | TodoAction::Cancel { .. } | TodoAction::WaitOn { .. })
        )
    };
    let goes = |step: &Move| matches!(step, Move::Todo(TodoAction::Delete { .. }));
    if !todo.is_open() && out.iter().any(ends) {
        out.insert(0, Move::Todo(TodoAction::Reopen { id: todo.id.clone() }));
    }
    if moving && !out.contains(&Move::Stop) && out.iter().any(|step| ends(step) || goes(step)) {
        out.insert(0, Move::Stop);
    }
    out
}

/// Whether a change from `before` to `after` left the clock running on a
/// to-do nobody works on any more: a subtask that was finished, or went, with
/// its parent. A clock on a to-do this device had not heard of is left alone.
pub fn left_running(before: &TodoList, after: &TodoList, log: &TimerLog) -> bool {
    let Some(For::Todo(id)) = log.running().map(|entry| entry.on) else {
        return false;
    };
    let id = TodoId(id);
    let is_work = |list: &TodoList| list.get(&id).is_some_and(|todo| todo.is_open() && todo.status != Status::Waiting);
    is_work(before) && !is_work(after)
}

/// What `key` asks for on the focused to-do: `x` complete or reopen, `s`
/// start or stop the clock, `e` open, `t` due today, `T` tomorrow, `1`-`4`
/// priority (critical, high, normal, low), Shift+arrows move a card. The
/// keys that are about the page (`j`, `k`, `n`, `?`) are `keys`'.
pub fn key_for(key: &str, shift: bool, today: Date) -> Option<Act> {
    Some(match (key, shift) {
        ("x", _) => Act::Toggle,
        ("s", _) => Act::Track,
        ("e", _) => Act::Open,
        ("t", _) => Act::Due(Some(today)),
        ("T", _) => Act::Due(today.plus_days(1)),
        ("1", _) => Act::Priority(Priority::Critical),
        ("2", _) => Act::Priority(Priority::High),
        ("3", _) => Act::Priority(Priority::Normal),
        ("4", _) => Act::Priority(Priority::Low),
        ("ArrowLeft", true) => Act::Step(-1),
        ("ArrowRight", true) => Act::Step(1),
        _ => return None,
    })
}

/// "Next week": the Monday after today.
pub fn next_monday(today: Date) -> Option<Date> {
    today.plus_days(7 - i64::from(today.weekday().number()))
}

/// Take back a complete, a won't-do or a delete: put the whole row back as
/// it was.
pub fn undo_for(before: &Todo) -> TodoAction {
    TodoAction::Replace { todo: before.clone() }
}

/// Everything `action` changed in `before`, put back: a finished parent took
/// its subtasks along, and an Undo that opened only the parent would lose
/// them. Parents come before their subtasks, which need them there.
pub fn way_back(before: &TodoList, action: &TodoAction) -> Vec<TodoAction> {
    let Ok(after) = before.apply(action) else {
        return Vec::new();
    };
    let mut changed: Vec<&Todo> = before.iter().filter(|todo| after.get(&todo.id) != Some(*todo)).collect();
    changed.sort_by_key(|todo| ancestors(before, todo));
    changed.into_iter().map(undo_for).collect()
}

fn ancestors(list: &TodoList, todo: &Todo) -> usize {
    let mut above = todo.parent.as_ref();
    let mut steps = 0;
    while let Some(parent) = above.and_then(|id| list.get(id)) {
        steps += 1;
        if steps > list.len() {
            break;
        }
        above = parent.parent.as_ref();
    }
    steps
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
        "text-muted-foreground md:bg-muted"
    } else if days < 0 {
        "text-rose-400 md:bg-rose-500/15"
    } else if days == 0 {
        "text-foreground/70 md:bg-amber-500/15 md:text-amber-400"
    } else if days <= 6 {
        "text-foreground/70 md:bg-sky-500/15 md:text-sky-400"
    } else {
        "text-muted-foreground md:bg-muted"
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

/// How a repeat rule reads: "every day", "every 2 weeks", "every Mon". A
/// rule with more to it than that is "repeats".
pub fn repeat_words(rule: &str) -> String {
    let part = |name: &str| {
        rule.split(';')
            .find_map(|piece| piece.split_once('=').filter(|(key, _)| *key == name).map(|(_, value)| value))
    };
    let every: u32 = part("INTERVAL").and_then(|count| count.parse().ok()).unwrap_or(1);
    let days: Option<Vec<&str>> = part("BYDAY").map(|codes| {
        codes
            .split(',')
            .filter_map(Weekday::from_code)
            .map(kit::format::weekday_short)
            .collect()
    });
    if let Some(days) = days.filter(|days| !days.is_empty()) {
        return match (every, days.as_slice()) {
            (1, ["Mon", "Tue", "Wed", "Thu", "Fri"]) => "every weekday".to_string(),
            (1, days) => format!("every {}", days.join(", ")),
            (2, days) => format!("every other {}", days.join(", ")),
            (every, days) => format!("every {every} weeks on {}", days.join(", ")),
        };
    }
    let unit = match part("FREQ") {
        Some("DAILY") => "day",
        Some("WEEKLY") => "week",
        Some("MONTHLY") => "month",
        Some("YEARLY") => "year",
        _ => return "repeats".to_string(),
    };
    if every == 1 {
        format!("every {unit}")
    } else {
        format!("every {every} {unit}s")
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
            &[],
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
            &[],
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
        let seen = filter(&todos, &TimerLog::new(), &[], &Filters::default(), day(TODAY), &here("studio", 600));
        assert_eq!(seen.shown.len(), 1);
        assert_eq!(seen.held.waiting_for, ["@errands", "@home"]);
        assert_eq!(seen.held.note().as_deref(), Some("2 for later or elsewhere"));
        assert_eq!(seen.held.phrase().as_deref(), Some("2 to-dos wait for @errands, @home"));
        let at_home = filter(&todos, &TimerLog::new(), &[], &Filters::default(), day(TODAY), &here("home", 600));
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
        let seen = filter(&todos, &TimerLog::new(), &[], &Filters::default(), day(TODAY), &here("", 600));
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
        let id = || item.id.clone();
        let key = |key: &str, shift| key_for(key, shift, today).map(|act| moves(&act, &item, false, today));
        assert_eq!(
            key("x", false),
            Some(vec![Move::Todo(TodoAction::Complete { id: id(), on: today })])
        );
        assert_eq!(
            key("t", false),
            Some(vec![Move::Todo(TodoAction::SetDue {
                id: id(),
                due: Some(today)
            })])
        );
        assert_eq!(
            key("T", true),
            Some(vec![Move::Todo(TodoAction::SetDue {
                id: id(),
                due: Some(day("2026-12-12"))
            })])
        );
        assert_eq!(
            key("2", false),
            Some(vec![Move::Todo(TodoAction::SetPriority {
                id: id(),
                priority: Priority::High
            })])
        );
        assert_eq!(key("s", false), Some(vec![Move::Start(id())]));
        assert_eq!(key_for("e", false, today), Some(Act::Open));
        assert_eq!(key("ArrowRight", true), Some(vec![Move::Start(id())]));
        assert_eq!(key("ArrowRight", false), None, "an arrow alone moves focus, not the card");
        assert_eq!(key("z", false), None);
        let mut done = item.clone();
        done.status = Status::Done;
        assert_eq!(
            moves(&Act::Toggle, &done, false, today),
            [Move::Todo(TodoAction::Reopen { id: id() })]
        );
    }

    #[test]
    fn what_ends_a_to_do_stops_its_clock_first() {
        let today = day(TODAY);
        let item = todo("t", "Mix");
        let complete = Move::Todo(TodoAction::Complete {
            id: item.id.clone(),
            on: today,
        });
        assert_eq!(moves(&Act::Toggle, &item, true, today), [Move::Stop, complete.clone()]);
        assert_eq!(
            moves(&Act::To(Column::Done), &item, true, today),
            [Move::Stop, complete],
            "and only once"
        );
        assert_eq!(moves(&Act::Track, &item, true, today), [Move::Stop]);
        assert_eq!(moves(&Act::Delete, &item, true, today).len(), 2);
        assert_eq!(
            moves(&Act::Due(None), &item, true, today).len(),
            1,
            "a new date leaves the clock alone"
        );
    }

    #[test]
    fn a_subtask_that_goes_with_its_parent_leaves_no_clock_running() {
        let parent = todo("p", "Plan release");
        let mut part = todo("s", "Write notes");
        part.parent = Some(parent.id.clone());
        let before = list([parent.clone(), part, todo("o", "Other")]);
        let running = |id: &str| {
            TimerLog::from_entries([timer::Entry {
                id: timer::EntryId("e".into()),
                start: Instant(0),
                end: None,
                description: String::new(),
                on: For::Todo(id.into()),
            }])
        };
        let after = before
            .apply(&TodoAction::Complete {
                id: parent.id,
                on: day(TODAY),
            })
            .expect("allowed");
        assert!(left_running(&before, &after, &running("s")));
        assert!(!left_running(&before, &after, &running("o")), "it is still open");
        assert!(!left_running(&before, &after, &running("elsewhere")), "nothing here says it ended");
        assert!(!left_running(&before, &after, &TimerLog::new()));
    }

    #[test]
    fn each_view_is_about_its_own_to_dos() {
        let open = todo("open", "a");
        let mut waits = todo("waits", "b");
        waits.status = Status::Waiting;
        waits.contexts.insert("@home".into());
        let mut elsewhere = todo("elsewhere", "c");
        elsewhere.contexts.insert("@home".into());
        let mut done = todo("done", "d");
        done.status = Status::Done;
        let todos = list([open, waits, elsewhere, done]);
        let seen = |view: View| {
            let filters = Filters {
                view,
                ..Filters::default()
            };
            let seen = filter(&todos, &TimerLog::new(), &[], &filters, day(TODAY), &here("studio", 600));
            let mut ids: Vec<String> = seen.shown.iter().chain(&seen.triage).map(|todo| todo.id.0.clone()).collect();
            ids.sort();
            (ids, seen.held.done, seen.held.elsewhere)
        };
        assert_eq!(seen(View::Active), (vec!["open".to_string()], 1, 2));
        assert_eq!(seen(View::Waiting), (vec!["waits".to_string()], 0, 0), "wherever I am");
        assert_eq!(seen(View::Someday), (vec!["elsewhere".to_string(), "open".to_string()], 0, 0));
        assert_eq!(seen(View::Done), (vec!["done".to_string()], 0, 0));
        assert!(View::ALL.into_iter().all(|view| View::from_word(view.word()) == view));
        assert_eq!(View::from_word("nonsense"), View::Active);
    }

    #[test]
    fn a_finished_one_opens_before_it_ends_another_way_or_waits() {
        let today = day(TODAY);
        let mut item = todo("t", "Mix");
        item.status = Status::Done;
        let id = || item.id.clone();
        assert_eq!(
            moves(&Act::Cancel, &item, false, today),
            [
                Move::Todo(TodoAction::Reopen { id: id() }),
                Move::Todo(TodoAction::Cancel { id: id() })
            ]
        );
        let sam = Person::named("Sam").expect("a name");
        let list = list([item.clone()]);
        let after = moves(&Act::WaitOn(sam), &item, false, today)
            .into_iter()
            .fold(list, |list, step| match step {
                Move::Todo(action) => list.apply(&action).expect("allowed"),
                _ => list,
            });
        assert_eq!(after.get(&item.id).map(|todo| todo.status), Some(Status::Waiting));
    }

    #[test]
    fn undoing_a_parent_brings_its_subtasks_back() {
        let parent = todo("z", "Plan release");
        let mut open = todo("a", "Write notes");
        open.parent = Some(parent.id.clone());
        let mut finished = todo("b", "Pick a date");
        finished.parent = Some(parent.id.clone());
        finished.status = Status::Done;
        let before = list([parent.clone(), open, finished]);
        let actions = [
            TodoAction::Complete {
                id: parent.id.clone(),
                on: day(TODAY),
            },
            TodoAction::Delete { id: parent.id.clone() },
        ];
        for action in actions {
            let after = before.apply(&action).expect("allowed");
            let restored = way_back(&before, &action)
                .iter()
                .try_fold(after, |list, back| list.apply(back))
                .expect("each step is allowed");
            assert_eq!(restored, before, "{action:?}");
        }
    }

    #[test]
    fn a_search_finds_every_word_wherever_i_am() {
        let mut item = todo("1", "Buy strings");
        item.contexts.insert("@out".into());
        item.tags.insert("guitar".into());
        assert!(has_words(&item, Some("Shop run"), "STRINGS shop #guitar @out"));
        assert!(!has_words(&item, None, "strings drums"));
        let todos = list([item, todo("2", "Mix")]);
        let filters = Filters {
            search: "strings".into(),
            ..Filters::default()
        };
        assert_eq!(filters.on(), 1);
        let seen = filter(&todos, &TimerLog::new(), &[], &filters, day(TODAY), &here("home", 600));
        assert_eq!((seen.shown.len(), seen.triage.len()), (1, 0));
        assert_eq!(filters.with_pick("pri:high", true).cleared(), Filters::default());
    }

    #[test]
    fn an_added_to_do_says_where_it_went() {
        let names = [(ProjectId("house".into()), "House".to_string())];
        let at = |todo: &Todo, filters: &Filters| landing(todo, &names, filters, day(TODAY), &here("studio", 600));
        let mut item = todo("1", "Water plants");
        assert_eq!(at(&item, &Filters::default()), "Unsorted");
        item.project = Some(ProjectId("house".into()));
        assert_eq!(at(&item, &Filters::default()), "Anytime");
        assert_eq!(at(&item, &Filters::default().with_pick("pri:high", true)), "Hidden by the filter");
        item.contexts.insert("home".into());
        assert_eq!(at(&item, &Filters::default()), "Waits for @home");
        item.due = Some(day(TODAY));
        assert_eq!(at(&item, &Filters::default()), "Today");
    }

    #[test]
    fn an_order_is_kept_by_its_word_and_ties_stay() {
        assert!(Sort::ALL.into_iter().all(|sort| Sort::from_word(sort.word()) == sort));
        assert_eq!(Sort::from_word("nonsense"), Sort::Date);
        let (mut low, high, mut normal) = (todo("1", "b"), todo("2", "a"), todo("3", "c"));
        low.priority = Priority::Low;
        normal.created = Instant(9);
        let high = Todo {
            priority: Priority::High,
            ..high
        };
        let order = |sort: Sort| {
            let mut all = [&low, &high, &normal];
            sort.arrange(&mut all);
            all.map(|todo| todo.id.0.clone())
        };
        assert_eq!(order(Sort::Date), ["1", "2", "3"]);
        assert_eq!(order(Sort::Priority), ["2", "3", "1"]);
        assert_eq!(order(Sort::Title), ["2", "1", "3"]);
        assert_eq!(order(Sort::Added), ["3", "1", "2"]);
    }

    #[test]
    fn a_repeat_reads_as_words() {
        assert_eq!(repeat_words("FREQ=DAILY"), "every day");
        assert_eq!(repeat_words("FREQ=WEEKLY;INTERVAL=2"), "every 2 weeks");
        assert_eq!(repeat_words("FREQ=WEEKLY;BYDAY=MO"), "every Mon");
        assert_eq!(repeat_words("FREQ=WEEKLY;BYDAY=FR;INTERVAL=2"), "every other Fri");
        assert_eq!(repeat_words("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), "every weekday");
        assert_eq!(repeat_words("FREQ=HOURLY"), "repeats");
    }

    #[test]
    fn next_week_starts_on_monday() {
        assert_eq!(next_monday(day(TODAY)), Some(day("2026-12-14")));
        assert_eq!(next_monday(day("2026-12-14")), Some(day("2026-12-21")), "never today");
    }

    #[test]
    fn many_places_are_named_in_one_line() {
        let held = Held {
            done: 0,
            elsewhere: 6,
            waiting_for: ["@a", "@b", "@c", "@d", "@e"].map(String::from).to_vec(),
        };
        assert_eq!(held.phrase().as_deref(), Some("6 to-dos wait for @a, @b, @c and 2 more"));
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
        }]);
        let column = |todo: &Todo| column_of(todo, log.in_progress(&For::Todo(todo.id.0.clone())));
        assert_eq!(
            [column(&working), column(&waiting), column(&idle)],
            [Column::InProgress, Column::Waiting, Column::Open]
        );
        assert_eq!(Column::Open.step(-1), None);
        assert_eq!(Column::Open.step(1), Some(Column::InProgress));
    }
}
