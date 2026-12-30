//! One to-do in full: its words and its subtasks, and a quiet list of
//! everything else it says (status, dates, priority, project, tags, repeat,
//! who it waits on), each opened with a tap.
//!
//! Ported from old Task's `issue_view.rs`, `properties.rs`, `picker.rs`,
//! `detail.rs` and `time.rs`. It follows the live stores, so a change made on
//! another device shows at once and a deleted to-do says it is gone.
//!
//! What a choice does is a pure function: [`crate::board::moves`] for what it
//! shares with a row (completing, the clock, a status), and here for the rest
//! ([`day_choices`], [`Slot`], [`toggle_context`], [`repeating`] and their
//! neighbours). The components draw and send.
//!
//! **Typed words are never lost** ([`Typed`]): they are held outside reactive
//! state, saved when the typing pauses, when the field is left and when the
//! screen goes, and a change from elsewhere never writes over a field that is
//! being typed in.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

use ::link::Link;
use dioxus::prelude::*;
use kit::{
    check::CheckCircle,
    components::Button,
    environment::{Environment, use_environment, use_minute, use_second_tick},
    format::{clock12, date_short, fmt_hms, month_short, weekday_short},
    loaded::{Loaded, use_loaded},
    signals::{set_if_changed, use_feed},
    states::LoadingState,
    toast::{Toasts, use_toasts},
};
use lucide_dioxus::{
    Check, ChevronLeft, ChevronRight, CircleX, CornerLeftUp, Ellipsis, Play, Plus, RotateCcw, SignalHigh, SignalLow, SignalMedium, Square,
    Trash, TriangleAlert, X,
};
use people::{Creator, Person};
use project::{Portfolio, ProjectId, Projects as _};
use time::{Date, DateTime, Duration, Instant, Rule, TimeOfDay, Until, Zone, Zones};
use timer::{For, TimerLog, Timers as _};
use todo::{Anchor, Placed, Priority, Repeat, Status, Todo, TodoAction, TodoError, TodoId, TodoList, Todos as _, Waiting};

use crate::{
    TodoServices,
    add::{todo_of, unknown_project},
    board::{
        Act, COLUMNS, Column, LOCATIONS, Move, column_of, context_name, days_late, due_pill, estimate_word, late_label, moves, next_monday,
        priority_word, repeat_words, title_case,
    },
    list::edge,
    names_of, new_project,
    panel::{Caption, Hairline, Panel, Pick},
    send, track,
};

/// How long typing in the notes pauses before it is saved.
pub const NOTES_PAUSE_MILLIS: u64 = 1500;

/// The estimates offered, in minutes.
pub const ESTIMATE_MINUTES: [i64; 6] = [5, 15, 30, 60, 120, 240];

/// The lengths of a time slot offered, in minutes.
pub const SLOT_MINUTES: [i64; 6] = [15, 30, 60, 90, 120, 180];

/// The repeats offered.
pub const REPEATS: [&str; 6] = [
    "FREQ=DAILY",
    "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
    "FREQ=WEEKLY",
    "FREQ=WEEKLY;INTERVAL=2",
    "FREQ=MONTHLY",
    "FREQ=YEARLY",
];

/// The priorities offered, the most urgent first.
const PRIORITIES: [Priority; 5] = [Priority::Critical, Priority::High, Priority::Normal, Priority::Low, Priority::None];

/// Whether a save scheduled at `ticket` is still the latest typing.
pub fn is_latest(ticket: u64, latest: u64) -> bool {
    ticket == latest
}

// ── Words being typed ───────────────────────────────────────────────

/// The two things of a to-do that are typed in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Notes,
}

impl Part {
    /// What it is called, for a screen reader and while it is empty.
    pub fn label(self) -> &'static str {
        match self {
            Part::Title => "Title",
            Part::Notes => "Notes",
        }
    }

    /// `text` as it is kept: a title is one line (a pasted line break is a
    /// space), notes are kept to the letter. None for a title of nothing.
    pub fn kept(self, text: &str) -> Option<String> {
        match self {
            Part::Title => {
                let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!line.is_empty()).then_some(line)
            }
            Part::Notes => Some(text.to_string()),
        }
    }

    /// The action that saves `text`, typed over `was`: notes written on another
    /// device meanwhile are kept beside these.
    pub fn action(self, id: &TodoId, text: String, was: &str) -> TodoAction {
        match self {
            Part::Title => TodoAction::SetTitle {
                id: id.clone(),
                title: text,
            },
            Part::Notes => TodoAction::SetNotes {
                id: id.clone(),
                notes: text,
                was: Some(was.to_string()),
            },
        }
    }
}

/// A field being typed in, beside what the store says it is. The words are
/// the field's own until they are saved: a change from elsewhere shows in a
/// field nobody touched and leaves one being typed in alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// What is in the field.
    text: String,
    /// The last thing saved from here, or heard.
    saved: String,
    /// The last thing heard, so the same news twice changes nothing.
    heard: String,
}

impl Typed {
    pub fn new(stored: &str) -> Typed {
        Typed {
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

    /// The store says `stored`. True when the field shows it now, false when
    /// it kept what it had.
    pub fn follow(&mut self, stored: &str) -> bool {
        if self.heard == stored {
            return false;
        }
        self.heard = stored.to_string();
        let untouched = self.text == self.saved;
        self.saved = stored.to_string();
        if untouched {
            self.text = stored.to_string();
        }
        untouched
    }

    /// The words not saved yet, counted as saved from now on; none when
    /// there are none. A title of nothing goes back to the one it had.
    pub fn take(&mut self, part: Part) -> Option<String> {
        match part.kept(&self.text) {
            Some(kept) => self.text = kept,
            None => self.text.clone_from(&self.saved),
        }
        if self.text == self.saved {
            return None;
        }
        self.saved.clone_from(&self.text);
        Some(self.text.clone())
    }

    /// The words taken could not be saved: `before` still is what is saved,
    /// so the next try takes them again.
    pub fn not_saved(&mut self, before: String) {
        self.saved = before;
    }
}

/// Save what is typed, if anything is new. What could not be saved is tried
/// again the next time.
fn keep(services: &TodoServices, id: &TodoId, part: Part, typed: &RefCell<Typed>) -> Result<(), TodoError> {
    let before = typed.borrow().saved.clone();
    let unsaved = typed.borrow_mut().take(part);
    let Some(text) = unsaved else {
        return Ok(());
    };
    let done = services.todos.execute(part.action(id, text, &before));
    if done.is_err() {
        typed.borrow_mut().not_saved(before);
    }
    done
}

// ── What the screen shows ───────────────────────────────────────────

/// A subtask, as its row reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Subtask {
    pub id: TodoId,
    pub title: String,
    pub status: Status,
    pub priority: Priority,
    pub due: Option<Date>,
    pub running: bool,
}

/// Everything the screen draws about one to-do, and what its fields offer,
/// computed from the stores.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub todo: Todo,
    /// The to-do it is a part of.
    pub parent: Option<(TodoId, String)>,
    /// Its parts, in the order they were made.
    pub subtasks: Vec<Subtask>,
    /// Since when its clock runs, when it does.
    pub since: Option<Instant>,
    /// The time spent on it, without the stretch running now.
    pub spent: Duration,
    /// The projects it can go in, by name.
    pub projects: Vec<(ProjectId, String)>,
    /// Every tag in use.
    pub tags: Vec<String>,
    /// Every context in use, and the places and devices the list asks about.
    pub contexts: Vec<String>,
    /// Everyone something was waited on for.
    pub people: Vec<Person>,
}

/// What there is to say about `id`; none when there is no such to-do.
pub fn facts(list: &TodoList, log: &TimerLog, portfolio: &Portfolio, id: &TodoId) -> Option<Facts> {
    let todo = list.get(id)?.clone();
    let on = For::Todo(id.0.clone());
    let running = log.running();

    let mut children = list.children(id);
    children.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
    let subtasks = children
        .into_iter()
        .map(|child| Subtask {
            id: child.id.clone(),
            title: child.title.clone(),
            status: child.status,
            priority: child.priority,
            due: child.due,
            running: running.as_ref().is_some_and(|entry| entry.on == For::Todo(child.id.0.clone())),
        })
        .collect();

    let mut tags = BTreeSet::new();
    let mut contexts: BTreeSet<String> = LOCATIONS
        .iter()
        .chain(&["phone", "computer"])
        .map(|name| name.to_string())
        .collect();
    let mut people: Vec<Person> = Vec::new();
    for known in list.iter() {
        tags.extend(known.tags.iter().cloned());
        contexts.extend(known.contexts.iter().map(|context| context_name(context)));
        // Once by name: that is all there is to tell them apart by on screen.
        if let Some(waiting) = &known.waiting
            && !people
                .iter()
                .any(|person| person.name().eq_ignore_ascii_case(waiting.person.name()))
        {
            people.push(waiting.person.clone());
        }
    }
    people.sort_by_key(|person| person.name().to_lowercase());

    Some(Facts {
        parent: todo
            .parent
            .as_ref()
            .and_then(|parent| list.get(parent))
            .map(|parent| (parent.id.clone(), parent.title.clone())),
        subtasks,
        since: running.filter(|entry| entry.on == on).map(|entry| entry.start),
        spent: log
            .iter()
            .filter(|entry| entry.on == on && !entry.is_running())
            .fold(Duration::ZERO, |total, entry| total.plus(entry.length(entry.start))),
        projects: portfolio
            .list()
            .into_iter()
            .filter(|project| !project.work.state.is_closed() || todo.project.as_ref() == Some(project.id()))
            .map(|project| (project.id().clone(), project.core.name.clone()))
            .collect(),
        tags: tags.into_iter().collect(),
        contexts: contexts.into_iter().collect(),
        people,
        todo,
    })
}

