//! What the projects page says and what a gesture on it sends, worked out
//! from the stores: pure, so every rule here is a test.
//!
//! **One order.** A project's to-dos stand in the order of the to-do list
//! (`today::sort_bucket`: the oldest date first, so what is late leads, then
//! the priority), and the one a row of the list names is the first of them.
//!
//! **One click.** Ticking is `todo::click`, as everywhere; [`ticked`] adds
//! what the page needs around it: the clock to stop first, the words of the
//! toast, and the way back.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use capture_parser::Draft;
use event::{Calendar, EventId, Window};
use kit::{
    check::Edge,
    format::{clock12, date_short, duration_short, weekday_short},
};
use project::{Portfolio, Project, ProjectAction, ProjectId, State};
use time::{Date, DateTime, Duration, Instant, Interval, Rule, TimeOfDay, When, Zone, Zoned, Zones};
use time_report::{Directory, report};
use timer::{Entry, EntryId, For, TimerAction, TimerLog};
use today::sort_bucket;
use todo::{Placed, Priority, Status, Todo, TodoAction, TodoId, TodoList};

/// The stores as last heard.
#[derive(Debug, Clone, Default)]
pub struct Stores {
    pub portfolio: Portfolio,
    pub todos: TodoList,
    pub log: TimerLog,
}

// ── Whose to-do it is ───────────────────────────────────────────────────

/// The project a to-do is in: the one it names, or for a subtask that names
/// none the one its parent is in.
pub fn home<'a>(todos: &'a TodoList, todo: &'a Todo) -> Option<&'a ProjectId> {
    let mut at = todo;
    // Two devices can put to-dos under each other; the count ends that walk.
    for _ in 0..=todos.len() {
        if at.project.is_some() {
            return at.project.as_ref();
        }
        at = todos.get(at.parent.as_ref()?)?;
    }
    None
}

/// Every to-do that is in a project, by its project.
fn by_project(todos: &TodoList) -> BTreeMap<&ProjectId, Vec<&Todo>> {
    let mut out: BTreeMap<&ProjectId, Vec<&Todo>> = BTreeMap::new();
    for todo in todos.iter() {
        if let Some(project) = home(todos, todo) {
            out.entry(project).or_default().push(todo);
        }
    }
    out
}

/// How far a project has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    pub done: usize,
    /// All of them but the cancelled, which nobody has to do.
    pub all: usize,
    /// Open and due before today.
    pub late: usize,
}

impl Tally {
    /// Count `todos` on `today`.
    pub fn of(todos: &[&Todo], today: Date) -> Tally {
        let mut tally = Tally::default();
        for todo in todos {
            tally.done += usize::from(todo.status == Status::Done);
            tally.all += usize::from(todo.status != Status::Cancelled);
            tally.late += usize::from(is_late(todo, today));
        }
        tally
    }

    /// How many are left.
    pub fn open(self) -> usize {
        self.all.saturating_sub(self.done)
    }

    /// The share that is done, in percent: a hundred only when all are, and
    /// something as soon as one is.
    pub fn percent(self) -> usize {
        match (self.done, self.all) {
            (0, _) | (_, 0) => 0,
            (done, all) => (done * 100 / all).clamp(1, 100),
        }
    }
}

fn is_late(todo: &Todo, today: Date) -> bool {
    todo.is_open() && todo.due.is_some_and(|due| due < today)
}

// ── How it looks ────────────────────────────────────────────────────────

/// A project's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Violet,
    Amber,
    Sky,
    Emerald,
    Rose,
    Fuchsia,
    Lime,
    /// Nobody works on it now: on hold, stale or finished.
    Quiet,
}

const TINTS: [Tint; 7] = [
    Tint::Violet,
    Tint::Amber,
    Tint::Sky,
    Tint::Emerald,
    Tint::Rose,
    Tint::Fuchsia,
    Tint::Lime,
];

