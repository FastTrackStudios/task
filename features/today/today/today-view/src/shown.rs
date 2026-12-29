//! Everything Today draws, worked out from the stores at one moment: pure, so
//! what a person reads at five to midnight is a test.
//!
//! The order, the sections, the counts and the suggestion are `today`'s; here
//! they become rows and words. A phone and a desk say some things in other
//! words (a late to-do is "Friday" on one, "4d late" on the other), so a row
//! holds both, and the page shows the one it has room for.

use capture::CaptureList;
use event::{Calendar, Color};
use kit::{
    check::Edge,
    format::{clock12, date_short, month_long, weekday_short},
};
use time::{Date, Instant, Weekday, When, Zone, Zoned, Zones};
use timer::{For, TimerLog};
use today::Suggestion;
use todo::{Priority, Todo, TodoId, TodoList};

/// How many to-dos of one list show; the rest are one tap away.
pub const MAX_QUEUE: usize = 8;

/// How many late ones show: they come first, and the day is under them.
pub const MAX_LATE: usize = 5;

/// The four stores Today reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stores {
    pub todos: TodoList,
    pub captures: CaptureList,
    pub log: TimerLog,
    pub calendar: Calendar,
}

/// One thing said under a row's title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub words: String,
    /// It is late or urgent, the one thing said in colour.
    pub loud: bool,
}

/// One to-do in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// "3d late" for overdue work, which is drawn loudest.
    pub late: Option<String>,
    /// The line under it on a phone: "Friday", "High", "3 PM", "10 min".
    pub facts: Vec<Fact>,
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
    /// "Ana · 3 days"
    pub fact: String,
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
    /// "9:30": when it starts, in a phone's narrow column.
    pub clock: String,
    /// The line under it on a phone: until when, if it is on, and where it is
    /// or whose. None for nothing to say.
    pub fact: Option<String>,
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
    /// The page shows it in one of its lists too, so a phone, which has room
    /// for each thing once, leaves the suggestion out.
    pub listed: bool,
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

    /// Nothing for a phone to draw: it leaves out what is over, the clock
    /// (the frame's own row has it) and a suggestion its lists show.
    pub fn is_bare_on_a_phone(&self) -> bool {
        self.badge == 0
            && self.queue.is_empty()
            && self.waiting.is_empty()
            && !self.is_more_to_come()
            && self.suggested.as_ref().is_none_or(|suggested| suggested.listed)
    }

    /// Whether an event is on or still ahead.
    pub fn is_more_to_come(&self) -> bool {
        self.events.iter().any(|event| event.phase != Phase::Past)
    }

    /// Whether the suggestion is to process the inbox: a desk, which shows
    /// it, then needs no line with the same number.
    pub fn suggests_inbox(&self) -> bool {
        self.suggested.as_ref().is_some_and(|suggested| suggested.why == Why::Inbox)
    }
}

/// How many of `count` stay behind "N more" when `most` show. One alone is
/// shown: it needs no more room than the words that would hide it.
pub fn left_out(count: usize, most: usize) -> usize {
    match count.saturating_sub(most) {
        1 => 0,
        rest => rest,
    }
}

/// The queue as a phone names it: what is late, and what is to do today.
/// Each keeps the queue's order.
pub fn parted(queue: Vec<Row>) -> (Vec<Row>, Vec<Row>) {
    queue.into_iter().partition(|row| row.late.is_some())
}

/// "3d late", "2w late".
pub fn late_words(days: i64) -> String {
    match days {
        ..=0 => "late".to_string(),
        1..=13 => format!("{days}d late"),
        _ => format!("{}w late", days / 7),
    }
}

/// The day a late to-do was due, in the fewest words that leave no doubt:
/// "Yesterday", "Friday", "Sunday 20", "Dec 1", "Nov 3, 2025".
pub fn was_due(due: Date, today: Date) -> String {
    match today.days_after(due) {
        ..=1 => "Yesterday".to_string(),
        2..=6 => weekday_long(due.weekday()).to_string(),
        7..=13 => format!("{} {}", weekday_long(due.weekday()), due.day()),
        14..=299 => date_short(due),
        _ => format!("{}, {}", date_short(due), due.year()),
    }
}