/// A priority by name: "High".
fn priority_name(priority: Priority) -> String {
    title_case(priority_word(priority))
}

/// "Dec 11", with its year when that is not this one.
pub fn dated(day: Date, today: Date) -> String {
    if day.year() == today.year() {
        date_short(day)
    } else {
        format!("{}, {}", date_short(day), day.year())
    }
}

/// A day the way a person says it: "Today", "Tomorrow", "Fri", then the date.
pub fn day_words(day: Date, today: Date) -> String {
    match day.days_after(today) {
        0..=6 => due_pill(day, today, false).0,
        _ => dated(day, today),
    }
}

/// "1h 20m of 2h": the time spent, against what was guessed.
pub fn spent_words(spent: Duration, estimate: Option<Duration>) -> String {
    match estimate {
        Some(estimate) => format!("{} of {}", estimate_word(spent), estimate_word(estimate)),
        None => estimate_word(spent),
    }
}

/// How much of the estimate is used up, in percent and never past a hundred,
/// and whether it is over.
pub fn spent_share(spent: Duration, estimate: Option<Duration>) -> Option<(i64, bool)> {
    let estimate = estimate.map(Duration::as_seconds).filter(|seconds| *seconds > 0)?;
    let spent = spent.as_seconds();
    Some(((spent * 100 / estimate).clamp(0, 100), spent > estimate))
}

/// "Created Dec 3 · from Hermes"; one's own say no name.
pub fn made_words(on: Option<Date>, today: Date, creator: &Creator, me: &Creator) -> String {
    let on = on.map(|on| format!("Created {}", dated(on, today)));
    let from = creator
        .name
        .as_ref()
        .filter(|_| creator.key != me.key)
        .map(|name| format!("from {name}"));
    [on, from].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

// ── What a choice does ──────────────────────────────────────────────

/// A line of the property list that opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Status,
    Due,
    Planned,
    Slot,
    Priority,
    Estimate,
    Project,
    Tags,
    Contexts,
    Repeats,
    Waiting,
}

impl Field {
    /// Its name in the list, and over its choices on a phone.
    pub fn label(self) -> &'static str {
        match self {
            Field::Status => "Status",
            Field::Due => "Due",
            Field::Planned => "Planned",
            Field::Slot => "Time slot",
            Field::Priority => "Priority",
            Field::Estimate => "Estimate",
            Field::Project => "Project",
            Field::Tags => "Tags",
            Field::Contexts => "Contexts",
            Field::Repeats => "Repeats",
            Field::Waiting => "Waiting on",
        }
    }

    /// Whether its choices start with a field to type in, which takes the
    /// keys.
    pub fn searches(self) -> bool {
        matches!(self, Field::Project | Field::Tags | Field::Contexts | Field::Waiting)
    }

    /// The line a key opens while nothing is being typed (old Task's keys):
    /// `d` due, `p` priority, `r` project, `l` tags, `w` waiting on.
    pub fn for_key(key: &str) -> Option<Field> {
        Some(match key {
            "d" => Field::Due,
            "p" => Field::Priority,
            "r" => Field::Project,
            "l" => Field::Tags,
            "w" => Field::Waiting,
            _ => return None,
        })
    }
}

/// The columns it can be put in: nothing finished waits on anyone.
pub fn status_choices(todo: &Todo) -> Vec<Column> {
    COLUMNS
        .into_iter()
        .filter(|column| todo.is_open() || *column != Column::Waiting)
        .collect()
}

/// The days offered: today, tomorrow and the coming Monday.
pub fn day_choices(today: Date) -> Vec<(&'static str, Date)> {
    [
        ("Today", Some(today)),
        ("Tomorrow", today.plus_days(1)),
        ("Next week", next_monday(today)),
    ]
    .into_iter()
    .filter_map(|(words, day)| Some((words, day?)))
    .collect()
}

/// What a date field says: a day, or no day when it was emptied. Nothing at
/// all while a year is still being typed: "2026" goes through "0002".
pub fn picked_day(text: &str) -> Option<Option<Date>> {
    if text.trim().is_empty() {
        return Some(None);
    }
    text.parse::<Date>().ok().filter(|day| day.year() >= 2000).map(Some)
}

/// What a time field says, in minutes since midnight.
pub fn picked_minute(text: &str) -> Option<u16> {
    text.parse::<TimeOfDay>().ok().map(minute_of)
}

fn minute_of(time: TimeOfDay) -> u16 {
    u16::from(time.hour()) * 60 + u16::from(time.minute())
}

/// A time slot, as its three fields say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub day: Date,
    /// Minutes since midnight on the person's clock.
    pub minute: u16,
    /// How long, in minutes.
    pub minutes: i64,
}

impl Slot {
    /// The slot a to-do is in, on the clock of `zone`.
    pub fn of(placed: &Placed, zone: &Zone, zones: &impl Zones) -> Slot {
        let start = zones
            .zoned(zone, placed.start.instant)
            .unwrap_or_else(|| placed.start.clone())
            .local();
        Slot {
            day: start.date,
            minute: minute_of(start.time),
            minutes: placed.length.as_seconds() / 60,
        }
    }

    /// The slot offered first: the day it is planned or due (today when that
    /// is past), the next whole hour or nine in the morning, for as long as
    /// it is guessed to take.
    pub fn first(todo: &Todo, now: DateTime) -> Slot {
        let day = todo.scheduled.or(todo.due).filter(|day| *day >= now.date).unwrap_or(now.date);
        let minute = if day == now.date {
            (u16::from(now.time.hour()) + 1).min(23) * 60
        } else {
            9 * 60
        };
        let minutes = todo
            .estimate
            .map(|estimate| estimate.as_seconds() / 60)
            .filter(|minutes| (5..=12 * 60).contains(minutes))
            .unwrap_or(60);
        Slot { day, minute, minutes }
    }

    /// The slot in the calendar of `zone`.
    pub fn placed(self, zone: &Zone, zones: &impl Zones) -> Option<Placed> {
        let time = TimeOfDay::from_seconds(u32::from(self.minute) * 60)?;
        Some(Placed {
            start: zones.at_local(zone, DateTime::new(self.day, time))?,
            length: Duration::minutes(self.minutes),
        })
    }

    /// "Today, 2 PM, 1h".
    pub fn words(self, today: Date) -> String {
        format!(
            "{}, {}, {}",
            day_words(self.day, today),
            clock12(self.minute),
            estimate_word(Duration::minutes(self.minutes))
        )
    }

    /// Its start as a time field takes it: "14:30".
    pub fn starts(self) -> String {
        format!("{:02}:{:02}", self.minute / 60, self.minute % 60)
    }
}

/// The lengths offered, in minutes, with the one that is set among them when
/// it is none of those.
pub fn lengths(offered: &[i64], set: Option<Duration>) -> Vec<i64> {
    let set = set.map(|set| set.as_seconds() / 60).filter(|minutes| *minutes > 0);
    let all: BTreeSet<i64> = offered.iter().copied().chain(set).collect();
    all.into_iter().collect()
}

/// A tap on an estimate: sets it, or clears it when it is the one set.
pub fn estimate_tap(id: &TodoId, set: Option<Duration>, minutes: i64) -> TodoAction {
    let tapped = Duration::minutes(minutes);
    TodoAction::SetEstimate {
        id: id.clone(),
        estimate: (set != Some(tapped)).then_some(tapped),
    }
}

/// A length as it is typed: "45", "45m", "1h 30m", "2d".
pub fn read_length(text: &str, today: Date) -> Option<Duration> {
    let text: String = text.split_whitespace().collect();
    let unit = if text.bytes().all(|byte| byte.is_ascii_digit()) { "m" } else { "" };
    capture_parser::parse(&format!("~{text}{unit}"), today)
        .estimate
        .filter(|length| *length > Duration::ZERO)
}

/// Put a tag on, or take it off, however it was capitalized.
pub fn toggle_tag(todo: &Todo, tag: &str) -> TodoAction {
    let tag = tag.trim().trim_start_matches('#');
    let worn = todo.tags.iter().find(|worn| worn.eq_ignore_ascii_case(tag));
    TodoAction::SetTag {
        id: todo.id.clone(),
        tag: worn.cloned().unwrap_or_else(|| tag.to_string()),
        on: worn.is_none(),
    }
}

/// Put a context on, or take it off. An older app kept them with their `@`,
/// which `SetContext` can't take off, so one written that way is taken off by
/// putting the to-do back without it.
pub fn toggle_context(todo: &Todo, name: &str) -> TodoAction {
    let name = context_name(name);
    let written: Vec<&String> = todo.contexts.iter().filter(|context| context_name(context) == name).collect();
    match written.as_slice() {
        [] => TodoAction::SetContext {
            id: todo.id.clone(),
            context: name,
            on: true,
        },
        [only] if !only.starts_with('@') => TodoAction::SetContext {
            id: todo.id.clone(),
            context: only.to_string(),
            on: false,
        },
        _ => {
            let mut without = todo.clone();
            without.contexts.retain(|context| context_name(context) != name);
            TodoAction::Replace { todo: without }
        }
    }
}

/// `rule` as a repeat, counted the way the one before it was. A first repeat
/// counts from the to-do's day when it has one, and from when it is done when
/// it has none, so nothing undated piles up.
pub fn repeating(before: Option<&Repeat>, dated: bool, rule: &str) -> Option<Repeat> {
    let anchor = match before {
        Some(before) => before.anchor,
        None if dated => Anchor::Scheduled,
        None => Anchor::Completion,
    };
    Repeat::new(rule, anchor).ok()
}

/// A repeat as it is typed: "every 3 days", "3 days", "every other friday".
pub fn read_repeat(text: &str, today: Date) -> Option<Repeat> {
    let read = |text: &str| capture_parser::parse(text, today).repeat;
    let phrase = read(text).or_else(|| read(&format!("every {text}")))?;
    Repeat::new(&phrase.rule, phrase.anchor).ok()
}