impl Tint {
    /// The class of something drawn in it (its ring).
    pub fn text(self) -> &'static str {
        match self {
            Tint::Violet => "text-violet-400",
            Tint::Amber => "text-amber-400",
            Tint::Sky => "text-sky-400",
            Tint::Emerald => "text-emerald-400",
            Tint::Rose => "text-rose-400",
            Tint::Fuchsia => "text-fuchsia-400",
            Tint::Lime => "text-lime-400",
            Tint::Quiet => "text-muted-foreground",
        }
    }

    /// The class of something filled with it (its bar).
    pub fn fill(self) -> &'static str {
        match self {
            Tint::Violet => "bg-violet-400",
            Tint::Amber => "bg-amber-400",
            Tint::Sky => "bg-sky-400",
            Tint::Emerald => "bg-emerald-400",
            Tint::Rose => "bg-rose-400",
            Tint::Fuchsia => "bg-fuchsia-400",
            Tint::Lime => "bg-lime-400",
            Tint::Quiet => "bg-muted-foreground",
        }
    }
}

/// The colour of a project: from its id, so it is the same on every device
/// and stays when the project is renamed.
pub fn tint_of(id: &ProjectId, state: State) -> Tint {
    if state != State::Active {
        return Tint::Quiet;
    }
    // FNV-1a: small, and the same on every machine.
    let hash =
        id.0.bytes()
            .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    let at = usize::try_from(hash).unwrap_or_default() % TINTS.len();
    TINTS[at]
}

/// How urgent a circle looks.
fn edge_of(priority: Priority) -> Edge {
    match priority {
        Priority::Critical => Edge::Critical,
        Priority::High => Edge::High,
        Priority::Low => Edge::Low,
        Priority::Normal | Priority::None => Edge::Plain,
    }
}

// ── Words ───────────────────────────────────────────────────────────────

/// A day the way a person says it: "Yesterday", "Today", "Tomorrow", "Fri",
/// then "Jan 15", with its year only when that is far off.
pub fn day_words(day: Date, today: Date) -> String {
    match day.days_after(today) {
        -1 => "Yesterday".to_string(),
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        2..=6 => weekday_short(day.weekday()).to_string(),
        away if day.year() == today.year() || away.abs() < 180 => date_short(day),
        _ => format!("{}, {}", date_short(day), day.year()),
    }
}

/// What a project's dates read as, and whether its target has passed.
pub fn dates_words(start: Option<Date>, target: Option<Date>, today: Date) -> (String, bool) {
    match (start, target) {
        (_, Some(target)) => (day_words(target, today), target < today),
        (Some(start), None) => (format!("From {}", day_words(start, today)), false),
        (None, None) => ("Dates".to_string(), false),
    }
}

/// "1 to-do", "13 to-dos".
fn todos_words(count: usize) -> String {
    if count == 1 {
        "1 to-do".to_string()
    } else {
        format!("{count} to-dos")
    }
}

/// "3 late", or nothing.
fn late_words(late: usize) -> Option<String> {
    (late > 0).then(|| format!("{late} late"))
}

/// "6h 40m this week", or nothing for less than a minute.
pub fn week_words(seconds: i64) -> Option<String> {
    let minutes = u32::try_from(seconds / 60).ok().filter(|minutes| *minutes > 0)?;
    Some(format!("{} this week", duration_short(minutes)))
}

/// The line under the bar: "18 of 31 done · 6h 40m this week".
pub fn progress_words(tally: Tally, week: Option<String>) -> String {
    let done = (tally.all > 0).then(|| format!("{} of {} done", tally.done, tally.all));
    done.into_iter().chain(week).collect::<Vec<_>>().join(" · ")
}

/// What is asked before a project is removed.
pub fn removal_words(todos: usize) -> String {
    match todos {
        0 => "Remove this project?".to_string(),
        1 => "Remove this project? Its to-do stays.".to_string(),
        many => format!("Remove this project? Its {many} to-dos stay."),
    }
}

// ── The list ────────────────────────────────────────────────────────────

/// The groups of the list, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Active,
    OnHold,
    Stale,
    /// Done or cancelled; folded until it is opened.
    Finished,
}

impl Shelf {
    /// Every one, in order.
    pub const ALL: [Shelf; 4] = [Shelf::Active, Shelf::OnHold, Shelf::Stale, Shelf::Finished];

    /// Its heading.
    pub fn label(self) -> &'static str {
        match self {
            Shelf::Active => "Active",
            Shelf::OnHold => "On hold",
            Shelf::Stale => "Stale",
            Shelf::Finished => "Finished",
        }
    }

    /// The one a project of this state is on.
    pub fn of(state: State) -> Shelf {
        match state {
            State::Active => Shelf::Active,
            State::OnHold => Shelf::OnHold,
            State::Stale => Shelf::Stale,
            State::Done | State::Cancelled => Shelf::Finished,
        }
    }
}

