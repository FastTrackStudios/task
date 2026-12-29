//! Everything Today draws, worked out from the stores at one moment: pure, so
//! what a person reads at five to midnight is a test.
//!
//! The order, the sections, the counts and the suggestion are `today`'s; here
//! they become rows and words.

use capture::CaptureList;
use event::{Calendar, Color};
use kit::{
    check::Edge,
    format::{clock12, date_short, month_long, weekday_short},
};
use time::{Date, Instant, When, Zone, Zoned, Zones};
use timer::{For, TimerLog};
use today::Suggestion;
use todo::{Priority, TodoId, TodoList};

/// How many due to-dos show; the rest are one tap away.
pub const MAX_QUEUE: usize = 8;

/// The four stores Today reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stores {
    pub todos: TodoList,
    pub captures: CaptureList,
    pub log: TimerLog,
    pub calendar: Calendar,
}

/// One to-do in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// "3d late" for overdue work, which is drawn loudest.
    pub late: Option<String>,
    /// Its clock is running.
    pub moving: bool,
    /// How urgent it is, on its circle.
    pub edge: Edge,
}

/// Someone else's turn.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingRow {
    pub id: String,
    pub title: String,
    pub days: i64,
}

/// Where an event stands in the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Past,
    Now,
    Ahead,
}

/// One event today.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub id: String,
    pub title: String,
    /// "9:30 AM", or "All day".
    pub starts: String,
    /// "10:15 AM"; none for an event of the whole day.
    pub ends: Option<String>,
    pub place: String,
    /// The app that owns it, when it is another app's.
    pub app: Option<String>,
    pub phase: Phase,
    /// The class of its colour bar.
    pub bar: &'static str,
}

/// The running clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub title: String,
    pub started: Instant,
}

/// What the suggestion's one button does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Start the clock on this to-do.
    Start(String),
    /// Complete it.
    Done(String),
    /// Open the inbox.
    Process,
}

/// Why it is suggested, for its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Planned,
    InHand,
    Overdue,
    Inbox,
    DueToday,
}

/// The one thing most worth doing now.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggested {
    /// What "Not now" sets aside.
    pub key: String,
    pub why: Why,
    pub eyebrow: String,
    pub title: String,
    pub detail: String,
    /// The word on its button.
    pub action: &'static str,
    pub step: Step,
}

/// Everything Today draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// "Fri, December 11"
    pub date: String,
    /// Captures due for processing.
    pub badge: usize,
    pub overdue: usize,
    pub queue: Vec<Row>,
    pub waiting: Vec<WaitingRow>,
    pub running: Option<Running>,
    pub events: Vec<EventRow>,
    pub suggested: Option<Suggested>,
}

impl Shown {
    /// Nothing to draw at all: a day with nothing in it, or a device that
    /// has not read its copies yet.
    pub fn is_bare(&self) -> bool {
        self.badge == 0
            && self.queue.is_empty()
            && self.waiting.is_empty()
            && self.running.is_none()
            && self.events.is_empty()
            && self.suggested.is_none()
    }

    /// How many captures wait, when that is worth a line of its own: not
    /// while the suggestion above it says the same.
    pub fn to_process(&self) -> Option<usize> {
        let said = self.suggested.as_ref().is_some_and(|suggested| suggested.why == Why::Inbox);
        (self.badge > 0 && !said).then_some(self.badge)
    }
}

/// "3d late", "2w late".
pub fn late_words(days: i64) -> String {
    match days {
        ..=0 => "late".to_string(),
        1..=13 => format!("{days}d late"),
        _ => format!("{}w late", days / 7),
    }
}