/// "1st", "22nd", "13th".
fn nth(day: u8) -> String {
    let ending = match (day % 10, day % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{day}{ending}")
}

/// A repeat in full: what a row says of it ([`repeat_words`]) and what that
/// leaves out: "Every month on the 15th, until Jun 1, 2027".
pub fn repeat_line(repeat: &Repeat) -> String {
    let mut line = title_case(&repeat_words(repeat.rule_text()));
    let Some(rule) = repeat.rule() else {
        return line;
    };
    let counted = |from_the_start: u8, backwards: bool| match (backwards, from_the_start) {
        (false, at) => nth(at),
        (true, 1) => "last".to_string(),
        (true, at) => format!("{} to last", nth(at)),
    };
    let mut days: Vec<String> = rule
        .by_day
        .iter()
        .filter(|day| day.ordinal != 0)
        .map(|day| {
            format!(
                "{} {}",
                counted(day.ordinal.unsigned_abs(), day.ordinal < 0),
                weekday_short(day.weekday)
            )
        })
        .collect();
    // "The 31st, or the last a shorter month has" is written as the days up to
    // it and the last of those: it reads as the one that was meant.
    let month_days = match (rule.by_set_pos.as_slice(), rule.by_month_day.as_slice()) {
        ([-1], [.., last]) => std::slice::from_ref(last),
        (_, all) => all,
    };
    days.extend(month_days.iter().map(|day| {
        let at = counted(day.unsigned_abs(), *day < 0);
        if *day < 0 { format!("{at} day") } else { at }
    }));
    if !days.is_empty() {
        line.push_str(&format!(" on the {}", days.join(", ")));
    }
    if !rule.by_month.is_empty() {
        let months: Vec<&str> = rule.by_month.iter().map(|month| month_short(*month)).collect();
        let word = if days.is_empty() { "in" } else { "of" };
        line.push_str(&format!(" {word} {}", months.join(", ")));
    }
    if let Some(until) = rule.until.and_then(Until::date) {
        line.push_str(&format!(", until {}, {}", date_short(until), until.year()));
    }
    if let Some(count) = rule.count {
        line.push_str(&format!(", {count} times"));
    }
    line
}

/// The person a name means: one waited on before, with their contact, or
/// someone new.
pub fn person_of(people: &[Person], name: &str) -> Option<Person> {
    people
        .iter()
        .find(|person| person.name().eq_ignore_ascii_case(name.trim()))
        .cloned()
        .or_else(|| Person::named(name).ok())
}

/// "since Dec 7, 4d".
pub fn waiting_words(waiting: &Waiting, today: Date) -> String {
    let since = format!("since {}", dated(waiting.asked_on, today));
    match waiting.days(today) {
        0 => since,
        days => format!("{since}, {days}d"),
    }
}

/// `todo` as a part of `parent`: in its project, unless it says another.
pub fn subtask_of(parent: &Todo, mut todo: Todo) -> Todo {
    todo.parent = Some(parent.id.clone());
    todo.project = todo.project.or_else(|| parent.project.clone());
    todo
}

/// Whether a link opens in a browser. Everything else is another app's.
pub fn is_web(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("http://")
}

/// A link as it is typed or pasted: an address, with what to call it after
/// it; or a key or a path, spaces and all.
pub fn read_link(text: &str) -> Option<Link> {
    let text = text.trim();
    match text.split_once(char::is_whitespace) {
        Some((target, label)) if is_web(target) => Link::new(target, label, ""),
        _ => Link::to(text),
    }
    .ok()
}

// ── Finding a choice by typing (old `picker.rs`) ────────────────────

/// How well `typed` matches `name`, the best first: the start of it, the
/// start of a word in it, anywhere in it.
fn match_rank(typed: &str, name: &str) -> Option<u8> {
    let (typed, name) = (typed.trim().to_lowercase(), name.to_lowercase());
    if name.starts_with(&typed) {
        Some(0)
    } else if name.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(&typed)) {
        Some(1)
    } else {
        name.contains(&typed).then_some(2)
    }
}

/// The options, `(id, name)`, that `typed` finds, the best first.
pub fn found(options: &[(String, String)], typed: &str) -> Vec<(String, String)> {
    let mut hits: Vec<(u8, &(String, String))> = options
        .iter()
        .filter_map(|option| match_rank(typed, &option.1).map(|rank| (rank, option)))
        .collect();
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, option)| option.clone()).collect()
}

/// The name of a new one, when `typed` is not one there is.
pub fn new_name(options: &[(String, String)], typed: &str) -> Option<String> {
    let typed = typed.trim();
    let known = options.iter().any(|(_, name)| name.eq_ignore_ascii_case(typed));
    (!typed.is_empty() && !known).then(|| typed.to_string())
}

// ── Doing it ────────────────────────────────────────────────────────

/// Take the steps of a gesture. True when it needs a person named first.
fn go(services: &TodoServices, environment: &Environment, toasts: &mut Toasts, todo: &Todo, steps: Vec<Move>) -> bool {
    let mut needs_person = false;
    for step in steps {
        match step {
            Move::Todo(action) => send(services, environment, toasts, action),
            Move::Start(id) => track(services, environment, &id, &todo.title, false),
            Move::Stop => track(services, environment, &todo.id, &todo.title, true),
            Move::NeedsPerson => needs_person = true,
            Move::Stay => {}
        }
    }
    needs_person
}

/// The stores as last heard, held outside reactive state.
struct Session {
    list: TodoList,
    log: TimerLog,
    portfolio: Portfolio,
}

impl Session {
    fn facts(&self, id: &TodoId) -> Option<Facts> {
        facts(&self.list, &self.log, &self.portfolio, id)
    }
}

// ── The screen ──────────────────────────────────────────────────────

/// One to-do in full, by its id: `on_open` opens another (a subtask, or the
/// to-do it is a part of).
#[component]
pub fn TodoDetail(
    services: TodoServices,
    id: TodoId,
    on_close: EventHandler<()>,
    #[props(default)] on_open: EventHandler<TodoId>,
) -> Element {
    // A list of one, because a key counts only in a list: another to-do is
    // another screen, and what was typed on this one is saved as it goes.
    rsx! {
        for id in [id] {
            OneTodo { key: "{id}", services: services.clone(), id, on_close, on_open }
        }
    }
}