/// One project as a row reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: ProjectId,
    pub name: String,
    pub tint: Tint,
    /// How much of its ring is drawn.
    pub percent: usize,
    /// Its next to-do, under its name.
    pub under: Option<String>,
    /// "3 late".
    pub late: Option<String>,
    /// The target day in words, and whether it has passed.
    pub target: Option<(String, bool)>,
    pub open: usize,
}

/// The list: each group that has something, with its rows in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listed {
    pub shelves: Vec<(Shelf, Vec<Row>)>,
}

impl Listed {
    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.shelves.iter().flat_map(|(_, rows)| rows)
    }
}

/// What a group's rows are sorted by: the most late first, then the nearest
/// target, then the name. A finished project has only its name left.
type Place = (Reverse<usize>, bool, Option<Date>, String, ProjectId);

fn row(project: &Project, todos: &[&Todo], running: &TimerLog, today: Date) -> (Place, Row) {
    let (id, state) = (project.id(), project.work.state);
    let tally = Tally::of(todos, today);
    let closed = state.is_closed();
    let late = if closed { 0 } else { tally.late };
    let target = project.work.target.filter(|_| !closed);
    let place = (
        Reverse(late),
        target.is_none(),
        target,
        project.core.name.to_lowercase(),
        id.clone(),
    );
    let row = Row {
        id: id.clone(),
        name: project.core.name.clone(),
        tint: tint_of(id, state),
        percent: tally.percent(),
        under: match state {
            State::Cancelled => Some("Cancelled".to_string()),
            State::Done => None,
            _ => next_of(todos, running).map(|todo| todo.title.clone()),
        },
        late: late_words(late),
        target: target.map(|target| (day_words(target, today), target < today)),
        open: tally.open(),
    };
    (place, row)
}

/// The to-do that comes next in a project: the first open one in the to-do
/// list's order.
fn next_of<'a>(todos: &[&'a Todo], running: &TimerLog) -> Option<&'a Todo> {
    let mut open: Vec<&Todo> = todos.iter().copied().filter(|todo| todo.is_open()).collect();
    sort_bucket(&mut open, running);
    open.first().copied()
}

/// Only what runs now: a log is long, and every to-do asks.
fn running_only(log: &TimerLog) -> TimerLog {
    TimerLog::from_entries(log.running())
}

/// The list on `today`.
pub fn listed(stores: &Stores, today: Date) -> Listed {
    let running = running_only(&stores.log);
    let todos = by_project(&stores.todos);
    let projects = stores.portfolio.list();
    let shelves = Shelf::ALL.into_iter().filter_map(|shelf| {
        let mut rows: Vec<(Place, Row)> = projects
            .iter()
            .filter(|project| Shelf::of(project.work.state) == shelf)
            .map(|project| {
                let theirs = todos.get(project.id()).map(Vec::as_slice).unwrap_or_default();
                row(project, theirs, &running, today)
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let rows: Vec<Row> = rows.into_iter().map(|(_, row)| row).collect();
        (!rows.is_empty()).then_some((shelf, rows))
    });
    Listed {
        shelves: shelves.collect(),
    }
}

/// The project beside the list while none is opened: the first one, and then
/// that one for as long as there is one, so ticking its last late to-do does
/// not put another project under the hand.
pub fn stand_in(kept: Option<&ProjectId>, listed: &Listed) -> Option<ProjectId> {
    let mut rows = listed.rows();
    let first = listed.rows().next();
    rows.find(|row| Some(&row.id) == kept).or(first).map(|row| row.id.clone())
}

// ── One project ─────────────────────────────────────────────────────────

/// Time worked: what is counted already, and since when more is being added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Clocked {
    pub banked: i64,
    pub since: Option<Instant>,
}

impl Clocked {
    /// All of it at `now`, in seconds.
    pub fn seconds(self, now: Instant) -> i64 {
        self.banked + self.since.map_or(0, |since| since.until(now).as_seconds().max(0))
    }
}

/// What stands above a project's to-dos.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub id: ProjectId,
    pub name: String,
    pub state: State,
    pub start: Option<Date>,
    pub target: Option<Date>,
    pub tint: Tint,
    pub tally: Tally,
    /// Since when its own clock runs, when it does.
    pub clock: Option<Instant>,
    /// The time spent in it since Monday, on its to-dos too.
    pub week: Clocked,
}

