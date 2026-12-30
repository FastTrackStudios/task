//! What the timer's gestures mean, as plain functions: the clocks and lengths
//! a person types, what the fields of the entry sheet say, the action each
//! button sends, which entry is paused, where time is free or taken, and how
//! entries group by day. No screen here, so every rule is a test.

use std::collections::{BTreeMap, BTreeSet};

use kit::format::{date_short, duration_short, weekday_short};
use time::{Date, DateTime, Duration, Instant, Interval, TimeOfDay, Zone, Zoned, Zones};
use time_report::split_by_day;
use timer::{Entry, EntryChange, EntryId, For, TimerAction, TimerLog};

/// How late an end may fall on the next day: a night's work. Anything longer
/// is a mistyped hour, not a night.
const OVERNIGHT: Duration = Duration(12 * 3_600);

/// How long a pause is remembered. Yesterday's pause is not today's work.
const PAUSE_KEEPS: i64 = 12 * 3_600;

/// Entries that share less than this do not overlap: the fields hold minutes,
/// the clock seconds.
const SHARED: i64 = 60;

/// Free time shorter than this is not worth offering to log.
const GAP: Duration = Duration(5 * 60);

// ── lengths that may still grow ─────────────────────────────────────────

/// A length of time that may still be growing: what is banked, and the moment
/// since when the running clock adds to it. The value stays the same while it
/// grows, so only the small thing that shows it redraws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Live {
    pub banked: i64,
    pub since: Option<Instant>,
}

impl Live {
    /// The seconds at `now`.
    pub fn seconds(self, now: Instant) -> i64 {
        self.banked + self.since.map_or(0, |since| elapsed(since, now))
    }
}

/// The clock on a running entry: seconds since it started, never negative.
pub fn elapsed(start: Instant, now: Instant) -> i64 {
    (now.0 - start.0).max(0)
}

/// "1h 5m" for a span of seconds; under a minute it says so, because "0m"
/// reads as nothing.
pub fn short(seconds: i64) -> String {
    match seconds {
        ..=0 => "0m".to_string(),
        1..=59 => "<1m".to_string(),
        _ => duration_short(u32::try_from(seconds / 60).unwrap_or(u32::MAX)),
    }
}

/// "2:05" over a day's column, where there is no room for "2h 5m"; nothing
/// for a day without time.
pub fn column_text(seconds: i64) -> String {
    match seconds / 60 {
        ..=0 => String::new(),
        minutes => format!("{}:{:02}", minutes / 60, minutes % 60),
    }
}

/// How long a bar is, out of `full`, for `seconds` where the longest is
/// `most`: a little time still shows, no time shows nothing.
pub fn share(seconds: i64, most: i64, full: i64) -> i64 {
    if seconds <= 0 {
        return 0;
    }
    (seconds * full / most.max(1)).clamp(2, full)
}

// ── days and weeks ──────────────────────────────────────────────────────

/// The instant a local day starts. A zone nobody knows reads as UTC.
pub fn midnight(day: Date, zone: &Zone, zones: &impl Zones) -> Instant {
    at(day, TimeOfDay::MIDNIGHT, zone, zones).unwrap_or_else(|| Instant(day.days_since_epoch() * 86_400))
}

fn at(day: Date, time: TimeOfDay, zone: &Zone, zones: &impl Zones) -> Option<Instant> {
    zones.at_local(zone, DateTime::new(day, time)).map(|zoned| zoned.instant)
}

/// The wall clock at `moment`, where the person is.
pub fn local(moment: Instant, zone: &Zone, zones: &impl Zones) -> DateTime {
    zones
        .zoned(zone, moment)
        .map_or_else(|| Zoned::utc(moment).local(), |zoned| zoned.local())
}

/// From the start of `first` to the end of `last`.
pub fn days_window(first: Date, last: Date, zone: &Zone, zones: &impl Zones) -> Interval {
    Interval {
        start: midnight(first, zone, zones),
        end: midnight(last.plus_days(1).unwrap_or(last), zone, zones),
    }
}

/// Seconds logged on `day` by the timers that have stopped: what the frame
/// shows of today beside the running clock.
pub fn logged_on(log: &TimerLog, day: Date, now: Instant, zone: &Zone, zones: &impl Zones) -> i64 {
    let day = days_window(day, day, zone, zones);
    log.iter()
        .filter(|entry| !entry.is_running())
        .filter_map(|entry| entry.interval(now).clipped_to(&day))
        .map(|part| part.length().as_seconds())
        .sum()
}

/// The Monday of `day`'s week, as the calendar has it.
pub fn week_start(day: Date) -> Date {
    day.plus_days(-i64::from(day.weekday().number())).unwrap_or(day)
}

/// The first day of the week `back` weeks before the one `today` is in.
pub fn week_back(today: Date, back: i64) -> Date {
    let first = week_start(today);
    first.plus_days(-7 * back).unwrap_or(first)
}

/// What a week is called: "This week", "Last week", "Nov 30 to Dec 6".
pub fn week_label(first: Date, today: Date) -> String {
    match week_start(today).days_after(first) {
        0 => "This week".to_string(),
        7 => "Last week".to_string(),
        _ => {
            let last = first.plus_days(6).unwrap_or(first);
            let year = if last.year() == today.year() {
                String::new()
            } else {
                format!(", {}", last.year())
            };
            format!("{} to {}{year}", date_short(first), date_short(last))
        }
    }
}

/// How far back a phone's list goes, today included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Span {
    #[default]
    Today,
    Week,
    Month,
}

impl Span {
    /// Every choice, in the order they are offered.
    pub const ALL: [Span; 3] = [Span::Today, Span::Week, Span::Month];