#[component]
fn OneTodo(services: TodoServices, id: TodoId, on_close: EventHandler<()>, on_open: EventHandler<TodoId>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let loaded = use_loaded();
    let session = use_hook(|| {
        Rc::new(RefCell::new(Session {
            list: services.todos.list(),
            log: services.timers.log(),
            portfolio: services.projects.portfolio(),
        }))
    });
    let mut drawn = use_signal(|| session.borrow().facts(&id));
    let mut open = use_signal(|| None::<Field>);

    let redraw = {
        let (session, id) = (session.clone(), id.clone());
        move || {
            let next = session.borrow().facts(&id);
            set_if_changed(&mut drawn, next);
        }
    };
    let (mut on_todos, mut on_timers, mut on_projects) = (redraw.clone(), redraw.clone(), redraw);
    let (todos_session, timers_session, projects_session) = (session.clone(), session.clone(), session);
    let (a, b, c) = (services.clone(), services.clone(), services.clone());
    use_feed(
        move || a.todos.changes(),
        move |list| {
            todos_session.borrow_mut().list = list;
            on_todos();
        },
    );
    use_feed(
        move || b.timers.changes(),
        move |log| {
            timers_session.borrow_mut().log = log;
            on_timers();
        },
    );
    use_feed(
        move || c.projects.changes(),
        move |portfolio| {
            projects_session.borrow_mut().portfolio = portfolio;
            on_projects();
        },
    );

    // The day, not the minute: the screen draws again at midnight only.
    let minute = use_minute();
    let today = use_memo({
        let environment = environment.clone();
        move || {
            let _ = minute();
            environment.today()
        }
    });
    let today = today();

    // A gesture on it, or on one of its subtasks.
    let on_do = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |(id, gesture): (TodoId, Act)| {
            let Some(todo) = services.todos.get(id) else {
                return;
            };
            let running = services.timers.log().in_progress(&For::Todo(todo.id.0.clone()));
            let steps = moves(&gesture, &todo, running, environment.today());
            if go(&services, &environment, &mut toasts, &todo, steps) {
                open.set(Some(Field::Waiting));
            }
        }
    });
    let on_own = use_callback({
        let id = id.clone();
        move |gesture: Act| on_do.call((id.clone(), gesture))
    });
    // A field of it.
    let on_act = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |action: TodoAction| send(&services, &environment, &mut toasts, action)
    });
    let on_add = use_callback({
        let (services, environment, id) = (services.clone(), environment.clone(), id.clone());
        move |words: String| -> bool {
            let Some(parent) = services.todos.get(id.clone()) else {
                return false;
            };
            // The closed ones too: naming one is no reason to make it again.
            let mut known = names_of(&services.projects.portfolio());
            let now = environment.zoned_now();
            let draft = capture_parser::parse_at(&words, now.local());
            if let Some(name) = unknown_project(&draft, &known) {
                let Some(project) = new_project(&services, &environment, &mut toasts, &name) else {
                    return false;
                };
                known.push((project, name));
            }
            let made = todo_of(&draft, &environment.new_id(), &now, services.me.clone(), &known, &environment);
            match services.todos.execute(TodoAction::Add {
                todo: subtask_of(&parent, made),
            }) {
                Ok(()) => true,
                Err(why) => {
                    toasts.show("Could not add that", Some(&why.to_string()), None);
                    false
                }
            }
        }
    });
    let on_link = use_callback({
        let id = id.clone();
        move |(link, on): (Link, bool)| on_act.call(TodoAction::SetLink { id: id.clone(), link, on })
    });

    let Some(facts) = drawn() else {
        return rsx! {
            Missing { loading: loaded == Loaded::Loading, on_close }
        };
    };
    let todo = facts.todo.clone();
    let finished = !todo.is_open();
    let created = environment
        .zoned(&environment.zone(), todo.created)
        .map(|at| at.date())
        .filter(|day| day.year() >= 2000);
    let made = made_words(created, today, &todo.creator, &services.me);
    let keys = move |event: KeyboardEvent| {
        let held = event.modifiers();
        if held.ctrl() || held.meta() || held.alt() || open.peek().is_some() {
            return;
        }
        if event.key() == Key::Named(NamedKey::Escape) {
            event.prevent_default();
            on_close.call(());
        } else if let Some(field) = Field::for_key(&event.key().to_string()) {
            event.prevent_default();
            open.set(Some(field));
        }
    };
    rsx! {
        div {
            class: "mx-auto flex w-full max-w-2xl flex-col pb-8 outline-none lg:max-w-6xl lg:pb-20",
            // A press on nothing leaves a field and keeps the page's keys.
            tabindex: "-1",
            onkeydown: keys,
            header {
                class: "flex h-12 shrink-0 items-center justify-between gap-3 pl-3 pr-5 outline-none md:mt-2 lg:pl-6 lg:pr-8",
                tabindex: "-1",
                // Its keys work from the start, before anything is pressed.
                onmounted: move |mounted: Event<MountedData>| {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                },
                Back { on_close }
                if !finished || facts.since.is_some() {
                    Clock { since: facts.since, on_track: move |()| on_own.call(Act::Track) }
                }
            }
            div { class: "grid grid-cols-1 gap-y-8 px-5 pt-2 lg:grid-cols-[minmax(0,1fr)_17rem] lg:gap-x-12 lg:px-8 lg:pt-4 xl:grid-cols-[minmax(0,1fr)_20rem] xl:gap-x-16",
                div { class: "flex min-w-0 flex-col",
                    if let Some((parent, title)) = facts.parent.clone() {
                        button {
                            r#type: "button",
                            class: "tap mb-3 flex max-w-full items-center gap-1.5 self-start text-[14px] text-muted-foreground hover:text-foreground md:text-[13px]",
                            onclick: move |_| on_open.call(parent.clone()),
                            CornerLeftUp { size: 14 }
                            span { class: "min-w-0 truncate", "{title}" }
                        }
                    }
                    div { class: "flex items-start gap-3",
                        span { class: "flex h-8 items-center md:h-7",
                            CheckCircle {
                                label: if finished { "Reopen" } else { "Complete" },
                                done: finished,
                                running: facts.since.is_some(),
                                edge: edge(todo.priority),
                                on_click: move |()| on_own.call(Act::Toggle),
                            }
                        }
                        Words { services: services.clone(), id: id.clone(), part: Part::Title, stored: todo.title.clone(), finished }
                    }
                    div { class: "mt-4 flex md:pl-[34px]",
                        Words { services: services.clone(), id: id.clone(), part: Part::Notes, stored: todo.notes.clone() }
                    }
                    Subtasks {
                        rows: facts.subtasks.clone(),
                        today,
                        on_tick: move |id: TodoId| on_do.call((id, Act::Toggle)),
                        on_open,
                        on_add,
                    }
                    Links { links: todo.links.clone(), on_link }
                }
                aside { class: "flex min-w-0 flex-col",
                    PropertyList {
                        services: services.clone(),
                        facts,
                        today,
                        open,
                        on_act,
                        on_own,
                        on_delete: move |()| {
                            on_own.call(Act::Delete);
                            on_close.call(());
                        },
                    }
                    if !made.is_empty() {
                        p { class: "pt-4 text-[13px] text-muted-foreground/70", "{made}" }
                    }
                }
            }
        }
    }
}

/// What stands here while there is no such to-do: it may still be on its way.
#[component]
fn Missing(loading: bool, on_close: EventHandler<()>) -> Element {
    rsx! {
        div { class: "mx-auto flex w-full max-w-2xl flex-col pb-8 lg:max-w-6xl",
            header { class: "flex h-12 shrink-0 items-center pl-3 pr-5 md:mt-2 lg:pl-6 lg:pr-8",
                Back { on_close }
            }
            div { class: "px-5 pt-2 lg:px-8",
                if loading {
                    LoadingState { rows: 3 }
                } else {
                    p { class: "py-24 text-center text-[15px] text-muted-foreground", "That to-do is gone." }
                }
            }
        }
    }
}

#[component]
fn Back(on_close: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-11 items-center gap-0.5 rounded-full pr-3 text-[16px] font-medium text-muted-foreground active:text-foreground md:min-h-9 md:text-[14px] md:hover:text-foreground",
            onclick: move |_| on_close.call(()),
            ChevronLeft { size: 22 }
            "Back"
        }
    }
}

/// Starts and stops the clock on it, and shows it running.
#[component]
fn Clock(since: Option<Instant>, on_track: EventHandler<()>) -> Element {
    let running = since.is_some();
    let words = if running { "Stop the clock" } else { "Start the clock" };
    rsx! {
        button {
            r#type: "button",
            class: if running {
                "flex h-11 shrink-0 items-center gap-2 text-[17px] font-semibold text-sky-400 active:opacity-60 md:h-9 md:rounded-full md:bg-sky-500/15 md:px-4 md:text-[13px]"
            } else {
                "flex h-11 shrink-0 items-center gap-2 text-[17px] font-medium text-foreground/70 active:opacity-60 md:h-9 md:rounded-full md:bg-foreground/[0.06] md:px-4 md:text-[13px] md:font-semibold md:text-foreground md:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.08)] md:hover:bg-foreground/10"
            },
            aria_label: "{words}",
            title: "{words}",
            onclick: move |_| on_track.call(()),
            if let Some(since) = since {
                Square { size: 13, fill: "currentColor" }
                Elapsed { since }
            } else {
                Play { size: 18 }
                span { class: "md:hidden", "Start" }
                span { class: "hidden md:inline", "{words}" }
            }
        }
    }
}

/// The running time: the one thing here that draws again every second.
#[component]
fn Elapsed(since: Instant) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let clock = fmt_hms(since.until(environment.now()).as_seconds());
    rsx! {
        span { class: "tabular-nums", "{clock}" }
    }
}

/// Put the focus on something drawn. A field is left by putting it on what is
/// around the field: with it on nothing, the page would hear no key.
fn focus(at: &Signal<Option<Rc<MountedData>>>) {
    let at = at.peek().clone();
    if let Some(at) = at {
        spawn(async move {
            let _ = at.set_focus(true).await;
        });
    }
}

const TITLE_LOOK: &str = "text-[26px] font-bold leading-8 md:text-[22px] md:font-semibold md:leading-7 tracking-[-0.01em]";
const NOTES_LOOK: &str = "min-h-12 text-[17px] md:min-h-20 leading-6 md:text-[15px]";

/// The title or the notes, typed in place. The field is not drawn again for a
/// letter typed in it: on a phone's webview each letter goes to Rust and back,
/// and writing the field again would take back what was typed meanwhile. What
/// grows with the words is [`Mirror`], behind it.
#[component]
fn Words(services: TodoServices, id: TodoId, part: Part, stored: String, #[props(default)] finished: bool) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let typed = use_hook(|| Rc::new(RefCell::new(Typed::new(&stored))));
    let ticket = use_hook(|| Rc::new(Cell::new(0u64)));
    let mut mirror = use_signal(|| stored.clone());
    let mut again = use_signal(|| 0u32);
    let mut around = use_signal(|| None::<Rc<MountedData>>);
    // Drawn again when the words were put right on leaving (a title trimmed).
    let _ = again();
    if typed.borrow_mut().follow(&stored) {
        set_if_changed(&mut mirror, stored.clone());
    }
    use_drop({
        let (services, id, typed) = (services.clone(), id.clone(), typed.clone());
        move || {
            let _ = keep(&services, &id, part, &typed);
        }
    });

    let save = {
        let (services, id, typed) = (services.clone(), id.clone(), typed.clone());
        move || {
            if let Err(why) = keep(&services, &id, part, &typed) {
                toasts.show("Could not save that", Some(&why.to_string()), None);
            }
            let now = typed.borrow().text().to_string();
            set_if_changed(&mut mirror, now);
            again += 1;
        }
    };
    let (mut on_leave, mut on_enter) = (save.clone(), save);
    let on_input = {
        let (services, id, typed) = (services.clone(), id.clone(), typed.clone());
        move |event: FormEvent| {
            let text = event.value();
            typed.borrow_mut().write(text.clone());
            mirror.set(text);
            // A title half typed is not one; it is saved on leaving it.
            if part != Part::Notes {
                return;
            }
            let mine = ticket.get() + 1;
            ticket.set(mine);
            let (services, id, typed) = (services.clone(), id.clone(), typed.clone());
            let (ticket, environment) = (ticket.clone(), environment.clone());
            spawn(async move {
                environment.sleep_millis(NOTES_PAUSE_MILLIS).await;
                if is_latest(mine, ticket.get()) {
                    let _ = keep(&services, &id, part, &typed);
                }
            });
        }
    };

    let look = match part {
        Part::Title => TITLE_LOOK,
        Part::Notes => NOTES_LOOK,
    };
    let tone = if finished {
        "text-muted-foreground line-through"
    } else {
        "text-foreground"
    };
    let text = typed.borrow().text().to_string();
    rsx! {
        div {
            class: "grid min-w-0 flex-1 grid-cols-1 outline-none",
            tabindex: "-1",
            onmounted: move |mounted: Event<MountedData>| around.set(Some(mounted.data())),
            Mirror { text: mirror, look }
            textarea {
                class: "col-start-1 row-start-1 w-full min-w-0 resize-none overflow-hidden whitespace-pre-wrap break-words bg-transparent outline-none placeholder:text-muted-foreground/70 {look} {tone}",
                rows: "1",
                aria_label: "{part.label()}",
                placeholder: "{part.label()}",
                "enterkeyhint": if part == Part::Title { "done" } else { "enter" },
                value: "{text}",
                oninput: on_input,
                onfocusout: move |_| on_leave(),
                onkeydown: move |event: KeyboardEvent| {
                    // Letters typed here are words, not the page's keys.
                    event.stop_propagation();
                    let key = event.key();
                    let done = key == Key::Named(NamedKey::Escape) || (part == Part::Title && key == Key::Named(NamedKey::Enter));
                    if done && !event.is_composing() {
                        event.prevent_default();
                        on_enter();
                        focus(&around);
                    }
                },
            }
        }
    }
}