/// One to-do as a row of a project reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub id: TodoId,
    pub title: String,
    /// How far under its parent it stands: 0 for one on its own.
    pub depth: u8,
    pub done: bool,
    /// Its clock runs.
    pub running: bool,
    pub edge: Edge,
    /// Its day in words, and whether that is a deadline that has passed.
    pub due: Option<(String, bool)>,
    pub repeats: bool,
    /// "Waiting on Sam".
    pub waiting: Option<String>,
}

/// One project in full.
#[derive(Debug, Clone, PartialEq)]
pub struct One {
    pub head: Head,
    /// Dated, urgent or being worked on.
    pub next: Vec<Line>,
    pub anytime: Vec<Line>,
    pub done: Vec<Line>,
}

/// The deepest a subtask is drawn; what is under it stands beside it.
const DEEPEST: u8 = 3;

/// The project `id` in full on `today`; none when there is no such project.
pub fn one(stores: &Stores, id: &ProjectId, today: Date, zone: &Zone, zones: &impl Zones) -> Option<One> {
    let project = stores.portfolio.get(id)?;
    let todos: Vec<&Todo> = stores.todos.iter().filter(|todo| home(&stores.todos, todo) == Some(id)).collect();
    let running = stores.log.running();
    let [next, anytime, done] = groups(&todos, &running_only(&stores.log), today);
    Some(One {
        head: Head {
            id: id.clone(),
            name: project.core.name.clone(),
            state: project.work.state,
            start: project.work.start,
            target: project.work.target,
            tint: tint_of(id, project.work.state),
            tally: Tally::of(&todos, today),
            clock: running
                .filter(|entry| entry.on == For::Project(id.0.clone()))
                .map(|entry| entry.start),
            week: week_of(stores, id, today, zone, zones),
        },
        next,
        anytime,
        done,
    })
}

/// A to-do with what is under it, each with its depth.
type Family<'a> = Vec<(u8, &'a Todo)>;

/// A project's to-dos as Next, Anytime and Done. A family stays in one piece:
/// it is where the most urgent open one of it belongs, and it is done when
/// nothing in it is open, so no open to-do is ever behind the fold of Done.
fn groups(todos: &[&Todo], running: &TimerLog, today: Date) -> [Vec<Line>; 3] {
    let mut next: Vec<(&Todo, Family)> = Vec::new();
    let mut anytime: Vec<(&Todo, Family)> = Vec::new();
    let mut done: Vec<Family> = Vec::new();
    for family in families(todos, running) {
        let mut open: Vec<&Todo> = family.iter().map(|(_, todo)| *todo).filter(|todo| todo.is_open()).collect();
        sort_bucket(&mut open, running);
        match open.first().copied() {
            Some(lead) if open.iter().any(|todo| is_next(todo, running)) => next.push((lead, family)),
            Some(lead) => anytime.push((lead, family)),
            None => done.push(family),
        }
    }
    done.sort_by_cached_key(|family| {
        family
            .first()
            .map(|(_, todo)| (Reverse(todo.completed_on), todo.title.to_lowercase()))
    });
    let lines = |families: Vec<Family>| -> Vec<Line> {
        families
            .into_iter()
            .flatten()
            .map(|(depth, todo)| line(todo, depth, running, today))
            .collect()
    };
    [lines(by_lead(next, running)), lines(by_lead(anytime, running)), lines(done)]
}

/// Whether a to-do says it comes soon: it has a day, it is urgent, or its
/// clock runs.
fn is_next(todo: &Todo, running: &TimerLog) -> bool {
    todo.occurrence_date().is_some()
        || todo.placed.is_some()
        || todo.priority.rank() <= Priority::High.rank()
        || running.in_progress(&For::Todo(todo.id.0.clone()))
}

/// Families in the to-do list's order of their leading to-dos.
fn by_lead<'a>(mut families: Vec<(&'a Todo, Family<'a>)>, running: &TimerLog) -> Vec<Family<'a>> {
    let mut leads: Vec<&Todo> = families.iter().map(|(lead, _)| *lead).collect();
    sort_bucket(&mut leads, running);
    let place: BTreeMap<&TodoId, usize> = leads.iter().enumerate().map(|(at, lead)| (&lead.id, at)).collect();
    families.sort_by_key(|(lead, _)| place.get(&lead.id).copied());
    families.into_iter().map(|(_, family)| family).collect()
}