    pub fn label(self) -> &'static str {
        match self {
            Span::Today => "Today",
            Span::Week => "7 days",
            Span::Month => "30 days",
        }
    }

    /// Its first day.
    pub fn first(self, today: Date) -> Date {
        let back = match self {
            Span::Today => 0,
            Span::Week => 6,
            Span::Month => 29,
        };
        today.plus_days(-back).unwrap_or(today)
    }

    /// The one line where a list would be, while it holds nothing.
    pub fn nothing(self) -> &'static str {
        match self {
            Span::Today => "Nothing logged today",
            Span::Week => "Nothing logged in 7 days",
            Span::Month => "Nothing logged in 30 days",
        }
    }
}

/// What a day is called over its entries: "Today", "Yesterday", "Mon, Dec 7".
pub fn day_label(day: Date, today: Date) -> String {
    match today.days_after(day) {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        _ if day.year() == today.year() => format!("{}, {}", weekday_short(day.weekday()), date_short(day)),
        _ => format!("{}, {}", date_short(day), day.year()),
    }
}

/// The part of an entry that falls in one day: all of it, unless it goes past
/// midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece<'a> {
    pub entry: &'a Entry,
    /// The time in this day, a running entry's up to now.
    pub part: Interval,
    /// The entry starts in it, not the day before.
    pub first: bool,
    /// The entry ends in it (or runs), not the day after.
    pub last: bool,
}

/// One day and what was done in it, newest first.
pub type DayPieces<'a> = (Date, Vec<Piece<'a>>);

/// The newest days of entries, newest first with the newest entry first in
/// each, until at least `least` rows are shown; each day is whole, so its
/// total is what its rows add up to. An entry that goes past midnight is in
/// each day it touches, with that day's part. Whether older ones are left out.
pub fn recent_days<'a>(log: &'a TimerLog, least: usize, now: Instant, zone: &Zone, zones: &impl Zones) -> (Vec<DayPieces<'a>>, bool) {
    let mut entries: Vec<&Entry> = log.iter().collect();
    entries.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| a.id.cmp(&b.id)));
    // Nothing before the day of the last entry asked for has to be looked at.
    let from = entries.get(least.saturating_sub(1)).map_or(Instant(i64::MIN), |entry| {
        midnight(local(entry.start, zone, zones).date, zone, zones)
    });
    let mut days: BTreeMap<Date, Vec<Piece>> = BTreeMap::new();
    let mut older = false;
    for entry in entries {
        let whole = entry.interval(now);
        older |= whole.start < from;
        if whole.start < from && whole.end <= from {
            continue;
        }
        let seen = Interval {
            start: whole.start.max(from),
            end: whole.end,
        };
        let mut parts = split_by_day(seen, zone, zones);
        if parts.is_empty() {
            // It took no time at all, and is a row all the same.
            parts.push((local(seen.start, zone, zones).date, seen));
        }
        for (day, part) in parts {
            days.entry(day).or_default().push(Piece {
                entry,
                part,
                first: part.start == whole.start,
                last: part.end == whole.end,
            });
        }
    }
    // A timer left on for weeks is a row in each day: they are counted too.
    let mut rows = 0;
    let mut out: Vec<DayPieces> = Vec::new();
    for (day, pieces) in days.into_iter().rev() {
        if rows >= least.max(1) {
            older = true;
            break;
        }
        rows += pieces.len();
        out.push((day, pieces));
    }
    (out, older)
}

// ── what a person types ─────────────────────────────────────────────────

/// `9`, `9:30`, `930`, `9:30pm`, `17:05` as a time of day.
pub fn parse_clock(text: &str) -> Option<TimeOfDay> {
    let text = text.trim().to_ascii_lowercase();
    let (digits, meridiem) = match text.strip_suffix("pm") {
        Some(rest) => (rest.trim(), Some(true)),
        None => match text.strip_suffix("am") {
            Some(rest) => (rest.trim(), Some(false)),
            None => (text.as_str(), None),
        },
    };
    if !digits.bytes().all(|byte| byte.is_ascii_digit() || byte == b':') {
        return None;
    }
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, rest)) => {
            // A clock field may give seconds too; an entry's fields hold minutes.
            let minute = rest.split_once(':').map_or(rest, |(minute, _)| minute);
            (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?)
        }
        None if digits.len() > 2 => {
            let (hour, minute) = digits.split_at(digits.len() - 2);
            (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?)
        }
        None => (digits.parse::<u8>().ok()?, 0),
    };
    let hour = match meridiem {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => hour,
    };
    TimeOfDay::new(hour, minute, 0)
}

/// The day a date field holds; none while its year is half typed (a browser
/// reports the years 2, 20 and 202 on the way to 2026).
pub fn parse_day(text: &str) -> Option<Date> {
    text.parse::<Date>().ok().filter(|day| day.year() >= 1970)
}

/// `HH:MM`, as a clock field holds it.
pub fn clock_text(time: TimeOfDay) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

/// `2.5`, `1:30`, `1h 30m`, `90m`, `45 min` as a length. A bare number is
/// hours up to twelve; past that nobody means hours, so it is minutes.
pub fn parse_length(text: &str) -> Option<Duration> {
    let text = text.trim().to_ascii_lowercase().replace(',', ".");
    let minutes = if let Some((hours, minutes)) = text.split_once(':') {
        let minutes = minutes.parse::<u32>().ok().filter(|minutes| *minutes < 60)?;
        f64::from(hours.parse::<u32>().ok()?) * 60.0 + f64::from(minutes)
    } else {
        let (first, rest) = amount(&text)?;
        if rest.is_empty() {
            if first <= 12.0 { first * 60.0 } else { first }
        } else {
            let (per, rest) = unit(rest)?;
            let more = if rest.is_empty() {
                0.0
            } else {
                let (second, rest) = amount(rest)?;
                if per != 60 || !(rest.is_empty() || unit(rest)? == (1, "")) {
                    return None;
                }
                second
            };
            first * f64::from(per) + more
        }
    };
    (1.0..=1_440.0)
        .contains(&minutes)
        .then(|| Duration::minutes(minutes.round() as i64))
}