/// The same words, unseen, in the same place: they give the field its height,
/// in every browser.
#[component]
fn Mirror(text: Signal<String>, look: &'static str) -> Element {
    rsx! {
        div { class: "invisible col-start-1 row-start-1 min-w-0 whitespace-pre-wrap break-words {look}", aria_hidden: "true", "{text} " }
    }
}

/// A line to type a new thing in. Enter hands it over and leaves the line
/// empty and still focused, for the next one; a line refused keeps its words.
#[component]
fn AddLine(
    placeholder: String,
    /// Hand it over on leaving the line too, so nothing half done is lost.
    #[props(default)]
    on_leaving: bool,
    /// Whether it was taken.
    on_enter: Callback<String, bool>,
) -> Element {
    let mut text = use_signal(String::new);
    let mut refused = use_signal(|| false);
    let mut around = use_signal(|| None::<Rc<MountedData>>);
    // The screen can go while the line still has the keys (a swipe back).
    use_drop(move || {
        let words = text.peek().trim().to_string();
        if on_leaving && !words.is_empty() {
            on_enter.call(words);
        }
    });
    let mut enter = move || {
        let words = text.peek().trim().to_string();
        if words.is_empty() {
            return;
        }
        let taken = on_enter.call(words);
        if taken {
            text.set(String::new());
        }
        set_if_changed(&mut refused, !taken);
    };
    let tone = if refused() { "text-rose-400" } else { "text-foreground" };
    rsx! {
        label {
            class: "flex min-h-11 items-center gap-3 text-muted-foreground outline-none md:min-h-9",
            tabindex: "-1",
            onmounted: move |mounted: Event<MountedData>| around.set(Some(mounted.data())),
            span { class: "flex w-[22px] shrink-0 justify-center", Plus { size: 16 } }
            input {
                r#type: "text",
                class: "min-h-11 min-w-0 flex-1 bg-transparent text-[16px] outline-none placeholder:text-muted-foreground md:min-h-9 md:text-[14px] {tone}",
                placeholder: "{placeholder}",
                aria_label: "{placeholder}",
                "enterkeyhint": "done",
                value: "{text}",
                oninput: move |event: FormEvent| {
                    text.set(event.value());
                    set_if_changed(&mut refused, false);
                },
                onfocusout: move |_| {
                    if on_leaving {
                        enter();
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    // Enter and Escape while a word is composed are the
                    // composing's own.
                    if event.is_composing() {
                        event.stop_propagation();
                        return;
                    }
                    let key = event.key();
                    // Escape in a panel is the panel's; on the page it only
                    // leaves the line.
                    if key == Key::Named(NamedKey::Escape) && !on_leaving {
                        return;
                    }
                    event.stop_propagation();
                    if key == Key::Named(NamedKey::Escape) {
                        focus(&around);
                    } else if key == Key::Named(NamedKey::Enter) {
                        event.prevent_default();
                        enter();
                    }
                },
            }
        }
    }
}

/// Its parts: how many are done, each with its circle, and a line to add one.
#[component]
fn Subtasks(
    rows: Vec<Subtask>,
    today: Date,
    on_tick: EventHandler<TodoId>,
    on_open: EventHandler<TodoId>,
    on_add: Callback<String, bool>,
) -> Element {
    let all = rows.len();
    let done = rows.iter().filter(|row| row.status.is_terminal()).count();
    rsx! {
        section { class: "mt-6 flex flex-col",
            div { class: "mb-1 flex items-center gap-2 text-[15px] text-foreground/50 md:border-b md:border-border/60 md:pb-2 md:text-[13px] md:text-muted-foreground",
                h2 { class: "font-semibold md:font-medium", "Subtasks" }
                if all > 0 {
                    span { class: "tabular-nums text-foreground/35 md:text-muted-foreground", "{done} of {all}" }
                }
            }
            for row in rows {
                SubtaskRow { key: "{row.id}", row, today, on_tick, on_open }
            }
            AddLine { placeholder: "Add a subtask", on_leaving: true, on_enter: on_add }
        }
    }
}

#[component]
fn SubtaskRow(row: Subtask, today: Date, on_tick: EventHandler<TodoId>, on_open: EventHandler<TodoId>) -> Element {
    let done = row.status.is_terminal();
    let tone = if done {
        "text-muted-foreground line-through"
    } else {
        "text-foreground"
    };
    let due = row.due.map(|due| (day_words(due, today), due_pill(due, today, done).1));
    let label = if done {
        format!("Reopen {}", row.title)
    } else {
        format!("Complete {}", row.title)
    };
    let (ticked, opened) = (row.id.clone(), row.id.clone());
    rsx! {
        div { class: "flex min-h-[54px] items-center gap-3.5 md:min-h-9 md:gap-3",
            CheckCircle {
                label,
                done,
                running: row.running,
                edge: edge(row.priority),
                on_click: move |()| on_tick.call(ticked.clone()),
            }
            button {
                r#type: "button",
                class: "-mr-5 flex min-h-[54px] min-w-0 flex-1 items-center gap-2 border-b border-foreground/7 py-1 pr-5 text-left text-[17px] active:bg-foreground/5 md:mr-0 md:min-h-9 md:rounded-lg md:border-0 md:pr-0 md:text-[14px] md:hover:bg-accent/50",
                onclick: move |_| on_open.call(opened.clone()),
                span { class: "line-clamp-2 min-w-0 flex-1 break-words {tone}", "{row.title}" }
                if let Some((words, pill)) = due {
                    span { class: "shrink-0 text-[14px] md:rounded-full md:px-2 md:py-0.5 md:text-xs {pill}", "{words}" }
                }
                span { class: "shrink-0 text-muted-foreground/50", ChevronRight { size: 16 } }
            }
        }
    }
}

/// What it is about: each link opens where it leads, or can be taken off.
#[component]
fn Links(links: Vec<Link>, on_link: EventHandler<(Link, bool)>) -> Element {
    let some = !links.is_empty();
    rsx! {
        section { class: if some { "mt-6 flex flex-col" } else { "flex flex-col" },
            if some {
                h2 { class: "mb-1 text-[15px] font-semibold text-foreground/50 md:border-b md:border-border/60 md:pb-2 md:text-[13px] md:font-medium md:text-muted-foreground", "Links" }
            }
            for (at, link) in links.into_iter().enumerate() {
                LinkRow { key: "{at}", link, on_link }
            }
            AddLine {
                placeholder: "Add a link",
                on_leaving: true,
                on_enter: move |text: String| -> bool {
                    let link = read_link(&text);
                    let read = link.is_some();
                    if let Some(link) = link {
                        on_link.call((link, true));
                    }
                    read
                },
            }
        }
    }
}

#[component]
fn LinkRow(link: Link, on_link: EventHandler<(Link, bool)>) -> Element {
    let shown = link.shown().to_string();
    let relation = link.relation().to_string();
    let target = link.target().to_string();
    rsx! {
        div { class: "flex min-h-11 items-center gap-2 text-[16px] md:min-h-9 md:text-[14px]",
            if is_web(&target) {
                a {
                    class: "flex min-h-11 min-w-0 flex-1 items-center text-primary md:min-h-9 md:hover:underline",
                    href: "{target}",
                    target: "_blank",
                    rel: "noopener noreferrer",
                    span { class: "min-w-0 truncate", "{shown}" }
                }
            } else {
                span { class: "min-w-0 flex-1 truncate text-foreground", title: "{target}", "{shown}" }
            }
            if !relation.is_empty() {
                span { class: "shrink-0 text-[13px] text-muted-foreground", "{relation}" }
            }
            button {
                r#type: "button",
                class: "tap flex size-7 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:text-foreground active:bg-foreground/10",
                aria_label: "Remove {shown}",
                onclick: move |_| on_link.call((link.clone(), false)),
                X { size: 15 }
            }
        }
    }
}

// ── The property list ───────────────────────────────────────────────

/// A mark for a priority: an alert, or bars as high as it is.
fn priority_mark(priority: Priority) -> Element {
    match priority {
        Priority::Critical => rsx! {
            span { class: "text-rose-400", TriangleAlert { size: 15 } }
        },
        Priority::High => rsx! {
            span { class: "text-amber-400", SignalHigh { size: 15 } }
        },
        Priority::Normal => rsx! {
            span { class: "text-foreground/70", SignalMedium { size: 15 } }
        },
        Priority::Low => rsx! {
            span { class: "text-sky-400", SignalLow { size: 15 } }
        },
        Priority::None => rsx! {
            span { class: "text-muted-foreground", Ellipsis { size: 15 } }
        },
    }
}

/// Everything about it but its words, a line each: how it stands, when it is,
/// where it belongs. What is not set says so quietly.
#[component]
fn PropertyList(
    services: TodoServices,
    facts: Facts,
    today: Date,
    open: Signal<Option<Field>>,
    on_act: EventHandler<TodoAction>,
    on_own: EventHandler<Act>,
    on_delete: EventHandler<()>,
) -> Element {
    let on_done = use_callback(move |()| {
        let mut open = open;
        open.set(None);
    });
    let Facts {
        todo,
        since,
        spent,
        projects,
        tags,
        contexts,
        people,
        ..
    } = facts;
    let finished = !todo.is_open();
    let history = todo.completed.last().map(|last| {
        let times = todo.completed.len();
        let word = if times == 1 { "time" } else { "times" };
        format!("{times} {word}, last {}", dated(*last, today))
    });
    rsx! {
        div { class: "flex flex-col divide-y divide-foreground/7 md:-mx-2 lg:divide-y-0",
            Standing { todo: todo.clone(), running: since.is_some(), people, today, open, on_act, on_own, on_done }
            Dates { todo: todo.clone(), today, open, on_act, on_done }
            Belonging { services, todo: todo.clone(), projects, tags, contexts, open, on_act, on_done }
            if since.is_some() || spent > Duration::ZERO {
                Spent { spent, since, estimate: todo.estimate }
            }
            if let Some(history) = history {
                Plain { name: "Done", "{history}" }
            }
            div { class: "flex flex-col divide-y divide-foreground/7 md:flex-row md:gap-1 md:divide-y-0 md:pt-3",
                button {
                    r#type: "button",
                    class: FOOT,
                    onclick: move |_| on_own.call(if finished { Act::Toggle } else { Act::Cancel }),
                    if finished {
                        RotateCcw { size: 15 }
                        "Reopen"
                    } else {
                        CircleX { size: 15 }
                        "Won't do"
                    }
                }
                button {
                    r#type: "button",
                    class: "{FOOT} text-rose-400",
                    onclick: move |_| on_delete.call(()),
                    Trash { size: 15 }
                    "Delete"
                }
            }
        }
    }
}

/// How it stands: its status, who it waits on, how much it matters and how
/// long it should take.
#[component]
fn Standing(
    todo: Todo,
    running: bool,
    people: Vec<Person>,
    today: Date,
    open: Signal<Option<Field>>,
    on_act: EventHandler<TodoAction>,
    on_own: EventHandler<Act>,
    on_done: EventHandler<()>,
) -> Element {
    let id = todo.id.clone();
    let column = column_of(&todo, running);
    let waiting = todo
        .waiting
        .as_ref()
        .map(|waiting| (waiting.person.name().to_string(), waiting_words(waiting, today)));
    let asked = todo.waiting.as_ref().map(|waiting| waiting.asked_on);
    let known = same(people.iter().map(|person| person.name().to_string()));
    let wait_on = {
        let now = todo.waiting.clone();
        move |name: String| {
            // Picking the one it waits on keeps the day they were asked.
            if let Some(person) = person_of(&people, &name)
                && now.as_ref().is_none_or(|now| now.person != person)
            {
                on_own.call(Act::WaitOn(person));
            }
        }
    };
    let set_asked = {
        let (id, waiting) = (id.clone(), todo.waiting.clone());
        move |day: Option<Date>| {
            if let (Some(asked_on), Some(waiting)) = (day, waiting.clone()) {
                on_act.call(TodoAction::WaitOn {
                    id: id.clone(),
                    person: waiting.person,
                    asked_on,
                });
            }
        }
    };
    let stop_waiting = {
        let id = id.clone();
        move |()| {
            on_act.call(TodoAction::StopWaiting { id: id.clone() });
            on_done.call(());
        }
    };
    let tap_estimate = {
        let (id, set) = (id.clone(), todo.estimate);
        move |minutes: i64| on_act.call(estimate_tap(&id, set, minutes))
    };
    let type_estimate = {
        let id = id.clone();
        move |text: String| -> bool {
            let estimate = read_length(&text, today);
            if estimate.is_some() {
                on_act.call(TodoAction::SetEstimate { id: id.clone(), estimate });
                on_done.call(());
            }
            estimate.is_some()
        }
    };
    rsx! {
        Property {
            field: Field::Status,
            open,
            value: rsx! {
                span { class: "size-2 shrink-0 rounded-full {column.dot()}" }
                "{column.label()}"
            },
            for to in status_choices(&todo) {
                Choice {
                    key: "{to.label()}",
                    label: to.label(),
                    on: to == column,
                    lead: rsx! {
                        span { class: "size-2 rounded-full {to.dot()}" }
                    },
                    on_pick: move |()| {
                        on_done.call(());
                        on_own.call(Act::To(to));
                    },
                }
            }
        }
        if todo.is_open() {
            Property {
                field: Field::Waiting,
                open,
                quiet: waiting.is_none(),
                value: rsx! {
                    if let Some((name, since)) = waiting.clone() {
                        span { class: "text-amber-400", "{name}" }
                        span { class: "text-muted-foreground", "{since}" }
                    } else {
                        "Nobody"
                    }
                },
                Finder {
                    placeholder: "Who",
                    options: known,
                    picked: waiting.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(),
                    on_pick: wait_on.clone(),
                    on_make: wait_on,
                    on_done,
                }
                if waiting.is_some() {
                    Hairline {}
                    DayField { name: "Asked on", day: asked, on_pick: set_asked }
                    Choice { label: "Stop waiting", on_pick: stop_waiting }
                }
            }
        }
        Property {
            field: Field::Priority,
            open,
            quiet: matches!(todo.priority, Priority::Normal | Priority::None),
            value: rsx! {
                {priority_mark(todo.priority)}
                "{priority_name(todo.priority)}"
            },
            for priority in PRIORITIES {
                Choice {
                    key: "{priority_name(priority)}",
                    label: priority_name(priority),
                    on: priority == todo.priority,
                    lead: priority_mark(priority),
                    on_pick: move |()| {
                        on_own.call(Act::Priority(priority));
                        on_done.call(());
                    },
                }
            }
        }
        Property {
            field: Field::Estimate,
            open,
            quiet: todo.estimate.is_none(),
            value: rsx! {
                if let Some(estimate) = todo.estimate {
                    "{estimate_word(estimate)}"
                } else {
                    "None"
                }
            },
            LengthPills { offered: ESTIMATE_MINUTES.to_vec(), set: todo.estimate, on_pick: tap_estimate }
            div { class: "px-3 md:px-2.5",
                AddLine { placeholder: "45m, 1h30m", on_enter: type_estimate }
            }
        }
    }
}

/// When it is: the day it is due, the day it is planned, its slot in the
/// calendar and how it repeats.
#[component]
fn Dates(todo: Todo, today: Date, open: Signal<Option<Field>>, on_act: EventHandler<TodoAction>, on_done: EventHandler<()>) -> Element {
    let environment = use_environment();
    let id = todo.id.clone();
    let due = todo.due.map(|due| (day_words(due, today), due_pill(due, today, !todo.is_open()).1));
    let late = days_late(&todo, today).map(late_label);
    let slot = todo
        .placed
        .as_ref()
        .map(|placed| Slot::of(placed, &environment.zone(), &environment));
    let first_slot = slot.unwrap_or_else(|| Slot::first(&todo, environment.zoned_now().local()));
    let repeats = todo
        .repeat
        .as_ref()
        .map(|repeat| (repeat_line(repeat), repeat.anchor == Anchor::Completion));

    let set_due = {
        let id = id.clone();
        move |due: Option<Date>| on_act.call(TodoAction::SetDue { id: id.clone(), due })
    };
    let set_planned = {
        let id = id.clone();
        move |scheduled: Option<Date>| on_act.call(TodoAction::SetScheduled { id: id.clone(), scheduled })
    };
    let set_slot = {
        let (id, environment) = (id.clone(), environment.clone());
        move |slot: Option<Slot>| {
            let placed = slot.map(|slot| slot.placed(&environment.zone(), &environment));
            // A time that could not be read is not the same as no slot.
            if placed != Some(None) {
                on_act.call(TodoAction::Place {
                    id: id.clone(),
                    placed: placed.flatten(),
                });
            }
        }
    };
    let set_repeat = move |repeat: Option<Repeat>| on_act.call(TodoAction::SetRepeat { id: id.clone(), repeat });
    rsx! {
        Property {
            field: Field::Due,
            open,
            quiet: due.is_none(),
            value: rsx! {
                if let Some((words, pill)) = due.clone() {
                    span { class: "md:rounded-full md:px-2 md:py-0.5 {pill}", "{words}" }
                    if let Some(late) = late.clone() {
                        span { class: "font-medium text-rose-400", "{late}" }
                    }
                } else {
                    "No date"
                }
            },
            DayChoices { name: "Due on", today, day: todo.due, on_pick: set_due, on_done }
        }
        Property {
            field: Field::Planned,
            open,
            quiet: todo.scheduled.is_none(),
            value: rsx! {
                if let Some(day) = todo.scheduled {
                    "{day_words(day, today)}"
                } else {
                    "No date"
                }
            },
            DayChoices { name: "Planned for", today, day: todo.scheduled, on_pick: set_planned, on_done }
        }
        Property {
            field: Field::Slot,
            open,
            quiet: slot.is_none(),
            value: rsx! {
                if let Some(slot) = slot {
                    "{slot.words(today)}"
                } else {
                    "None"
                }
            },
            SlotChoices { slot: first_slot, placed: slot.is_some(), on_slot: set_slot, on_done }
        }
        Property {
            field: Field::Repeats,
            open,
            quiet: repeats.is_none(),
            value: rsx! {
                if let Some((words, after)) = repeats.clone() {
                    "{words}"
                    if after {
                        span { class: "text-muted-foreground", "from when it is done" }
                    }
                } else {
                    "Never"
                }
            },
            RepeatChoices {
                repeat: todo.repeat.clone(),
                dated: todo.occurrence_date().is_some(),
                today,
                on_pick: set_repeat,
                on_done,
            }
        }
    }
}

/// Where it belongs: its project, its tags, and the places and devices it is
/// for.
#[component]
fn Belonging(
    services: TodoServices,
    todo: Todo,
    projects: Vec<(ProjectId, String)>,
    tags: Vec<String>,
    contexts: Vec<String>,
    open: Signal<Option<Field>>,
    on_act: EventHandler<TodoAction>,
    on_done: EventHandler<()>,
) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let id = todo.id.clone();
    let chosen = todo.project.as_ref().map(|id| id.0.clone()).unwrap_or_default();
    let project = todo.project.as_ref().map(|id| {
        let named = projects.iter().find(|(known, _)| known == id);
        named.map_or_else(|| "Another project".to_string(), |(_, name)| name.clone())
    });
    let project_options: Vec<(String, String)> = std::iter::once((String::new(), "No project".to_string()))
        .chain(projects.into_iter().map(|(id, name)| (id.0, name)))
        .collect();
    let worn_tags: Vec<String> = todo.tags.iter().cloned().collect();
    // Once each, however many ways one is written.
    let worn_contexts: BTreeSet<String> = todo.contexts.iter().map(|context| context_name(context)).collect();
    let worn_contexts: Vec<String> = worn_contexts.into_iter().collect();

    let set_project = {
        let id = id.clone();
        move |picked: String| {
            let project = (!picked.is_empty()).then(|| ProjectId(picked.clone()));
            on_act.call(TodoAction::SetProject { id: id.clone(), project });
        }
    };
    // It may put the whole to-do back, so it takes it as it is now.
    let put_context = {
        let (services, id) = (services.clone(), id.clone());
        move |context: String| {
            if let Some(now) = services.todos.get(id.clone()) {
                on_act.call(toggle_context(&now, &context));
            }
        }
    };
    let make_project = move |name: String| {
        let project = new_project(&services, &environment, &mut toasts, &name);
        if project.is_some() {
            on_act.call(TodoAction::SetProject { id: id.clone(), project });
        }
    };
    let put_tag = move |tag: String| on_act.call(toggle_tag(&todo, &tag));
    rsx! {
        Property {
            field: Field::Project,
            open,
            quiet: project.is_none(),
            value: rsx! {
                if let Some(name) = project.clone() {
                    span { class: "min-w-0 truncate", "{name}" }
                } else {
                    "None"
                }
            },
            Finder {
                placeholder: "Find or make a project",
                options: project_options,
                picked: vec![chosen],
                on_pick: set_project,
                on_make: make_project,
                on_done,
            }
        }
        Property {
            field: Field::Tags,
            open,
            quiet: worn_tags.is_empty(),
            value: rsx! {
                Chips { sign: "#", names: worn_tags.clone() }
            },
            Finder {
                placeholder: "Find or make a tag",
                sign: "#",
                options: same(tags),
                picked: worn_tags.clone(),
                many: true,
                on_pick: put_tag.clone(),
                on_make: put_tag,
                on_done,
            }
        }
        Property {
            field: Field::Contexts,
            open,
            quiet: worn_contexts.is_empty(),
            value: rsx! {
                Chips { sign: "@", names: worn_contexts.clone() }
            },
            Finder {
                placeholder: "Find or make a context",
                sign: "@",
                options: same(contexts),
                picked: worn_contexts.clone(),
                many: true,
                on_pick: put_context.clone(),
                on_make: put_context,
                on_done,
            }
        }
    }
}