/// `todos` as families: a to-do whose parent is not among them, with its
/// subtasks under it and theirs under them, the open ones first.
fn families<'a>(todos: &[&'a Todo], running: &TimerLog) -> Vec<Family<'a>> {
    let present: BTreeSet<&TodoId> = todos.iter().map(|todo| &todo.id).collect();
    let mut children: BTreeMap<&TodoId, Vec<&'a Todo>> = BTreeMap::new();
    let mut roots: Vec<&'a Todo> = Vec::new();
    for todo in todos.iter().copied() {
        match todo.parent.as_ref().filter(|parent| present.contains(parent)) {
            Some(parent) => children.entry(parent).or_default().push(todo),
            None => roots.push(todo),
        }
    }
    for under in children.values_mut() {
        sort_bucket(under, running);
        under.sort_by_key(|todo| !todo.is_open());
    }
    let mut seen: BTreeSet<&TodoId> = BTreeSet::new();
    let mut out = Vec::new();
    // The roots; then whatever two devices put under each other, which has
    // none and would be lost.
    for root in roots.into_iter().chain(todos.iter().copied()) {
        let mut family = Vec::new();
        unfold(root, 0, &children, &mut seen, &mut family);
        if !family.is_empty() {
            out.push(family);
        }
    }
    out
}

/// `todo` and everything under it, into `out`, each once.
fn unfold<'a>(
    todo: &'a Todo,
    depth: u8,
    children: &BTreeMap<&TodoId, Vec<&'a Todo>>,
    seen: &mut BTreeSet<&'a TodoId>,
    out: &mut Family<'a>,
) {
    if !seen.insert(&todo.id) {
        return;
    }
    out.push((depth, todo));
    for child in children.get(&todo.id).into_iter().flatten().copied() {
        unfold(child, (depth + 1).min(DEEPEST), children, seen, out);
    }
}

fn line(todo: &Todo, depth: u8, running: &TimerLog, today: Date) -> Line {
    let open = todo.is_open();
    let due = todo.due.map(|due| (day_words(due, today), due < today));
    let planned = todo.scheduled.map(|day| (day_words(day, today), false));
    Line {
        id: todo.id.clone(),
        title: todo.title.clone(),
        depth,
        done: !open,
        running: running.in_progress(&For::Todo(todo.id.0.clone())),
        edge: edge_of(todo.priority),
        due: due.or(planned).filter(|_| open),
        repeats: open && todo.repeat.is_some(),
        waiting: todo.waiting.as_ref().map(|waiting| format!("Waiting on {}", waiting.person.name())),
    }
}

/// The week `today` is in, from Monday; none in a zone nobody knows.
fn week_window(today: Date, zone: &Zone, zones: &impl Zones) -> Option<Interval> {
    let monday = today.plus_days(-i64::from(today.weekday().number()))?;
    let midnight = |day: Date| zones.at_local(zone, DateTime::new(day, TimeOfDay::MIDNIGHT)).map(|at| at.instant);
    Interval::new(midnight(monday)?, midnight(monday.plus_days(7)?)?)
}

/// The time spent in a project this week: on itself and on its to-dos, by the
/// time report's own rule.
fn week_of(stores: &Stores, id: &ProjectId, today: Date, zone: &Zone, zones: &impl Zones) -> Clocked {
    let Some(week) = week_window(today, zone, zones) else {
        return Clocked::default();
    };
    let directory = Directory {
        todo_project: stores
            .todos
            .iter()
            .filter(|todo| home(&stores.todos, todo) == Some(id))
            .map(|todo| (todo.id.0.clone(), id.0.clone()))
            .collect(),
        ..Directory::default()
    };
    let running = stores.log.running();
    // As of the moment the running entry began, so that one counts nothing
    // here and the clock adds it.
    let now = running.as_ref().map_or(week.end, |entry| entry.start);
    let report = report(&stores.log, week, now, zone, zones, &directory);
    Clocked {
        banked: report
            .by_project
            .get(&Some(id.0.clone()))
            .map_or(0, |worked: &Duration| worked.as_seconds()),
        since: running
            .filter(|entry| directory.project_of(&entry.on).as_deref() == Some(id.0.as_str()))
            .map(|entry| entry.start.max(week.start)),
    }
}