/// The number a text starts with, and what follows it.
fn amount(text: &str) -> Option<(f64, &str)> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    Some((number.parse().ok()?, rest.trim_start()))
}

/// The minutes in the unit a text starts with, and what follows it.
fn unit(text: &str) -> Option<(u32, &str)> {
    let end = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    let minutes = match word {
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        "m" | "min" | "mins" | "minute" | "minutes" => 1,
        _ => return None,
    };
    Some((minutes, rest.trim_start()))
}

/// The end field for a start field and a length: how "2.5 hours" is logged
/// without working out when it ended.
pub fn end_for(start: &str, length: Duration) -> Option<String> {
    let start = i64::from(parse_clock(start)?.seconds_since_midnight());
    let end = u32::try_from((start + length.as_seconds()).rem_euclid(86_400)).ok()?;
    TimeOfDay::from_seconds(end).map(clock_text)
}

/// Why the typed times were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NoDay,
    NoStart,
    NoEnd,
    Backwards,
    Ahead,
}

impl Refused {
    pub fn words(self) -> &'static str {
        match self {
            Refused::NoDay => "The day needs a date",
            Refused::NoStart => "Start needs a time like 9:00",
            Refused::NoEnd => "End needs a time like 10:30",
            Refused::Backwards => "The end is before the start",
            Refused::Ahead => "That time is still to come",
        }
    }
}

/// The past entry typed as two clocks, starting on `day`: an end earlier than
/// the start is the next morning's when that makes a night, and refused when
/// it does not.
pub fn past_range(day: Date, start: &str, end: &str, zone: &Zone, zones: &impl Zones) -> Result<(Instant, Instant), Refused> {
    let start = started_at(day, start, zone, zones)?;
    Ok((start, end_after(day, start, end, zone, zones)?))
}

fn started_at(day: Date, start: &str, zone: &Zone, zones: &impl Zones) -> Result<Instant, Refused> {
    parse_clock(start)
        .and_then(|clock| at(day, clock, zone, zones))
        .ok_or(Refused::NoStart)
}

fn end_after(day: Date, start: Instant, end: &str, zone: &Zone, zones: &impl Zones) -> Result<Instant, Refused> {
    let clock = parse_clock(end).ok_or(Refused::NoEnd)?;
    let same_day = at(day, clock, zone, zones).ok_or(Refused::NoEnd)?;
    if same_day > start {
        return Ok(same_day);
    }
    day.plus_days(1)
        .and_then(|next| at(next, clock, zone, zones))
        .filter(|end| start.until(*end) <= OVERNIGHT)
        .ok_or(Refused::Backwards)
}

// ── the entry sheet ─────────────────────────────────────────────────────

/// What the fields of the entry sheet hold, as text: the day as `YYYY-MM-DD`,
/// the clocks as `HH:MM`, the end empty while the entry runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    pub what: String,
    pub on: For,
    pub day: String,
    pub start: String,
    pub end: String,
}

impl Draft {
    /// The fields of an entry there is.
    pub fn of(entry: &Entry, zone: &Zone, zones: &impl Zones) -> Draft {
        let start = local(entry.start, zone, zones);
        Draft {
            what: entry.description.clone(),
            on: entry.on.clone(),
            day: start.date.to_string(),
            start: clock_text(start.time),
            end: entry.end.map(|end| clock_text(local(end, zone, zones).time)).unwrap_or_default(),
        }
    }

    /// The fields of a new one that covers `range`.
    pub fn past(range: (Instant, Instant), zone: &Zone, zones: &impl Zones) -> Draft {
        let start = local(range.0, zone, zones);
        Draft {
            day: start.date.to_string(),
            start: clock_text(start.time),
            end: clock_text(local(range.1, zone, zones).time),
            ..Draft::default()
        }
    }

    /// The same entry over `free` time only. One that runs goes on running.
    pub fn over(&self, free: Interval, zone: &Zone, zones: &impl Zones) -> Draft {
        let cut = Draft::past((free.start, free.end), zone, zones);
        Draft {
            what: self.what.clone(),
            on: self.on.clone(),
            end: if self.end.is_empty() { String::new() } else { cut.end },
            ..cut
        }
    }
}

/// `moment` on another day, at the same time by the wall.
fn moved(moment: Instant, days: i64, zone: &Zone, zones: &impl Zones) -> Instant {
    if days == 0 {
        return moment;
    }
    let wall = local(moment, zone, zones);
    wall.date
        .plus_days(days)
        .and_then(|day| at(day, wall.time, zone, zones))
        .unwrap_or(moment)
}