/// The tags or the contexts it has, a chip each.
#[component]
fn Chips(sign: &'static str, names: Vec<String>) -> Element {
    if names.is_empty() {
        return rsx! { "None" };
    }
    rsx! {
        for name in names {
            span { key: "{name}", class: "max-w-full truncate text-foreground md:rounded-full md:bg-muted md:px-2 md:py-0.5", "{sign}{name}" }
        }
    }
}

/// Options that are their own names, for the [`Finder`].
fn same(names: impl IntoIterator<Item = String>) -> Vec<(String, String)> {
    names.into_iter().map(|name| (name.clone(), name)).collect()
}

const FOOT: &str = "flex min-h-11 items-center gap-2.5 rounded-lg text-[16px] active:bg-foreground/[0.04] md:min-h-9 md:px-2 md:text-[13px] md:font-medium md:hover:bg-accent/50";

/// The name of a property, beside its value.
const NAME: &str = "w-24 shrink-0 text-[17px] text-foreground/50 md:text-[13px] md:text-muted-foreground md:font-medium";

/// The value: at the right edge on a phone, beside its name on a desk.
const VALUE: &str = "flex min-w-0 flex-1 flex-wrap items-center justify-end gap-x-2 gap-y-1 break-words py-2 text-right text-[17px] text-foreground md:justify-start md:text-left md:text-[13px]";
const VALUE_QUIET: &str = "flex min-w-0 flex-1 flex-wrap items-center justify-end gap-x-2 gap-y-1 break-words py-2 text-right text-[17px] text-muted-foreground/70 md:justify-start md:text-left md:text-[13px]";