// ── In the calendar ─────────────────────────────────────────────────────

/// An event of a project that is coming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coming {
    pub id: String,
    pub title: String,
    /// "Thu, Dec 31, 7 PM to 9 PM · weekly".
    pub at: String,
}

/// How many of a project's events are shown.
pub const COMING: usize = 5;

/// How far ahead they are looked for.
const AHEAD: Duration = Duration(366 * 86_400);

/// The target of the link that puts an event in a project: written like what
/// a timer is for, `project:<id>`.
pub fn link_target(id: &ProjectId) -> String {
    String::from(For::Project(id.0.clone()))
}

/// The next events linked to a project, the soonest first.
pub fn coming(calendar: &Calendar, id: &ProjectId, now: Instant, zone: &Zone, zones: &impl Zones) -> Vec<Coming> {
    let target = link_target(id);
    let linked: BTreeSet<&EventId> = calendar
        .iter()
        .filter(|event| event.links.iter().any(|link| link.target() == target))
        .map(|event| &event.id)
        .collect();
    // Most projects have none, and laying out a year of a calendar is work:
    // only their own events are, with the changed meetings of a series.
    if linked.is_empty() {
        return Vec::new();
    }
    let theirs = Calendar::from_events(
        calendar
            .iter()
            .filter(|event| linked.contains(&event.id) || event.of.as_ref().is_some_and(|of| linked.contains(&of.series)))
            .cloned(),
    );
    let today = local(&Zoned::utc(now), zone, zones).date;
    let window = Window::new(now, now.plus(AHEAD), zone.clone());
    theirs
        .range(zones, &window, &[])
        .into_iter()
        .take(COMING)
        .map(|shown| {
            let repeats = shown
                .series
                .as_ref()
                .and_then(|series| theirs.get(series))
                .and_then(|series| series.recurrence.as_ref())
                .and_then(|recurrence| recurrence.rule())
                .map(Rule::describe);
            let at = when_words(&shown.event.when, today, zone, zones);
            Coming {
                id: shown.id.0,
                title: shown.event.title,
                at: std::iter::once(at).chain(repeats).collect::<Vec<_>>().join(" · "),
            }
        })
        .collect()
}

/// `at` on the wall of whoever looks.
fn local(at: &Zoned, zone: &Zone, zones: &impl Zones) -> DateTime {
    zones.zoned(zone, at.instant).as_ref().unwrap_or(at).local()
}

fn when_words(when: &When, today: Date, zone: &Zone, zones: &impl Zones) -> String {
    let day_of = |day: Date| match day.days_after(today) {
        0 | 1 => day_words(day, today),
        _ => format!("{}, {}", weekday_short(day.weekday()), date_short(day)),
    };
    let clock = |time: TimeOfDay| clock12(u16::from(time.hour()) * 60 + u16::from(time.minute()));
    match when {
        When::AllDay { first, days } => {
            let last = first.plus_days(i64::from(*days) - 1).filter(|last| last > first);
            last.map_or_else(|| day_of(*first), |last| format!("{} to {}", day_of(*first), day_of(last)))
        }
        When::Timed { start, end } => {
            let (start, end) = (local(start, zone, zones), local(end, zone, zones));
            if end <= start {
                format!("{}, {}", day_of(start.date), clock(start.time))
            } else {
                format!("{}, {} to {}", day_of(start.date), clock(start.time), clock(end.time))
            }
        }
    }
}

// ── What a gesture sends ────────────────────────────────────────────────

/// `text` as a name: one line, without spaces around it. None for nothing.
pub fn name_of(text: &str) -> Option<String> {
    let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(name)
}

/// The action that makes a project called `typed`; none for no name.
pub fn created(id: &ProjectId, typed: &str, now: Instant) -> Option<ProjectAction> {
    Some(ProjectAction::Create {
        id: id.clone(),
        name: name_of(typed)?,
        kind: String::new(),
        created: now.0.saturating_mul(1000),
    })
}

/// A name being typed in place, beside what the store says it is. The words
/// are the field's own until they are saved: a name from elsewhere shows in a
/// field nobody touched and leaves one being typed in alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    text: String,
    /// The last name saved from here, or heard.
    saved: String,
    /// The last name heard, so the same news twice changes nothing.
    heard: String,
}