/// Today as rows, from the stores. `declined` are the suggestions set aside
/// today ([`declined_on`]).
pub fn shown(stores: &Stores, declined: &[String], now: Instant, zone: &Zone, zones: &impl Zones) -> Shown {
    let Stores {
        todos,
        captures,
        log,
        calendar,
    } = stores;
    let day = read(now, zone, zones).date();
    let clock = today::Clock {
        today: day,
        now,
        zone: zone.clone(),
        zones,
    };
    let today = today::today(todos, captures, log, calendar, &clock);
    let title_of = |on: &For| match on {
        For::Todo(id) => todos.get(&TodoId(id.clone())).map(|todo| todo.title.clone()),
        _ => None,
    };
    Shown {
        date: format!("{}, {} {}", weekday_short(day.weekday()), month_long(day.month()), day.day()),
        badge: today.badge,
        overdue: today.overdue,
        suggested: today::suggest(todos, log, today.badge, day, now, declined).map(|suggestion| card(&suggestion)),
        queue: today
            .queue
            .iter()
            .map(|todo| Row {
                id: todo.id.0.clone(),
                title: todo.title.clone(),
                late: todo.due.filter(|due| *due < day).map(|due| late_words(day.days_after(due))),
                moving: log.in_progress(&For::Todo(todo.id.0.clone())),
                edge: edge(todo.priority),
            })
            .collect(),
        waiting: today
            .waiting
            .iter()
            .map(|(todo, days)| WaitingRow {
                id: todo.id.0.clone(),
                title: todo.title.clone(),
                days: *days,
            })
            .collect(),
        running: today.running.as_ref().map(|entry| Running {
            title: Some(entry.description.clone())
                .filter(|said| !said.is_empty())
                .or_else(|| title_of(&entry.on))
                .unwrap_or_else(|| "Working".to_string()),
            started: entry.start,
        }),
        events: today
            .events
            .iter()
            .map(|shown| {
                let event = &shown.event;
                let (starts, ends, phase) = when(&event.when, now, day, zone, zones);
                EventRow {
                    id: shown.id.0.clone(),
                    title: event.title.clone(),
                    starts,
                    ends,
                    place: event.place.clone(),
                    app: event.app.as_ref().map(|app| app.app.clone()),
                    phase,
                    bar: bar(event.color),
                }
            })
            .collect(),
    }
}

/// `at` as `zone` reads it; as UTC does when nobody knows the zone.
fn read(at: Instant, zone: &Zone, zones: &impl Zones) -> Zoned {
    zones.zoned(zone, at).unwrap_or_else(|| Zoned::utc(at))
}

/// When an event starts and ends as the person's own clock reads it, wherever
/// it was made, and whether it is over. An end that is another day's says
/// which.
fn when(when: &When, now: Instant, day: Date, zone: &Zone, zones: &impl Zones) -> (String, Option<String>, Phase) {
    let When::Timed { start, end } = when else {
        return ("All day".to_string(), None, Phase::Ahead);
    };
    let words = |at: Instant| {
        let at = read(at, zone, zones);
        if at.date() == day {
            clock12(u16::try_from(at.local().time.seconds_since_midnight() / 60).unwrap_or(0))
        } else {
            date_short(at.date())
        }
    };
    let phase = if now < start.instant {
        Phase::Ahead
    } else if now < end.instant {
        Phase::Now
    } else {
        Phase::Past
    };
    (words(start.instant), Some(words(end.instant)), phase)
}

fn edge(priority: Priority) -> Edge {
    match priority {
        Priority::Critical => Edge::Critical,
        Priority::High => Edge::High,
        Priority::Low => Edge::Low,
        Priority::Normal | Priority::None => Edge::Plain,
    }
}

/// The calendar's own colours, as a bar.
fn bar(color: Color) -> &'static str {
    match color {
        Color::Neutral => "bg-slate-400",
        Color::Primary => "bg-indigo-400",
        Color::Success => "bg-emerald-400",
        Color::Warning => "bg-amber-400",
        Color::Danger => "bg-rose-400",
        Color::Info => "bg-sky-400",
    }
}

fn card(suggestion: &Suggestion<'_>) -> Suggested {
    let id = suggestion.todo().map(|todo| todo.id.0.clone()).unwrap_or_default();
    let (why, step) = match suggestion {
        Suggestion::StartPlanned(_) => (Why::Planned, Step::Start(id)),
        Suggestion::Continue(_) => (Why::InHand, Step::Done(id)),
        Suggestion::Overdue(_) => (Why::Overdue, Step::Done(id)),
        Suggestion::Process(_) => (Why::Inbox, Step::Process),
        Suggestion::DueToday(_) => (Why::DueToday, Step::Done(id)),
    };
    let card = suggestion.card();
    Suggested {
        key: suggestion.key(),
        why,
        eyebrow: card.eyebrow,
        title: card.title,
        detail: card.detail,
        action: card.action,
        step,
    }
}

/// The suggestions set aside on `day`, from what the device kept
/// (`2026-12-11|overdue:b|process`). Another day's are forgotten: "not now"
/// is not "never".
pub fn declined_on(kept: &str, day: Date) -> Vec<String> {
    let mut parts = kept.split('|');
    if parts.next() != Some(day.to_string().as_str()) {
        return Vec::new();
    }
    parts.map(str::to_string).collect()
}

/// What the device keeps once `key` is set aside too.
pub fn declining(kept: &str, day: Date, key: &str) -> String {
    let mut parts = vec![day.to_string()];
    parts.extend(declined_on(kept, day));
    parts.push(key.to_string());
    parts.join("|")
}