/// The stretch the fields say, for a new entry or for `entry`. A field nobody
/// touched keeps the entry's own instant, seconds and all, so an entry that
/// ran for days is not cut to one by renaming it; another day moves both ends.
/// An end typed on a running entry stops it there (the stop that was
/// forgotten). Nothing typed may end later than now: this is time that was
/// spent.
pub fn times(
    entry: Option<&Entry>,
    draft: &Draft,
    now: Instant,
    zone: &Zone,
    zones: &impl Zones,
) -> Result<(Instant, Option<Instant>), Refused> {
    let day = parse_day(&draft.day).ok_or(Refused::NoDay)?;
    let Some(entry) = entry else {
        let (start, end) = past_range(day, &draft.start, &draft.end, zone, zones)?;
        return if end > now { Err(Refused::Ahead) } else { Ok((start, Some(end))) };
    };
    let seed = Draft::of(entry, zone, zones);
    let days = day.days_after(local(entry.start, zone, zones).date);
    let start = if draft.start == seed.start {
        moved(entry.start, days, zone, zones)
    } else {
        started_at(day, &draft.start, zone, zones)?
    };
    let end = match entry.end {
        Some(end) if draft.end == seed.end => Some(moved(end, days, zone, zones)),
        None if draft.end.trim().is_empty() => None,
        _ => Some(end_after(day, start, &draft.end, zone, zones)?),
    };
    if (start, end) != (entry.start, entry.end) {
        if end.is_some_and(|end| end <= start) {
            return Err(Refused::Backwards);
        }
        if (entry.is_running() || end != entry.end) && end.unwrap_or(start) > now {
            return Err(Refused::Ahead);
        }
    }
    Ok((start, end))
}

/// What Save sends for `entry`: only what the person changed, and nothing at
/// all when they changed nothing.
pub fn changed(entry: &Entry, draft: &Draft, now: Instant, zone: &Zone, zones: &impl Zones) -> Result<Option<EntryChange>, Refused> {
    let (start, end) = times(Some(entry), draft, now, zone, zones)?;
    let what = draft.what.trim();
    let change = EntryChange {
        description: (what != entry.description).then(|| what.to_string()),
        on: (draft.on != entry.on).then(|| draft.on.clone()),
        start: (start != entry.start).then_some(start),
        end: (end != entry.end).then_some(end),
        project: None,
    };
    Ok((change != EntryChange::default()).then_some(change))
}

/// What Log sends for the fields of a new entry.
pub fn logged(id: String, draft: &Draft, now: Instant, zone: &Zone, zones: &impl Zones) -> Result<TimerAction, Refused> {
    let (start, end) = times(None, draft, now, zone, zones)?;
    Ok(TimerAction::Log {
        id: EntryId(id),
        start,
        end: end.unwrap_or(start),
        description: draft.what.trim().to_string(),
        on: draft.on.clone(),
    })
}

// ── what each button sends ──────────────────────────────────────────────

/// What Start sends: it switches, so starting while one runs stops that one
/// at the same moment.
pub fn start(id: String, at: Instant, description: &str, on: For) -> TimerAction {
    TimerAction::Switch {
        id: EntryId(id),
        at,
        description: description.trim().to_string(),
        on,
    }
}

/// What a new name for an entry sends.
pub fn rename(id: &EntryId, description: &str) -> TimerAction {
    TimerAction::Edit {
        id: id.clone(),
        change: EntryChange {
            description: Some(description.trim().to_string()),
            ..EntryChange::default()
        },
    }
}

/// What filing an entry under a to-do or a project sends.
pub fn file(id: &EntryId, on: For) -> TimerAction {
    TimerAction::Edit {
        id: id.clone(),
        change: EntryChange {
            on: Some(on),
            ..EntryChange::default()
        },
    }
}

/// What taking back a stop sends: the entry runs again as if it never ended.
pub fn reopen(id: &EntryId) -> TimerAction {
    TimerAction::Edit {
        id: id.clone(),
        change: EntryChange {
            end: Some(None),
            ..EntryChange::default()
        },
    }
}

/// What taking back a delete sends: the entry as it was. One that was running
/// runs again, unless another started since (`running` says when): then it
/// ends where that one starts, as two open entries always settle.
pub fn bring_back(entry: &Entry, running: Option<Instant>) -> TimerAction {
    let (id, start, description, on) = (entry.id.clone(), entry.start, entry.description.clone(), entry.on.clone());
    match entry.end.or(running) {
        None => TimerAction::Start {
            id,
            at: start,
            description,
            on,
        },
        Some(end) => TimerAction::Log {
            id,
            start,
            end: end.max(start),
            description,
            on,
        },
    }
}

/// The entry that is paused, given the one this device remembers pausing: it
/// still is while nothing runs, nothing started after it, and it was not long
/// ago. Read from the log, so a rename shows and a delete ends the pause.
pub fn paused<'a>(log: &'a TimerLog, id: &EntryId, now: Instant) -> Option<&'a Entry> {
    let entry = log.get(id)?;
    let end = entry.end?;
    let latest = log.running().is_none() && log.iter().all(|other| other.start <= end);
    (latest && elapsed(end, now) <= PAUSE_KEEPS).then_some(entry)
}

// ── time that is taken, and time that is free ───────────────────────────

fn shared(a: Interval, b: Interval) -> i64 {
    a.clipped_to(&b).map_or(0, |both| both.length().as_seconds())
}

/// The first other entry that takes some of `range`.
pub fn clash<'a>(log: &'a TimerLog, range: Interval, but: Option<&EntryId>, now: Instant) -> Option<&'a Entry> {
    log.iter()
        .filter(|entry| Some(&entry.id) != but && shared(entry.interval(now), range) >= SHARED)
        .min_by_key(|entry| entry.start)
}

/// `range` cut to the first free part of it, `None` when nothing is left.
pub fn fitted(log: &TimerLog, range: Interval, but: Option<&EntryId>, now: Instant) -> Option<Interval> {
    let mut taken: Vec<Interval> = log
        .iter()
        .filter(|entry| Some(&entry.id) != but)
        .map(|entry| entry.interval(now))
        .filter(|other| shared(*other, range) >= SHARED)
        .collect();
    taken.sort_by_key(|other| other.start);
    let mut fit = range;
    for other in taken {
        if other.start <= fit.start {
            fit.start = fit.start.max(other.end);
        } else {
            fit.end = fit.end.min(other.start);
            break;
        }
    }
    (fit.start.until(fit.end).as_seconds() >= SHARED).then_some(fit)
}