fn weekday_long(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// "10 min", "1 h", "1 h 30": how long, on a line of facts.
pub fn length_words(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m}"),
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
        suggested: today::suggest(todos, log, today.badge, day, now, declined).map(|suggestion| card(&suggestion, &today.queue)),
        queue: today
            .queue
            .iter()
            .map(|todo| Row {
                id: todo.id.0.clone(),
                title: todo.title.clone(),
                late: todo.due.filter(|due| *due < day).map(|due| late_words(day.days_after(due))),
                facts: facts(todo, day, zone, zones),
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
                fact: waited(todo, *days),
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
                let at = when(&event.when, now, day, zone, zones);
                let app = event.app.as_ref().map(|app| app.app.clone());
                EventRow {
                    id: shown.id.0.clone(),
                    title: event.title.clone(),
                    fact: about(at.until.as_deref(), &event.place, app.as_deref()),
                    starts: at.starts,
                    ends: at.ends,
                    clock: at.clock,
                    place: event.place.clone(),
                    app,
                    phase: at.phase,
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

/// The minute of the day a wall clock shows.
fn minute_of(at: &Zoned) -> u16 {
    u16::try_from(at.local().time.seconds_since_midnight() / 60).unwrap_or(0)
}

/// "9:30", "3:00": a clock with no room for its half of the day.
fn clock_bare(minute_of_day: u16) -> String {
    let hour = match (minute_of_day / 60) % 12 {
        0 => 12,
        hour => hour,
    };
    format!("{hour}:{:02}", minute_of_day % 60)
}

/// What a to-do's line on a phone says: the day it was due when that is
/// past, how urgent it is, when it is planned for today, how long it takes
/// and where it can be done.
fn facts(todo: &Todo, day: Date, zone: &Zone, zones: &impl Zones) -> Vec<Fact> {
    let loud = |words: String| Fact { words, loud: true };
    let quiet = |words: String| Fact { words, loud: false };
    let late = todo.due.filter(|due| *due < day).map(|due| was_due(due, day));
    let urgent = match todo.priority {
        Priority::Critical => Some("Critical"),
        Priority::High => Some("High"),
        Priority::Normal | Priority::Low | Priority::None => None,
    };
    let planned = todo
        .placed
        .as_ref()
        .map(|placed| read(placed.start.instant, zone, zones))
        .filter(|at| at.date() == day)
        .map(|at| clock12(minute_of(&at)));
    let length = todo.estimate.map(|length| length.as_seconds() / 60).filter(|minutes| *minutes > 0);
    late.map(loud)
        .into_iter()
        .chain(urgent.map(|word| loud(word.to_string())))
        .chain(planned.map(quiet))
        .chain(length.map(|minutes| quiet(length_words(minutes))))
        .chain(todo.contexts.iter().take(2).cloned().map(quiet))
        .collect()
}

/// Who a to-do waits on, and since when: "Ana · 3 days".
fn waited(todo: &Todo, days: i64) -> String {
    let since = match days {
        ..=0 => "since today".to_string(),
        1 => "1 day".to_string(),
        days => format!("{days} days"),
    };
    match &todo.waiting {
        Some(waiting) => format!("{} · {since}", waiting.person.name()),
        None => since,
    }
}

/// When an event is, in the words of a desk and of a phone.
struct Times {
    starts: String,
    ends: Option<String>,
    clock: String,
    /// "until 12:30", while it is on.
    until: Option<String>,
    phase: Phase,
}

/// When an event starts and ends as the person's own clock reads it, wherever
/// it was made, and whether it is over. A start or end that is another day's
/// says which.
fn when(when: &When, now: Instant, day: Date, zone: &Zone, zones: &impl Zones) -> Times {
    let When::Timed { start, end } = when else {
        return Times {
            starts: "All day".to_string(),
            ends: None,
            clock: "All day".to_string(),
            until: None,
            phase: Phase::Ahead,
        };
    };
    let words = |at: Instant, clock: fn(u16) -> String| {
        let at = read(at, zone, zones);
        match (at.date(), minute_of(&at)) {
            (date, minute) if date == day => clock(minute),
            // Midnight ends this day; it is not the next one's.
            (date, 0) if day.plus_days(1) == Some(date) => clock(24 * 60),
            (date, _) => date_short(date),
        }
    };
    let phase = if now < start.instant {
        Phase::Ahead
    } else if now < end.instant {
        Phase::Now
    } else {
        Phase::Past
    };
    Times {
        starts: words(start.instant, clock12),
        ends: Some(words(end.instant, clock12)),
        clock: words(start.instant, clock_bare),
        until: (phase == Phase::Now).then(|| format!("until {}", words(end.instant, clock_bare).trim_end_matches(":00"))),
        phase,
    }
}

/// The line under an event on a phone: until when, and where it is or, with
/// no place, the app it came from.
fn about(until: Option<&str>, place: &str, app: Option<&str>) -> Option<String> {
    let place = Some(place).filter(|place| !place.is_empty()).or(app);
    let parts: Vec<&str> = until.into_iter().chain(place).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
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

/// The suggestion as a card. One to start now is never left to the lists
/// ([`Suggested::listed`]): its button is what is new about it.
fn card(suggestion: &Suggestion<'_>, queue: &[&Todo]) -> Suggested {
    let id = suggestion.todo().map(|todo| todo.id.0.clone()).unwrap_or_default();
    let listed = match suggestion {
        Suggestion::StartPlanned(_) => false,
        Suggestion::Process(_) => true,
        Suggestion::Continue(todo) | Suggestion::Overdue(todo) | Suggestion::DueToday(todo) => {
            queue.iter().any(|queued| queued.id == todo.id)
        }
    };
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
        listed,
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