/// Where a line's choices open on a desk: under it (old Task's picker).
const UNDER_LINE: &str =
    "md:absolute md:left-24 md:right-auto md:bottom-auto md:top-full md:mt-1 md:w-72 md:max-h-96 lg:left-auto lg:right-0";

/// One line of the list: its name, its value, and its choices when it is the
/// one open.
#[component]
fn Property(field: Field, open: Signal<Option<Field>>, #[props(default)] quiet: bool, value: Element, children: Element) -> Element {
    let shown = open() == Some(field);
    let mut line = use_signal(|| None::<Rc<MountedData>>);
    let was_shown = use_hook(|| Rc::new(Cell::new(false)));
    // Its choices closed: the keys are back on the line.
    use_effect(move || {
        let now = open();
        if was_shown.replace(now == Some(field)) && now.is_none() {
            focus(&line);
        }
    });
    rsx! {
        div { class: "relative",
            button {
                r#type: "button",
                class: "flex min-h-[54px] w-full items-center gap-2 rounded-lg text-left active:bg-foreground/5 md:min-h-9 md:px-2 md:hover:bg-accent/50",
                aria_haspopup: "dialog",
                aria_expanded: "{shown}",
                onmounted: move |mounted: Event<MountedData>| line.set(Some(mounted.data())),
                onclick: move |_| {
                    let mut open = open;
                    open.set(Some(field));
                },
                span { class: NAME, "{field.label()}" }
                span { class: if quiet { VALUE_QUIET } else { VALUE }, {value} }
                span { class: "shrink-0 text-muted-foreground/50 md:hidden", ChevronRight { size: 16 } }
            }
            if shown {
                Panel {
                    title: field.label(),
                    place: UNDER_LINE,
                    typing: field.searches(),
                    on_close: move |()| {
                        let mut open = open;
                        open.set(None);
                    },
                    {children}
                }
            }
        }
    }
}

/// A line of the list that only says something.
#[component]
fn Plain(name: String, children: Element) -> Element {
    rsx! {
        div { class: "flex min-h-[54px] items-center gap-2 md:min-h-9 md:px-2",
            span { class: NAME, "{name}" }
            div { class: VALUE, {children} }
        }
    }
}

/// One choice: what it is, a word beside it, and a tick when it is the one.
#[component]
fn Choice(
    label: String,
    #[props(default)] note: Option<String>,
    #[props(default)] on: bool,
    /// The keyboard is on it (shown on a desk).
    #[props(default)]
    active: bool,
    #[props(default)] lead: Option<Element>,
    on_pick: EventHandler<()>,
) -> Element {
    let ground = if active { "md:bg-accent" } else { "md:hover:bg-accent" };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[54px] w-full items-center gap-3.5 rounded-lg px-2 text-left text-[17px] text-foreground outline-none active:bg-foreground/[0.06] focus-visible:bg-accent md:min-h-8 md:gap-2.5 md:px-2.5 md:text-[13px] {ground}",
            aria_pressed: "{on}",
            onclick: move |_| on_pick.call(()),
            if let Some(lead) = lead {
                span { class: "flex w-4 shrink-0 items-center justify-center", {lead} }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(note) = note {
                span { class: "shrink-0 text-[14px] text-muted-foreground md:text-[12px]", "{note}" }
            }
            if on {
                span { class: "shrink-0 text-primary", Check { size: 16 } }
            }
        }
    }
}

/// Lengths of time to pick from; the one set is among them.
#[component]
fn LengthPills(offered: Vec<i64>, set: Option<Duration>, on_pick: EventHandler<i64>) -> Element {
    rsx! {
        div { class: "flex flex-wrap gap-2 px-3 py-2 md:gap-1.5 md:px-2.5",
            for minutes in lengths(&offered, set) {
                Pick {
                    key: "{minutes}",
                    label: estimate_word(Duration::minutes(minutes)),
                    on: set == Some(Duration::minutes(minutes)),
                    on_pick: move |()| on_pick.call(minutes),
                }
            }
        }
    }
}

const FIELD_ROW: &str = "flex min-h-11 items-center gap-3 px-3 text-[16px] text-foreground md:min-h-9 md:px-2.5 md:text-[13px]";
const FIELD_BOX: &str = "min-h-10 rounded-lg border border-border bg-background px-2.5 text-[16px] text-foreground outline-none focus-visible:border-primary md:min-h-8 md:text-[13px]";

/// A day of the calendar, by the browser's (the phone's) own picker.
#[component]
fn DayField(name: String, day: Option<Date>, on_pick: EventHandler<Option<Date>>) -> Element {
    let value = day.map(|day| day.to_string()).unwrap_or_default();
    rsx! {
        label { class: FIELD_ROW,
            span { class: "min-w-0 flex-1 truncate", "{name}" }
            input {
                r#type: "date",
                class: FIELD_BOX,
                aria_label: "{name}",
                value: "{value}",
                onchange: move |event| {
                    if let Some(day) = picked_day(&event.value()) {
                        on_pick.call(day);
                    }
                },
            }
        }
    }
}