/// The entries that share time with another of `entries` (two devices that
/// tracked offline, or a mistyped hour): counted twice, so they are marked.
pub fn overlapping<'a>(entries: impl IntoIterator<Item = &'a Entry>, now: Instant) -> BTreeSet<EntryId> {
    let mut sorted: Vec<&Entry> = entries.into_iter().collect();
    sorted.sort_by_key(|entry| entry.start);
    let mut out = BTreeSet::new();
    // The one so far that reaches furthest.
    let mut before: Option<&Entry> = None;
    for entry in sorted {
        let interval = entry.interval(now);
        if let Some(before) = before
            && shared(before.interval(now), interval) >= SHARED
        {
            out.insert(before.id.clone());
            out.insert(entry.id.clone());
        }
        if before.is_none_or(|before| before.interval(now).end < interval.end) {
            before = Some(entry);
        }
    }
    out
}

/// The stretch of `day` to offer for logging: the last time nothing was
/// tracked, up to now when it is today. When the day has no gap, the hour
/// after the last entry, or before the first where the day has no room after
/// (a timer that runs, work past midnight). On a day with nothing, the last
/// hour, or nine to ten.
pub fn open_slot(log: &TimerLog, day: Date, now: Instant, zone: &Zone, zones: &impl Zones) -> (Instant, Instant) {
    let whole = days_window(day, day, zone, zones);
    let today = whole.contains(now);
    let hour = Duration::hours(1);
    let mut taken: Vec<Interval> = log.iter().filter_map(|entry| entry.interval(now).clipped_to(&whole)).collect();
    taken.sort_by_key(|other| other.start);
    let mut gaps: Vec<(Instant, Instant)> = Vec::new();
    let mut reach: Option<Instant> = None;
    for other in &taken {
        if let Some(reach) = reach {
            gaps.push((reach, other.start));
        }
        reach = Some(reach.map_or(other.end, |reach| reach.max(other.end)));
    }
    if let Some(reach) = reach
        && today
    {
        gaps.push((reach, now));
    }
    let after = reach.filter(|_| !today).map(|reach| (reach, reach.plus(hour).min(whole.end)));
    let before = taken
        .first()
        .map(|first| (Instant(first.start.0 - hour.as_seconds()).max(whole.start), first.start));
    let free = gaps
        .into_iter()
        .rev()
        .chain(after)
        .chain(before)
        .find(|(from, to)| from.until(*to) >= GAP);
    if let Some(free) = free {
        return free;
    }
    if today {
        return (Instant(now.0 - hour.as_seconds()).max(whole.start), now);
    }
    let nine = TimeOfDay::new(9, 0, 0)
        .and_then(|nine| at(day, nine, zone, zones))
        .unwrap_or(whole.start);
    (nine, nine.plus(hour))
}

#[cfg(test)]
mod tests {
    use time::FixedZones;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn instant(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("a time")
    }

    fn entry(id: &str, start: &str, end: Option<&str>) -> Entry {
        Entry {
            id: EntryId(id.into()),
            start: instant(start),
            end: end.map(instant),
            description: String::new(),
            on: For::None,
            clocked: None,
            project: None,
        }
    }

    fn utc() -> (Zone, FixedZones) {
        (Zone::utc(), FixedZones)
    }

    #[test]
    fn a_typed_clock_reads_every_way_a_person_writes_it() {
        let hm = |text: &str| parse_clock(text).map(|time| (time.hour(), time.minute()));
        assert_eq!(hm("9"), Some((9, 0)));
        assert_eq!(hm("9:30"), Some((9, 30)));
        assert_eq!(hm("930"), Some((9, 30)));
        assert_eq!(hm("9:30pm"), Some((21, 30)));
        assert_eq!(hm("12am"), Some((0, 0)));
        assert_eq!(hm("12pm"), Some((12, 0)));
        assert_eq!(hm("17:05"), Some((17, 5)));
        assert_eq!(hm("17:05:30"), Some((17, 5)));
        assert_eq!(hm("25:00"), None);
        assert_eq!(hm("13pm"), None);
        assert_eq!(hm("soon"), None);
        assert_eq!(hm("9é"), None);
    }

    #[test]
    fn a_day_half_typed_is_no_day() {
        assert_eq!(parse_day("2026-12-11"), Some(day("2026-12-11")));
        assert_eq!(parse_day("0202-12-11"), None);
        assert_eq!(parse_day(""), None);
    }

    #[test]
    fn a_typed_length_reads_every_way_a_person_writes_it() {
        let minutes = |text: &str| parse_length(text).map(|length| length.as_seconds() / 60);
        assert_eq!(minutes("2.5"), Some(150));
        assert_eq!(minutes("2,5"), Some(150));
        assert_eq!(minutes("1:30"), Some(90));
        assert_eq!(minutes("1h 30m"), Some(90));
        assert_eq!(minutes("1h30"), Some(90));
        assert_eq!(minutes("2 hours"), Some(120));
        assert_eq!(minutes("45 min"), Some(45));
        assert_eq!(minutes("45"), Some(45));
        assert_eq!(minutes("0"), None);
        assert_eq!(minutes("1:75"), None);
        assert_eq!(minutes("30m 10"), None);
        assert_eq!(minutes("ages"), None);
        assert_eq!(minutes(""), None);
    }

    #[test]
    fn a_length_fills_in_the_end() {
        assert_eq!(end_for("09:00", Duration::minutes(150)).as_deref(), Some("11:30"));
        assert_eq!(end_for("23:00", Duration::hours(2)).as_deref(), Some("01:00"));
        assert_eq!(end_for("", Duration::hours(2)), None);
    }