impl Naming {
    /// A field nobody typed in yet, showing the name there is.
    pub fn new(stored: &str) -> Naming {
        Naming {
            text: stored.to_string(),
            saved: stored.to_string(),
            heard: stored.to_string(),
        }
    }

    /// What is in the field.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The person typed: this is in the field now.
    pub fn write(&mut self, text: String) {
        self.text = text;
    }

    /// The store says `stored`. True when the field shows it now.
    pub fn hear(&mut self, stored: &str) -> bool {
        if self.heard == stored {
            return false;
        }
        let untouched = self.text == self.saved;
        self.heard = stored.to_string();
        self.saved = stored.to_string();
        if untouched {
            self.text = stored.to_string();
        }
        untouched
    }

    /// The new name to save, when there is one; it counts as saved from now
    /// on. A field left empty goes back to the name it had.
    pub fn take(&mut self) -> Option<String> {
        self.text = name_of(&self.text).unwrap_or_else(|| self.saved.clone());
        if self.text == self.saved {
            return None;
        }
        self.saved.clone_from(&self.text);
        Some(self.text.clone())
    }

    /// Back to `name`: the typing was given up, or refused.
    pub fn put_back(&mut self, name: &str) {
        self.text = name.to_string();
        self.saved = name.to_string();
    }

    /// The name it had before the typing.
    pub fn saved(&self) -> &str {
        &self.saved
    }
}

/// The states offered, as the chip lists them.
pub const STATES: [State; 5] = [State::Active, State::OnHold, State::Done, State::Cancelled, State::Stale];

/// What a state is called.
pub fn state_name(state: State) -> &'static str {
    match state {
        State::Active => "Active",
        State::OnHold => "On hold",
        State::Done => "Finished",
        State::Cancelled => "Cancelled",
        State::Stale => "Stale",
    }
}

/// The action that puts a project in `state`; none when it is there.
pub fn stated(head: &Head, state: State) -> Option<ProjectAction> {
    (head.state != state).then(|| ProjectAction::SetState {
        id: head.id.clone(),
        state,
    })
}

/// What is said when a project was closed with to-dos open in it: they stay
/// as they are.
pub fn left_open(head: &Head, state: State) -> Option<String> {
    let open = head.tally.open();
    (state.is_closed() && open > 0).then(|| format!("{} still open", todos_words(open)))
}

/// One of a project's two days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Start,
    Target,
}

/// What a date field says: a day, or no day when it was emptied. Nothing at
/// all while a year is still being typed: "2026" goes through "0002".
pub fn picked_day(text: &str) -> Option<Option<Date>> {
    if text.trim().is_empty() {
        return Some(None);
    }
    text.parse::<Date>().ok().filter(|day| day.year() >= 2000).map(Some)
}

/// The action that sets one of the two days and keeps the other; none when it
/// says that already.
pub fn dated(head: &Head, which: Day, day: Option<Date>) -> Option<ProjectAction> {
    let (start, target) = match which {
        Day::Start => (day, head.target),
        Day::Target => (head.start, day),
    };
    ((start, target) != (head.start, head.target)).then(|| ProjectAction::SetDates {
        id: head.id.clone(),
        start,
        target,
    })
}

/// A press on the project's clock: stop it when it runs, else start it,
/// switching from whatever ran.
pub fn clock_pressed(id: &ProjectId, name: &str, running: Option<&Entry>, entry: String, now: Instant) -> TimerAction {
    let on = For::Project(id.0.clone());
    let at = no_sooner(running, now);
    if running.is_some_and(|running| running.on == on) {
        TimerAction::Stop { at }
    } else {
        TimerAction::Switch {
            id: EntryId(entry),
            at,
            description: name.to_string(),
            on,
        }
    }
}

/// `now`, but not before the running entry began (a clock that was set back).
fn no_sooner(running: Option<&Entry>, now: Instant) -> Instant {
    running.map_or(now, |entry| now.max(entry.start))
}

/// What taking a project away does to its to-dos: each that names it is in no
/// project, and stays.
pub fn unfiled(todos: &TodoList, id: &ProjectId) -> Vec<TodoAction> {
    todos
        .iter()
        .filter(|todo| todo.project.as_ref() == Some(id))
        .map(|todo| TodoAction::SetProject {
            id: todo.id.clone(),
            project: None,
        })
        .collect()
}