/// A day: the near ones in one tap, any other by the calendar, or none.
#[component]
fn DayChoices(name: String, today: Date, day: Option<Date>, on_pick: EventHandler<Option<Date>>, on_done: EventHandler<()>) -> Element {
    rsx! {
        for (words, choice) in day_choices(today) {
            Choice {
                key: "{words}",
                label: words,
                note: Some(format!("{}, {}", weekday_short(choice.weekday()), date_short(choice))),
                on: day == Some(choice),
                on_pick: move |()| {
                    on_pick.call(Some(choice));
                    on_done.call(());
                },
            }
        }
        DayField { name, day, on_pick }
        if day.is_some() {
            Choice {
                label: "No date",
                on_pick: move |()| {
                    on_pick.call(None);
                    on_done.call(());
                },
            }
        }
    }
}

/// A time slot: its day, its start and its length. One that is in the
/// calendar moves as each is changed; a new one goes in with the button.
#[component]
fn SlotChoices(slot: Slot, placed: bool, on_slot: EventHandler<Option<Slot>>, on_done: EventHandler<()>) -> Element {
    let mut draft = use_signal(|| slot);
    let slot = if placed { slot } else { draft() };
    let mut change = move |next: Slot| {
        draft.set(next);
        if placed {
            on_slot.call(Some(next));
        }
    };
    let starts = slot.starts();
    rsx! {
        DayField {
            name: "Day",
            day: Some(slot.day),
            on_pick: move |day: Option<Date>| {
                if let Some(day) = day {
                    change(Slot { day, ..slot });
                }
            },
        }
        label { class: FIELD_ROW,
            span { class: "min-w-0 flex-1 truncate", "Starts" }
            input {
                r#type: "time",
                class: FIELD_BOX,
                aria_label: "Starts",
                value: "{starts}",
                onchange: move |event| {
                    if let Some(minute) = picked_minute(&event.value()) {
                        change(Slot { minute, ..slot });
                    }
                },
            }
        }
        LengthPills {
            offered: SLOT_MINUTES.to_vec(),
            set: Some(Duration::minutes(slot.minutes)),
            on_pick: move |minutes: i64| change(Slot { minutes, ..slot }),
        }
        if placed {
            Choice {
                label: "Take it out of the calendar",
                on_pick: move |()| {
                    on_slot.call(None);
                    on_done.call(());
                },
            }
        } else {
            div { class: "px-3 py-2 md:px-2.5",
                Button {
                    class: "min-h-11 w-full md:min-h-8",
                    on_click: move |_| {
                        on_slot.call(Some(slot));
                        on_done.call(());
                    },
                    "Put it in the calendar"
                }
            }
        }
    }
}

/// How it repeats: the usual ways in one tap, another by typing it, and which
/// day the next one is counted from.
#[component]
fn RepeatChoices(
    repeat: Option<Repeat>,
    /// Whether it has a day to count from.
    dated: bool,
    today: Date,
    on_pick: EventHandler<Option<Repeat>>,
    on_done: EventHandler<()>,
) -> Element {
    let now = repeat.as_ref().and_then(Repeat::rule);
    let offered: Vec<(String, &'static str, bool)> = REPEATS
        .into_iter()
        .map(|rule| {
            (
                title_case(&repeat_words(rule)),
                rule,
                now.is_some() && Rule::parse(rule).ok() == now,
            )
        })
        .collect();
    let custom = repeat.as_ref().filter(|_| offered.iter().all(|(_, _, on)| !on)).map(repeat_line);
    let anchors = repeat.clone().map(|repeat| {
        [("From its day", Anchor::Scheduled), ("From when it is done", Anchor::Completion)].map(|(words, anchor)| {
            let mut next = repeat.clone();
            next.anchor = anchor;
            (words, repeat.anchor == anchor, next)
        })
    });
    rsx! {
        Choice {
            label: "Never",
            on: repeat.is_none(),
            on_pick: move |()| {
                on_pick.call(None);
                on_done.call(());
            },
        }
        for (words, rule, on) in offered {
            Choice {
                key: "{rule}",
                label: words,
                on,
                on_pick: {
                    let before = repeat.clone();
                    move |()| {
                        on_pick.call(repeating(before.as_ref(), dated, rule));
                        on_done.call(());
                    }
                },
            }
        }
        if let Some(words) = custom {
            Choice { label: words, on: true, on_pick: move |()| on_done.call(()) }
        }
        div { class: "px-3 md:px-2.5",
            AddLine {
                placeholder: "Every 3 days",
                on_enter: move |text: String| -> bool {
                    let read = read_repeat(&text, today);
                    let taken = read.is_some();
                    if taken {
                        on_pick.call(read);
                        on_done.call(());
                    }
                    taken
                },
            }
        }
        if let Some(anchors) = anchors {
            Hairline {}
            Caption { label: "Next one" }
            div { class: "flex flex-wrap items-center gap-2 px-2 pb-2 md:gap-1.5",
                for (words, on, next) in anchors {
                    Pick { key: "{words}", label: words, on, on_pick: move |()| on_pick.call(Some(next.clone())) }
                }
            }
        }
    }
}

/// Find one of many by typing, or make the one that is not there (old Task's
/// `PropertyPicker`): the arrows move, Enter picks.
#[component]
fn Finder(
    placeholder: String,
    /// What its names are written with: `#`, `@`, or nothing.
    #[props(default)]
    sign: &'static str,
    /// The id and the name of each.
    options: Vec<(String, String)>,
    /// The ids of the ones picked.
    picked: Vec<String>,
    /// Several can be picked, so picking one leaves it open for the next.
    #[props(default)]
    many: bool,
    on_pick: EventHandler<String>,
    /// Make one of this name, and pick it.
    on_make: EventHandler<String>,
    on_done: EventHandler<()>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut cursor = use_signal(|| 0usize);
    let typed = query.read().trim().to_string();
    let typed = typed.strip_prefix(sign).unwrap_or(&typed).to_string();
    let rows = found(&options, &typed);
    let made = new_name(&options, &typed);
    // The one to make comes after the ones found.
    let total = rows.len() + usize::from(made.is_some());
    let at = cursor().min(total.saturating_sub(1));
    let pick = {
        let (rows, made) = (rows.clone(), made.clone());
        move |at: usize| {
            match (rows.get(at), &made) {
                (Some((id, _)), _) => on_pick.call(id.clone()),
                (None, Some(name)) => on_make.call(name.clone()),
                (None, None) => return,
            }
            if many {
                set_if_changed(&mut query, String::new());
                set_if_changed(&mut cursor, 0);
            } else {
                on_done.call(());
            }
        }
    };
    let mut enter = pick.clone();
    let making = rows.len();
    let nothing = total == 0;
    rsx! {
        div { class: "sticky top-0 z-10 bg-popover px-1 pb-1",
            input {
                r#type: "text",
                class: "min-h-11 w-full border-b border-border/70 bg-transparent px-2 text-[16px] text-foreground outline-none placeholder:text-muted-foreground md:min-h-9 md:text-[13px]",
                placeholder: "{placeholder}",
                aria_label: "{placeholder}",
                "enterkeyhint": "done",
                value: "{query}",
                onmounted: move |mounted: Event<MountedData>| {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                },
                oninput: move |event| {
                    query.set(event.value());
                    set_if_changed(&mut cursor, 0);
                },
                onkeydown: move |event: KeyboardEvent| {
                    if event.is_composing() {
                        event.stop_propagation();
                        return;
                    }
                    match event.key() {
                        Key::Named(NamedKey::ArrowDown) if total > 0 => cursor.set((at + 1) % total),
                        Key::Named(NamedKey::ArrowUp) if total > 0 => cursor.set((at + total - 1) % total),
                        Key::Named(NamedKey::Enter) => enter(at),
                        _ => return,
                    }
                    event.prevent_default();
                },
            }
        }
        for (row, (id, name)) in rows.into_iter().enumerate() {
            Choice {
                key: "{id}",
                label: "{sign}{name}",
                on: picked.contains(&id),
                active: row == at,
                on_pick: {
                    let mut pick = pick.clone();
                    move |()| pick(row)
                },
            }
        }
        if let Some(name) = made {
            Choice {
                label: "New: {sign}{name}",
                active: making == at,
                lead: rsx! {
                    Plus { size: 15 }
                },
                on_pick: {
                    let mut pick = pick.clone();
                    move |()| pick(making)
                },
            }
        }
        if nothing {
            p { class: "px-3 py-2 text-[15px] text-muted-foreground md:px-2.5 md:text-[13px]", "Type a name" }
        }
    }
}

/// The time on it in all, against the estimate when there is one. While its
/// clock runs the total moves with the minute.
#[component]
fn Spent(spent: Duration, since: Option<Instant>, estimate: Option<Duration>) -> Element {
    let environment = use_environment();
    let minute = use_minute();
    let spent = match since {
        Some(since) => {
            let _ = minute();
            spent.plus(since.until(environment.now()).clamped())
        }
        None => spent,
    };
    let words = spent_words(spent, estimate);
    rsx! {
        Plain { name: "Time spent",
            span { class: "tabular-nums", "{words}" }
            if let Some((percent, over)) = spent_share(spent, estimate) {
                div { class: "h-1 w-full overflow-hidden rounded-full bg-muted",
                    div {
                        class: if over { "h-full rounded-full bg-amber-400" } else { "h-full rounded-full bg-primary" },
                        style: "width: {percent}%;",
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "detail_tests.rs"]
mod tests;