    #[test]
    fn a_past_entry_must_end_after_it_starts() {
        let (zone, zones) = utc();
        let range = past_range(day("2026-12-11"), "9:00", "10:30", &zone, &zones).expect("a range");
        assert_eq!(range.1.0 - range.0.0, 90 * 60);
        assert_eq!(past_range(day("2026-12-11"), "10", "9", &zone, &zones), Err(Refused::Backwards));
        assert_eq!(past_range(day("2026-12-11"), "10", "10", &zone, &zones), Err(Refused::Backwards));
        assert_eq!(past_range(day("2026-12-11"), "x", "9", &zone, &zones), Err(Refused::NoStart));
        assert_eq!(past_range(day("2026-12-11"), "9", "", &zone, &zones), Err(Refused::NoEnd));
    }

    #[test]
    fn a_night_ends_the_next_morning() {
        let (zone, zones) = utc();
        let night = past_range(day("2026-12-11"), "23:00", "1:30", &zone, &zones);
        assert_eq!(night, Ok((instant("2026-12-11T23:00:00Z"), instant("2026-12-12T01:30:00Z"))));
    }

    #[test]
    fn weeks_start_on_monday_and_have_names() {
        let today = day("2026-12-11");
        assert_eq!(week_start(today), day("2026-12-07"));
        assert_eq!(week_back(today, 2), day("2026-11-23"));
        assert_eq!(week_label(week_back(today, 0), today), "This week");
        assert_eq!(week_label(week_back(today, 1), today), "Last week");
        assert_eq!(week_label(day("2026-11-30"), day("2026-12-30")), "Nov 30 to Dec 6");
        assert_eq!(week_label(day("2025-12-01"), today), "Dec 1 to Dec 7, 2025");
    }