/// The words of the add line, read like quick add at `wall`. A `+word` is a
/// word here: what is added goes in the project on screen.
pub fn read(words: &str, wall: DateTime) -> Draft {
    capture_parser::parse_known(words, wall, &[])
}

/// A new to-do filed in `project`, in the slot its words named.
pub fn filed(todo: Todo, project: &ProjectId, placed: Option<Placed>) -> Todo {
    Todo {
        project: Some(project.clone()),
        placed,
        ..todo
    }
}

fn priority_name(priority: Priority) -> &'static str {
    match priority {
        Priority::Critical => "Critical",
        Priority::High => "High",
        Priority::Normal => "Normal",
        Priority::Low => "Low",
        Priority::None => "No priority",
    }
}

/// What the add line understood besides the title, as chips.
pub fn understood(draft: &Draft, today: Date) -> Vec<String> {
    let minutes = |length: Duration| u32::try_from(length.as_seconds() / 60).unwrap_or(0);
    let mut chips = Vec::new();
    if let Some(due) = draft.due {
        chips.push(match draft.at {
            Some(at) => format!(
                "{}, {}",
                day_words(due, today),
                clock12(u16::from(at.hour()) * 60 + u16::from(at.minute()))
            ),
            None => day_words(due, today),
        });
    }
    if let Some(length) = draft.length.or(draft.estimate) {
        chips.push(duration_short(minutes(length)));
    }
    if let Some(rule) = draft.repeat.as_ref().and_then(|phrase| Rule::parse(&phrase.rule).ok()) {
        chips.push(rule.describe());
    }
    chips.extend(draft.priority.map(|priority| priority_name(priority).to_string()));
    chips.extend(draft.tags.iter().map(|tag| format!("#{tag}")));
    chips.extend(draft.contexts.iter().map(|context| format!("@{context}")));
    chips
}

/// A click on a to-do's circle, in full.
#[derive(Debug, Clone, PartialEq)]
pub struct Ticked {
    /// Its clock stops first when it is finished.
    pub stop: Option<TimerAction>,
    pub action: TodoAction,
    /// The toast's words and the line under them; opening one again needs none.
    pub said: Option<(String, Option<String>)>,
    /// What Undo does.
    pub back: Vec<TodoAction>,
}

/// What a click on the circle of `id` does; none when there is no such to-do.
pub fn ticked(todos: &TodoList, id: &TodoId, running: Option<&Entry>, today: Date, now: Instant) -> Option<Ticked> {
    let todo = todos.get(id)?;
    let action = todo::click(todo, today);
    let after = todos.apply(&action).ok();
    let its_clock = running.filter(|entry| todo.is_open() && entry.on == For::Todo(id.0.clone()));
    // One that repeats is open again, for its next day.
    let following = after
        .as_ref()
        .and_then(|after| after.get(id))
        .filter(|todo| todo.is_open())
        .and_then(Todo::occurrence_date);
    Some(Ticked {
        stop: its_clock.map(|entry| TimerAction::Stop {
            at: no_sooner(Some(entry), now),
        }),
        said: todo.is_open().then(|| {
            (
                format!("Completed: {}", todo.title),
                following.map(|day| format!("Next one {}", day_words(day, today))),
            )
        }),
        back: after.map(|after| way_back(todos, &after)).unwrap_or_default(),
        action,
    })
}

/// Everything that differs between two lists, put back as it was before: a
/// finished parent took its subtasks along, and an Undo that opened only the
/// parent would lose them. A parent comes before its subtasks, which need it.
fn way_back(before: &TodoList, after: &TodoList) -> Vec<TodoAction> {
    let mut changed: Vec<&Todo> = before.iter().filter(|todo| after.get(&todo.id) != Some(*todo)).collect();
    changed.sort_by_key(|todo| ancestors(before, todo));
    changed.into_iter().map(|todo| TodoAction::Replace { todo: todo.clone() }).collect()
}

fn ancestors(todos: &TodoList, todo: &Todo) -> usize {
    let above = |todo: &Todo| todo.parent.as_ref().and_then(|parent| todos.get(parent));
    std::iter::successors(above(todo), |todo| above(todo)).take(todos.len()).count()
}