    #[test]
    fn days_are_named_from_today() {
        let today = day("2026-12-11");
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(day("2026-12-10"), today), "Yesterday");
        assert_eq!(day_label(day("2026-12-07"), today), "Mon, Dec 7");
        assert_eq!(day_label(day("2025-12-07"), today), "Dec 7, 2025");
    }

    #[test]
    fn start_switches_so_one_clock_runs_at_a_time() {
        let action = start("e1".into(), Instant(5), "  mix  ", For::Todo("t".into()));
        assert!(matches!(action, TimerAction::Switch { description, .. } if description == "mix"));
    }

    #[test]
    fn the_newest_days_come_whole() {
        let (zone, zones) = utc();
        let log = TimerLog::from_entries([
            entry("a", "2026-12-09T09:00:00Z", Some("2026-12-09T10:00:00Z")),
            entry("b", "2026-12-10T09:00:00Z", Some("2026-12-10T10:00:00Z")),
            entry("c", "2026-12-10T11:00:00Z", Some("2026-12-10T12:00:00Z")),
            entry("d", "2026-12-11T09:00:00Z", None),
        ]);
        let now = instant("2026-12-11T17:00:00Z");
        let ids = |days: &[DayPieces]| -> Vec<String> {
            days.iter()
                .map(|(day, pieces)| {
                    let ids: Vec<&str> = pieces.iter().map(|piece| piece.entry.id.0.as_str()).collect();
                    format!("{day} {}", ids.join(" "))
                })
                .collect()
        };
        let (days, older) = recent_days(&log, 2, now, &zone, &zones);
        assert_eq!(ids(&days), ["2026-12-11 d", "2026-12-10 c b"]);
        assert!(older);
        let (days, older) = recent_days(&log, 40, now, &zone, &zones);
        assert_eq!((days.len(), older), (3, false));
        assert_eq!(recent_days(&TimerLog::new(), 40, now, &zone, &zones), (Vec::new(), false));
    }

    #[test]
    fn time_past_midnight_is_in_both_days() {
        let (zone, zones) = utc();
        let now = instant("2026-12-11T00:30:00Z");
        let log = TimerLog::from_entries([
            entry("night", "2026-12-08T23:00:00Z", Some("2026-12-09T01:00:00Z")),
            entry("runs", "2026-12-10T22:00:00Z", None),
            entry("nothing", "2026-12-10T09:00:00Z", Some("2026-12-10T09:00:00Z")),
        ]);
        let read = |least: usize| -> (Vec<String>, bool) {
            let (days, older) = recent_days(&log, least, now, &zone, &zones);
            let lines = days
                .iter()
                .flat_map(|(day, pieces)| {
                    pieces.iter().map(move |piece| {
                        let (first, last) = (if piece.first { "[" } else { "" }, if piece.last { "]" } else { "" });
                        format!("{day} {first}{} {}{last}", piece.entry.id.0, piece.part.length().as_seconds() / 60)
                    })
                })
                .collect();
            (lines, older)
        };
        assert_eq!(
            read(40),
            (
                [
                    "2026-12-11 runs 30]",
                    "2026-12-10 [runs 120",
                    "2026-12-10 [nothing 0]",
                    "2026-12-09 night 60]",
                    "2026-12-08 [night 60"
                ]
                .map(String::from)
                .to_vec(),
                false
            )
        );
        // The rows are counted, not the entries, and what is left out is said.
        assert_eq!(read(1), (vec!["2026-12-11 runs 30]".to_string()], true));
        assert_eq!(read(2).0.len(), 3);
    }

    #[test]
    fn a_span_counts_today() {
        let today = day("2026-12-11");
        let first = Span::ALL.map(|span| span.first(today));
        assert_eq!(first, [today, day("2026-12-05"), day("2026-11-12")]);
    }

    #[test]
    fn saving_sends_only_what_changed() {
        let (zone, zones) = utc();
        let now = instant("2026-12-11T17:00:00Z");
        // Three days, by a stop that was forgotten; and seconds the fields do not show.
        let long = entry("a", "2026-12-08T09:00:20Z", Some("2026-12-11T10:15:40Z"));
        let seed = Draft::of(&long, &zone, &zones);
        assert_eq!(
            (seed.day.as_str(), seed.start.as_str(), seed.end.as_str()),
            ("2026-12-08", "09:00", "10:15")
        );
        assert_eq!(changed(&long, &seed, now, &zone, &zones), Ok(None));
        let named = Draft {
            what: " Mix ".into(),
            ..seed.clone()
        };
        let change = changed(&long, &named, now, &zone, &zones).expect("read").expect("a change");
        assert_eq!((change.description.as_deref(), change.start, change.end), (Some("Mix"), None, None));
        // The end typed again is the day it started on.
        let ended = Draft {
            end: "17:00".into(),
            ..seed.clone()
        };
        let change = changed(&long, &ended, now, &zone, &zones).expect("read").expect("a change");
        assert_eq!((change.start, change.end), (None, Some(Some(instant("2026-12-08T17:00:00Z")))));
        // Another day moves both ends.
        let moved = Draft {
            day: "2026-12-07".into(),
            ..seed
        };
        let change = changed(&long, &moved, now, &zone, &zones).expect("read").expect("a change");
        assert_eq!(change.start, Some(instant("2026-12-07T09:00:20Z")));
        assert_eq!(change.end, Some(Some(instant("2026-12-10T10:15:40Z"))));
    }

    #[test]
    fn a_running_entry_can_be_ended_in_the_past_only() {
        let (zone, zones) = utc();
        let now = instant("2026-12-11T17:00:00Z");
        let running = entry("a", "2026-12-11T09:00:00Z", None);
        let seed = Draft::of(&running, &zone, &zones);
        assert_eq!(seed.end, "");
        assert_eq!(changed(&running, &seed, now, &zone, &zones), Ok(None));
        let ends = |end: &str| {
            changed(
                &running,
                &Draft {
                    end: end.into(),
                    ..seed.clone()
                },
                now,
                &zone,
                &zones,
            )
        };
        assert_eq!(
            ends("12:00").expect("read").and_then(|change| change.end),
            Some(Some(instant("2026-12-11T12:00:00Z")))
        );
        assert_eq!(ends("18:00"), Err(Refused::Ahead));
        // Nor does one that ended get an end still to come.
        let ended = entry("b", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:00Z"));
        let ahead = Draft {
            end: "18:00".into(),
            ..Draft::of(&ended, &zone, &zones)
        };
        assert_eq!(changed(&ended, &ahead, now, &zone, &zones), Err(Refused::Ahead));
        let later = Draft {
            start: "17:30".into(),
            ..seed.clone()
        };
        assert_eq!(changed(&running, &later, now, &zone, &zones), Err(Refused::Ahead));
    }

    #[test]
    fn logging_past_time_reads_the_fields() {
        let (zone, zones) = utc();
        let draft = Draft {
            what: "Call Ana ".into(),
            on: For::Project("p".into()),
            day: "2026-12-09".into(),
            start: "09:00".into(),
            end: "09:30".into(),
        };
        let action = logged("n".into(), &draft, instant("2026-12-11T17:00:00Z"), &zone, &zones);
        assert_eq!(
            action,
            Ok(TimerAction::Log {
                id: EntryId("n".into()),
                start: instant("2026-12-09T09:00:00Z"),
                end: instant("2026-12-09T09:30:00Z"),
                description: "Call Ana".into(),
                on: For::Project("p".into()),
            })
        );
        let ahead = logged("n".into(), &draft, instant("2026-12-09T09:15:00Z"), &zone, &zones);
        assert_eq!(ahead, Err(Refused::Ahead));
        let undated = Draft {
            day: String::new(),
            ..draft
        };
        assert_eq!(logged("n".into(), &undated, Instant(0), &zone, &zones), Err(Refused::NoDay));
    }

    #[test]
    fn a_pause_lasts_until_other_work() {
        let now = instant("2026-12-11T17:00:00Z");
        let held = entry("a", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:00Z"));
        let id = held.id.clone();
        let log = TimerLog::from_entries([held.clone()]);
        assert_eq!(paused(&log, &id, now), Some(&held));
        assert_eq!(paused(&log, &id, instant("2026-12-12T09:00:00Z")), None);
        let busy = TimerLog::from_entries([held.clone(), entry("b", "2026-12-11T16:00:00Z", None)]);
        assert_eq!(paused(&busy, &id, now), None);
        let since = TimerLog::from_entries([held, entry("b", "2026-12-11T11:00:00Z", Some("2026-12-11T12:00:00Z"))]);
        assert_eq!(paused(&since, &id, now), None);
        assert_eq!(paused(&TimerLog::new(), &id, now), None);
    }

    #[test]
    fn a_deleted_entry_comes_back_as_it_was() {
        let done = entry("a", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:00Z"));
        let open = entry("b", "2026-12-11T11:00:00Z", None);
        let log = TimerLog::from_entries([done.clone(), open.clone()]);
        for gone in [&done, &open] {
            let without = log.apply(&TimerAction::Delete { id: gone.id.clone() }).expect("deleted");
            let running = without.running().map(|entry| entry.start);
            let back = without.apply(&bring_back(gone, running)).expect("back");
            let spans = |log: &TimerLog| -> Vec<_> { log.iter().map(|entry| (entry.id.clone(), entry.start, entry.end)).collect() };
            assert_eq!(spans(&back), spans(&log));
        }
        // Another began since: it ends where that one starts.
        let action = bring_back(&open, Some(instant("2026-12-11T12:00:00Z")));
        assert!(matches!(action, TimerAction::Log { end, .. } if end == instant("2026-12-11T12:00:00Z")));
    }

    #[test]
    fn a_typed_range_is_fitted_around_what_is_there() {
        let now = instant("2026-12-11T17:00:00Z");
        let log = TimerLog::from_entries([
            entry("a", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:25Z")),
            entry("b", "2026-12-11T12:00:00Z", Some("2026-12-11T13:00:00Z")),
        ]);
        let range = |from: &str, to: &str| Interval {
            start: instant(from),
            end: instant(to),
        };
        let wide = range("2026-12-11T09:30:00Z", "2026-12-11T12:30:00Z");
        assert_eq!(clash(&log, wide, None, now).map(|entry| entry.id.0.as_str()), Some("a"));
        assert_eq!(
            fitted(&log, wide, None, now),
            Some(range("2026-12-11T10:00:25Z", "2026-12-11T12:00:00Z"))
        );
        let inside = range("2026-12-11T12:10:00Z", "2026-12-11T12:20:00Z");
        assert_eq!(fitted(&log, inside, None, now), None);
        assert_eq!(clash(&log, inside, Some(&EntryId("b".into())), now), None);
        // The seconds a field does not hold are no overlap.
        assert_eq!(clash(&log, range("2026-12-11T10:00:00Z", "2026-12-11T11:00:00Z"), None, now), None);
    }

    #[test]
    fn the_fields_take_the_free_part_and_keep_the_rest() {
        let (zone, zones) = utc();
        let free = Interval {
            start: instant("2026-12-11T10:00:25Z"),
            end: instant("2026-12-11T12:00:00Z"),
        };
        let draft = Draft {
            what: "Mix".into(),
            on: For::Project("p".into()),
            day: "2026-12-11".into(),
            start: "09:30".into(),
            end: "12:30".into(),
        };
        let cut = draft.over(free, &zone, &zones);
        assert_eq!((cut.start.as_str(), cut.end.as_str()), ("10:00", "12:00"));
        assert_eq!((cut.what, cut.on), (draft.what.clone(), draft.on.clone()));
        let running = Draft {
            end: String::new(),
            ..draft
        };
        assert_eq!(running.over(free, &zone, &zones).end, "");
    }

    #[test]
    fn entries_that_share_time_are_marked() {
        let now = instant("2026-12-11T17:00:00Z");
        let entries = [
            entry("long", "2026-12-11T09:00:00Z", Some("2026-12-11T12:00:00Z")),
            entry("in", "2026-12-11T10:00:00Z", Some("2026-12-11T10:30:00Z")),
            entry("late", "2026-12-11T11:30:00Z", Some("2026-12-11T13:00:00Z")),
            entry("free", "2026-12-11T13:00:00Z", Some("2026-12-11T14:00:00Z")),
        ];
        let marked: Vec<String> = overlapping(&entries, now).into_iter().map(|id| id.0).collect();
        assert_eq!(marked, ["in", "late", "long"]);
    }

    #[test]
    fn the_free_time_is_offered_for_logging() {
        let (zone, zones) = utc();
        let now = instant("2026-12-11T17:00:00Z");
        let log = TimerLog::from_entries([
            entry("a", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:00Z")),
            entry("b", "2026-12-11T11:00:00Z", Some("2026-12-11T15:00:00Z")),
            entry("c", "2026-12-10T09:00:00Z", Some("2026-12-10T10:00:00Z")),
        ]);
        let slot = |log: &TimerLog, on: &str, now: Instant| open_slot(log, day(on), now, &zone, &zones);
        assert_eq!(slot(&log, "2026-12-11", now), (instant("2026-12-11T15:00:00Z"), now));
        // Nothing free since the last one: the gap before it.
        assert_eq!(
            slot(&log, "2026-12-11", instant("2026-12-11T15:02:00Z")),
            (instant("2026-12-11T10:00:00Z"), instant("2026-12-11T11:00:00Z"))
        );
        assert_eq!(
            slot(&log, "2026-12-10", now),
            (instant("2026-12-10T10:00:00Z"), instant("2026-12-10T11:00:00Z"))
        );
        assert_eq!(
            slot(&log, "2026-12-09", now),
            (instant("2026-12-09T09:00:00Z"), instant("2026-12-09T10:00:00Z"))
        );
        assert_eq!(slot(&TimerLog::new(), "2026-12-11", now), (instant("2026-12-11T16:00:00Z"), now));
        // No room after: work past midnight, and a timer that runs.
        let night = TimerLog::from_entries([
            entry("a", "2026-12-10T22:00:00Z", Some("2026-12-11T01:00:00Z")),
            entry("b", "2026-12-11T01:00:00Z", None),
        ]);
        assert_eq!(
            slot(&night, "2026-12-10", now),
            (instant("2026-12-10T21:00:00Z"), instant("2026-12-10T22:00:00Z"))
        );
        let running = TimerLog::from_entries([entry("a", "2026-12-11T09:00:00Z", None)]);
        assert_eq!(
            slot(&running, "2026-12-11", now),
            (instant("2026-12-11T08:00:00Z"), instant("2026-12-11T09:00:00Z"))
        );
    }

    #[test]
    fn lengths_read_short_and_bars_never_vanish() {
        assert_eq!([0, 30, 60, 3_900].map(short), ["0m", "<1m", "1m", "1h 5m"]);
        assert_eq!([0, 59, 7_500].map(column_text), ["", "", "2:05"]);
        assert_eq!(share(0, 100, 100), 0);
        assert_eq!(share(1, 1_000, 100), 2);
        assert_eq!(share(1_000, 1_000, 80), 80);
        assert_eq!(share(5, 0, 100), 100);
        assert_eq!(elapsed(Instant(10), Instant(4)), 0);
        let live = Live {
            banked: 60,
            since: Some(Instant(100)),
        };
        assert_eq!((live.seconds(Instant(130)), live.seconds(Instant(90))), (90, 60));
    }
}
