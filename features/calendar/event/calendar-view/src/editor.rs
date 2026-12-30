//! The event editor: a sheet from the bottom on a phone, a panel down the
//! right side from a tablet up. The title is the heading with Done beside
//! it, then rows: when, how it repeats, its colour, its place and notes,
//! what it is linked to and what happened to it, and Delete at the end. On a
//! phone the rows lie on the sheet itself, each with its symbol and a
//! hairline; from a tablet up they are groups. Ported from old Task's
//! `event_editor.rs`.
//!
//! Every rule of it is a plain function here: what the fields show for an
//! event ([`Draft::of`]) and say back ([`Draft::when`]), what an id opens
//! ([`find`]), and what saving or deleting sends ([`Opened::edit`],
//! [`Opened::delete`]). The components only draw the fields and send that.
//!
//! The old editor wrote every keystroke. This one keeps a draft and writes
//! once, on closing, so a repeating event asks once which meetings are meant.

use std::rc::Rc;

use dioxus::prelude::*;
use event::{Calendar, Change, Color, EventAction, EventId, Events as _, EventsRef, Note, Recurrence, Scope, Window};
use kit::{
    environment::use_environment,
    format::{clock12, date_short, month_long, weekday_short},
    sheet::Switch,
    signals::{same_handle, set_if_changed, use_feed},
    toast::{Undo, use_toasts},
};
use lucide_dioxus::{
    AppWindow, CalendarX, Check, ChevronsUpDown, Clock, FileClock, Link as LinkSymbol, MapPin, Palette, Repeat, TextAlignStart, Trash, X,
};
use time::{ByDay, Date, DateTime, Duration, Freq, Instant, Rule, TimeOfDay, Until, Weekday, When, Zone, Zoned, Zones};

use crate::{CalendarServices, plan::SCOPES};

/// What the editor is opened on.
#[derive(Debug, Clone, PartialEq)]
pub enum Editing {
    /// An event that is not written yet, with the time (and perhaps the
    /// title) it starts from.
    New { when: When, title: String },
    /// An event of the calendar. For a meeting of a repeating one: the
    /// series and the date its rule gives, or the meeting's own id
    /// (`series@date`) and no date.
    Existing { id: EventId, date: Option<Date> },
}

// ── The fields ──────────────────────────────────────────────────────

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// The end an event is given when the day picked for it ends before it starts.
const SHORTEST: i64 = 15 * 60;

/// What the fields say, on the wall of the person looking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub place: String,
    pub notes: String,
    pub color: Color,
    pub all_day: bool,
    pub start: DateTime,
    /// When it ends; all day, its date is the last day, itself included.
    pub end: DateTime,
    /// The rule it repeats by, as [`REPEATS`] writes it where it can.
    pub repeat: Option<String>,
    /// Whether the day it ends was picked, and not worked out from the time:
    /// a picked day stays when the time is set after it.
    is_end_day_picked: bool,
}

fn later(at: DateTime, seconds: i64) -> DateTime {
    DateTime::from_wall_seconds(at.wall_seconds() + seconds).unwrap_or(at)
}

fn days_later(date: Date, days: i64) -> Date {
    date.plus_days(days).unwrap_or(date)
}

/// What the clock on the wall of `zone` says at `at`.
fn wall(at: &Zoned, zone: &Zone, zones: &impl Zones) -> DateTime {
    zones.zoned(zone, at.instant).unwrap_or_else(|| at.clone()).local()
}

/// The moment the wall of `zone` reads `wanted`. An edge left alone is the
/// very moment it was (an hour the clocks repeat is two moments, and only
/// the event knows which); one that moved keeps the zone it was written in,
/// so a series set in New York still follows New York's clocks.
fn edge(wanted: DateTime, was: Option<&Zoned>, zone: &Zone, zones: &impl Zones) -> Option<Zoned> {
    if let Some(was) = was
        && wall(was, zone, zones) == wanted
    {
        return Some(was.clone());
    }
    let at = zones.at_local(zone, wanted)?;
    let own = was.and_then(|was| zones.zoned(&was.zone, at.instant));
    Some(own.unwrap_or(at))
}

/// A title on one line: a pasted line break is a space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `here` where it was touched, what it became elsewhere where it was not.
fn kept<T: PartialEq + Clone>(here: &T, was: &T, now: &T) -> T {
    if here == was { now.clone() } else { here.clone() }
}

impl Draft {
    /// What the fields show for `event`, to someone in `zone`.
    pub fn of(event: &event::Event, repeat: Option<String>, zone: &Zone, zones: &impl Zones) -> Draft {
        let on = |date: Date, hour: u8| DateTime::new(date, TimeOfDay::new(hour, 0, 0).unwrap_or(TimeOfDay::MIDNIGHT));
        let (start, end) = match &event.when {
            // The times wait behind the switch, for when it is turned off.
            When::AllDay { first, days } => (on(*first, 9), on(days_later(*first, i64::from(*days) - 1), 10)),
            When::Timed { start, end } => (wall(start, zone, zones), wall(end, zone, zones)),
        };
        Draft {
            title: event.title.clone(),
            place: event.place.clone(),
            notes: event.notes.clone(),
            color: event.color,
            all_day: event.when.is_all_day(),
            start,
            end,
            repeat,
            is_end_day_picked: false,
        }
    }

    /// Move the start; the event keeps its length.
    pub fn set_start(&mut self, start: DateTime) {
        let end = later(self.end, start.wall_seconds() - self.start.wall_seconds());
        self.start = start;
        self.end = if self.all_day { end } else { end.max(start) };
    }

    /// Move the day it ends. A day before it starts is not taken; its first
    /// day, at an hour before it starts, ends it soon after the start.
    pub fn set_end_date(&mut self, date: Date) {
        if date < self.start.date {
            return;
        }
        self.is_end_day_picked = true;
        self.end.date = date;
        if !self.all_day && self.end < self.start {
            self.end = later(self.start, SHORTEST);
        }
    }

    /// Move the time it ends. For an event no longer than a day the time
    /// alone says the day: 01:00, for one that starts at 22:00, is tomorrow.
    /// A day that was picked stays, where the time leaves it after the start.
    pub fn set_end_time(&mut self, time: TimeOfDay) {
        let on_its_day = DateTime::new(self.end.date, time);
        let keeps_day = self.is_end_day_picked || self.end > later(self.start, DAY);
        if keeps_day && on_its_day >= self.start {
            self.end = on_its_day;
            return;
        }
        self.is_end_day_picked = false;
        let days = i64::from(time < self.start.time);
        self.end = DateTime::new(days_later(self.start.date, days), time).max(self.start);
    }

    /// Turn all day on or off. The times are kept, so off again is as before.
    pub fn set_all_day(&mut self, on: bool) {
        if on == self.all_day {
            return;
        }
        self.all_day = on;
        // Midnight ends the day before it: 22:00 to 00:00 is one day, not two.
        let to_midnight = self.end.time == TimeOfDay::MIDNIGHT;
        if on {
            if to_midnight && self.end.date > self.start.date {
                self.end.date = days_later(self.end.date, -1);
            }
            return;
        }
        if to_midnight {
            self.end.date = days_later(self.end.date, 1);
        }
        if self.end < self.start {
            self.end = later(self.start, HOUR);
        }
    }

    fn same_when(&self, other: &Draft) -> bool {
        self.all_day == other.all_day
            && if self.all_day {
                (self.start.date, self.end.date) == (other.start.date, other.end.date)
            } else {
                (self.start, self.end) == (other.start, other.end)
            }
    }

    /// When the fields say it is; `was` is when it was, for what stays of it
    /// ([`edge`]). None in a zone nobody knows.
    pub fn when(&self, was: Option<&When>, zone: &Zone, zones: &impl Zones) -> Option<When> {
        if self.all_day {
            let days = u32::try_from(self.end.date.days_after(self.start.date) + 1).ok()?.max(1);
            return Some(When::AllDay {
                first: self.start.date,
                days,
            });
        }
        let (had_start, had_end) = match was {
            Some(When::Timed { start, end }) => (Some(start), Some(end)),
            _ => (None, None),
        };
        let start = edge(self.start, had_start, zone, zones)?;
        let end = edge(self.end, had_end, zone, zones)?;
        // Where the clocks repeat an hour the later reading can be the
        // earlier moment: the length on the wall is what was meant.
        let end = if end.instant < start.instant {
            start.plus(Duration(self.end.wall_seconds() - self.start.wall_seconds()))
        } else {
            end
        };
        When::timed(start, end)
    }

    /// The new event the fields make; none while it has no title.
    pub fn event(&self, id: &str, zone: &Zone, zones: &impl Zones) -> Option<event::Event> {
        let title = one_line(&self.title);
        if title.is_empty() {
            return None;
        }
        let mut made = event::Event::new(id, &title, self.when(None, zone, zones)?);
        made.place = self.place.trim().to_string();
        made.notes = self.notes.clone();
        made.color = self.color;
        made.recurrence = self.repeat.as_deref().map(Recurrence::new);
        Some(made)
    }

    /// These fields after the event changed somewhere else, from `was` to
    /// `now`: what was touched here stays, the rest follows.
    pub fn follow(&self, was: &Draft, now: &Draft) -> Draft {
        let times = if self.same_when(was) { now } else { self };
        Draft {
            title: kept(&self.title, &was.title, &now.title),
            place: kept(&self.place, &was.place, &now.place),
            notes: kept(&self.notes, &was.notes, &now.notes),
            color: kept(&self.color, &was.color, &now.color),
            all_day: times.all_day,
            start: times.start,
            end: times.end,
            repeat: kept(&self.repeat, &was.repeat, &now.repeat),
            is_end_day_picked: times.is_end_day_picked,
        }
    }

    /// These fields with a title, for an event that was left before it had
    /// one: what was typed as its place, or first in its notes, names it.
    fn named(mut self) -> Draft {
        if self.title.trim().is_empty() {
            let (place, notes) = (self.place.trim(), self.notes.trim());
            let words = if place.is_empty() {
                notes.lines().next().unwrap_or_default()
            } else {
                place
            };
            self.title = words.to_string();
        }
        self
    }
}

/// The day a date field holds; none while its year is half typed (a browser
/// reports the years 2, 20 and 202 on the way to 2026).
fn typed_date(text: &str) -> Option<Date> {
    text.parse::<Date>().ok().filter(|date| date.year() >= 1000)
}

/// A day as a field says it: "Tue, Dec 29"; half a year away or more, with
/// its year where the weekday was: "Jul 4, 2027".
fn day_words(date: Date, today: Date) -> String {
    if date.days_after(today).abs() < 180 {
        format!("{}, {}", weekday_short(date.weekday()), date_short(date))
    } else {
        format!("{}, {}", date_short(date), date.year())
    }
}

/// A time as a field says it, always with its minutes, so the start and the
/// end line up: "5:00 PM".
fn time_words(time: TimeOfDay) -> String {
    let half = if time.hour() < 12 { "AM" } else { "PM" };
    let hour = match time.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    format!("{hour}:{:02} {half}", time.minute())
}

/// How many lines `words` take in a field `across` letters wide, up to
/// `most`: for a webview that does not size a field by what is in it.
fn lines(words: &str, across: usize, most: usize) -> usize {
    let taken: usize = words.split('\n').map(|line| line.chars().count().div_ceil(across).max(1)).sum();
    taken.min(most)
}

/// Whether a link opens in a browser. Everything else is another app's.
fn is_web(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("http://")
}

/// What a link says: its name, or its address without the ceremony.
/// `shown` is its target when it has no name, and a project's id says
/// nothing to a person.
fn link_words(target: &str, shown: &str) -> String {
    if shown != target {
        shown.to_string()
    } else if target.starts_with("project:") {
        "Project".to_string()
    } else {
        let bare = target.trim_start_matches("https://").trim_start_matches("http://");
        bare.trim_end_matches('/').to_string()
    }
}

/// A moment in words, for an event that is only shown: "Fri Dec 11, 9:30 AM".
fn said(at: DateTime, all_day: bool) -> String {
    let day = format!("{} {}", weekday_short(at.date.weekday()), date_short(at.date));
    if all_day {
        return day;
    }
    let minute = u16::try_from(at.time.seconds_since_midnight() / 60).unwrap_or(0);
    format!("{day}, {}", clock12(minute))
}

// ── How it repeats ──────────────────────────────────────────────────

/// The repeats offered: the rule, and the words for it.
pub const REPEATS: [(&str, &str); 7] = [
    ("", "Never"),
    ("FREQ=DAILY", "Every day"),
    ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "Every weekday"),
    ("FREQ=WEEKLY", "Every week"),
    ("FREQ=WEEKLY;INTERVAL=2", "Every other week"),
    ("FREQ=MONTHLY", "Every month"),
    ("FREQ=YEARLY", "Every year"),
];

/// `raw` as [`REPEATS`] writes it, when it means one of those for an event
/// that starts on `start`; any other rule as it is. Another calendar writes
/// "every week" with its day (`BYDAY=FR`, from a Friday).
pub fn repeat_key(raw: &str, start: Date) -> String {
    let Ok(mut rule) = Rule::parse(raw) else {
        return raw.to_string();
    };
    rule.by_day.sort_by_key(|day| day.weekday);
    let own_day = ByDay {
        ordinal: 0,
        weekday: start.weekday(),
    };
    let is_own_month_day = matches!(rule.by_month_day.as_slice(), [day] if i64::from(*day) == i64::from(start.day()));
    match rule.freq {
        Freq::Weekly if rule.by_day == [own_day] => rule.by_day.clear(),
        Freq::Monthly if is_own_month_day => rule.by_month_day.clear(),
        Freq::Yearly if is_own_month_day && rule.by_month == [start.month()] => {
            rule.by_month_day.clear();
            rule.by_month.clear();
        }
        _ => {}
    }
    // The day a week starts on only tells when it skips weeks and has more
    // than one day in each.
    if rule.interval == 1 || rule.by_day.is_empty() {
        rule.week_start = Weekday::default();
    }
    REPEATS
        .iter()
        .find(|(known, _)| Rule::parse(known).is_ok_and(|known| known == rule))
        .map_or_else(|| raw.to_string(), |(known, _)| (*known).to_string())
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn nth(ordinal: i64) -> Option<&'static str> {
    match ordinal {
        1 => Some("first"),
        2 => Some("second"),
        3 => Some("third"),
        4 => Some("fourth"),
        5 => Some("fifth"),
        -1 => Some("last"),
        _ => None,
    }
}

/// The days a rule names, in words (empty when it names none); None when
/// they take more than a few words to say.
fn day_words(rule: &Rule) -> Option<String> {
    let is_mixed = !rule.by_day.is_empty() && !rule.by_month_day.is_empty();
    if is_mixed || !rule.by_week_no.is_empty() || !rule.by_year_day.is_empty() {
        return None;
    }
    if let [at] = rule.by_set_pos.as_slice() {
        let of = match rule.by_day.as_slice() {
            days if days.iter().any(|day| day.ordinal != 0) => return None,
            [one] => weekday_short(one.weekday),
            days if days.len() == 7 => "day",
            days if days.len() == 5 && days.iter().all(|day| day.weekday < Weekday::Saturday) => "weekday",
            _ => return None,
        };
        return Some(format!("the {} {of}", nth(i64::from(*at))?));
    }
    if !rule.by_set_pos.is_empty() {
        return None;
    }
    let of_month = |day: &i8| match *day {
        -1 => Some("the last day".to_string()),
        1.. => Some(format!("day {day}")),
        _ => None,
    };
    let of_week = |day: &ByDay| {
        let name = weekday_short(day.weekday);
        if day.ordinal == 0 {
            return Some(name.to_string());
        }
        Some(format!("the {} {name}", nth(i64::from(day.ordinal))?))
    };
    let days: Option<Vec<String>> = if rule.by_day.is_empty() {
        rule.by_month_day.iter().map(of_month).collect()
    } else {
        rule.by_day.iter().map(of_week).collect()
    };
    Some(days?.join(", "))
}

/// A rule that is none of [`REPEATS`], in words, for an event that is `when`
/// (which says the date a rule ends on, when it is written as a moment).
fn rule_words(raw: &str, when: &When, zones: &impl Zones) -> String {
    let words = Rule::parse(raw).ok().and_then(|rule| {
        let rule = rule.read_for(when, zones);
        let days = day_words(&rule)?;
        let on = if days.is_empty() { days } else { format!(" on {days}") };
        let months: Vec<&str> = rule.by_month.iter().map(|month| month_long(*month)).collect();
        let within = if months.is_empty() {
            String::new()
        } else {
            format!(" in {}", months.join(", "))
        };
        let end = match (rule.until.and_then(Until::date), rule.count) {
            (Some(until), _) => format!(" until {} {}", date_short(until), until.year()),
            (None, Some(count)) => format!(", {count} times"),
            (None, None) => String::new(),
        };
        Some(capital(&format!("{}{on}{within}{end}", rule.describe())))
    });
    words.unwrap_or_else(|| "Custom".to_string())
}

fn repeat_words(rule: &str, when: &When, zones: &impl Zones) -> String {
    REPEATS
        .iter()
        .find(|(known, _)| *known == rule)
        .map_or_else(|| rule_words(rule, when, zones), |(_, words)| (*words).to_string())
}

/// What the repeats row offers: [`REPEATS`], and the event's own rule (with
/// when it is) when that is none of them.
fn repeat_choices(own: Option<(&str, &When)>, zones: &impl Zones) -> Vec<(String, String)> {
    let mut choices: Vec<(String, String)> = REPEATS
        .iter()
        .map(|(rule, words)| ((*rule).to_string(), (*words).to_string()))
        .collect();
    if let Some((rule, when)) = own
        && !choices.iter().any(|(known, _)| known == rule)
    {
        choices.push((rule.to_string(), rule_words(rule, when, zones)));
    }
    choices
}

fn repeat_of(event: &event::Event) -> Option<String> {
    let recurrence = event.recurrence.as_ref()?;
    Some(repeat_key(recurrence.raw(), event.when.start_date()))
}

// ── What is open, and what a change to it sends ─────────────────────

/// An event of the calendar as it is open, with what an edit of it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The stored event: for a meeting, its series.
    pub id: EventId,
    /// For a meeting, the date its series' rule gives it.
    pub occurrence: Option<Date>,
    /// For a meeting, when its series is (its first meeting).
    pub series: Option<When>,
    /// The event as it shows: for a meeting, at that meeting's time.
    pub event: event::Event,
    pub repeat: Option<String>,
    /// Which meetings a change can be for. One means nothing is asked.
    pub scopes: Vec<Scope>,
    /// The meetings its series leaves out, the ones around this one.
    pub left_out: Vec<Date>,
    /// What happened to it, or to its series, that a person should know (an
    /// outside calendar's version taken over one made here), the newest first.
    pub history: Vec<Note>,
}

/// Whether its meetings can be laid out: a rule Task cannot read shows the
/// event once, as if it did not repeat.
fn is_laid_out(event: &event::Event) -> bool {
    event.tombstone.is_none() && event.recurrence.as_ref().and_then(Recurrence::rule).is_some()
}

/// The scopes that differ for the meeting on `date`: from the first one on
/// is all of them, and from the last one on is that one.
fn scopes_from(series: &event::Event, date: Date, zones: &impl Zones) -> Vec<Scope> {
    let start = series.when.start_date();
    let is_last = series
        .recurrence
        .as_ref()
        .and_then(Recurrence::rule)
        .is_some_and(|rule| rule.read_for(&series.when, zones).next_after(start, date).is_none());
    match (date <= start, is_last) {
        (true, true) => vec![Scope::All],
        (false, false) => vec![Scope::This, Scope::ThisAndFollowing, Scope::All],
        _ => vec![Scope::This, Scope::All],
    }
}

/// How many of the meetings a series leaves out are listed.
const LEFT_OUT: usize = 6;

/// The meetings `series` leaves out, the nearest to `date`, in order. A date
/// its rule does not give any more is no meeting to put back.
fn left_out(series: &event::Event, date: Date, zones: &impl Zones) -> Vec<Date> {
    let Some(rule) = series.recurrence.as_ref().and_then(Recurrence::rule) else {
        return Vec::new();
    };
    let (rule, start) = (rule.read_for(&series.when, zones), series.when.start_date());
    let mut dates: Vec<Date> = series.except.iter().copied().collect();
    dates.sort_by_key(|gone| gone.days_after(date).abs());
    let mut near: Vec<Date> = dates
        .into_iter()
        .filter(|gone| rule.falls_on(start, *gone))
        .take(LEFT_OUT)
        .collect();
    near.sort();
    near
}

/// How many lines of its history are listed.
const HISTORY: usize = 5;

/// What the history of `events` says, the newest first.
fn history_of(events: &[&event::Event]) -> Vec<Note> {
    let mut notes: Vec<Note> = events.iter().flat_map(|event| event.history.iter().cloned()).collect();
    notes.sort_by_key(|note| std::cmp::Reverse(note.at));
    notes.truncate(HISTORY);
    notes
}

/// The stored event that stands for the meeting of `series` on `date`.
fn own_meeting<'a>(calendar: &'a Calendar, series: &EventId, date: Date) -> Option<&'a event::Event> {
    calendar
        .overrides_of(series)
        .into_iter()
        .find(|own| own.of.as_ref().is_some_and(|of| of.occurrence == date))
}

/// What `id` opens in `calendar`, as it is now, for someone in `zone`; none
/// when it is gone: deleted, skipped, or removed on the outside calendar.
pub fn find(calendar: &Calendar, id: &EventId, date: Option<Date>, zone: &Zone, zones: &impl Zones) -> Option<Opened> {
    let named = calendar.get(id);
    let is_series = named.is_some_and(is_laid_out);
    // One meeting that shows without its series: another calendar can invite
    // to just the one, and then the series is not here at all.
    if !is_series && let Some(own) = date.and_then(|date| own_meeting(calendar, id, date)) {
        return own.tombstone.is_none().then(|| Opened::alone(own, zones));
    }
    let Some(stored) = named else {
        // A meeting as it is laid out: `series@2026-12-11`, stored nowhere.
        let (series, date) = id.0.rsplit_once('@')?;
        let series = calendar.get(&EventId(series.to_string()))?;
        return meeting(calendar, series, date.parse().ok()?, zone, zones);
    };
    if stored.tombstone.is_some() {
        return None;
    }
    if let Some(of) = &stored.of
        && let Some(series) = calendar.get(&of.series).filter(|series| is_laid_out(series))
    {
        return Some(Opened::meeting(series, of.occurrence, stored.clone(), zones));
    }
    match date {
        Some(date) if is_laid_out(stored) => meeting(calendar, stored, date, zone, zones),
        _ => Some(Opened::alone(stored, zones)),
    }
}

/// The meeting of `series` on `date`: the event of its own that stands for
/// it, or the one the rule lays out.
fn meeting(calendar: &Calendar, series: &event::Event, date: Date, zone: &Zone, zones: &impl Zones) -> Option<Opened> {
    if let Some(own) = own_meeting(calendar, &series.id, date) {
        return own.tombstone.is_none().then(|| Opened::meeting(series, date, own.clone(), zones));
    }
    // Wide enough for that date in any zone.
    let midnight = Instant(date.days_since_epoch() * DAY);
    let window = Window::new(midnight.plus(Duration::days(-2)), midnight.plus(Duration::days(3)), zone.clone());
    Calendar::from_events([series.clone()])
        .range(zones, &window, &[])
        .into_iter()
        .find(|shown| shown.occurrence == Some(date))
        .map(|shown| Opened::meeting(series, date, shown.event, zones))
}

impl Opened {
    fn alone(stored: &event::Event, zones: &impl Zones) -> Opened {
        Opened {
            id: stored.id.clone(),
            occurrence: None,
            series: None,
            event: stored.clone(),
            repeat: repeat_of(stored),
            // One that stands for a meeting is never its series, even one
            // that is not laid out.
            scopes: vec![if stored.of.is_some() { Scope::This } else { Scope::All }],
            left_out: left_out(stored, stored.when.start_date(), zones),
            history: history_of(&[stored]),
        }
    }

    fn meeting(series: &event::Event, date: Date, shown: event::Event, zones: &impl Zones) -> Opened {
        Opened {
            id: series.id.clone(),
            occurrence: Some(date),
            series: Some(series.when.clone()),
            repeat: repeat_of(series),
            scopes: scopes_from(series, date, zones),
            left_out: left_out(series, date, zones),
            history: history_of(&[series, &shown]),
            event: shown,
        }
    }

    /// Whether it repeats by a rule Task cannot lay out: it shows once, and
    /// what looks like one event is every meeting of it.
    fn hides_meetings(&self) -> bool {
        self.event.recurrence.as_ref().is_some_and(|own| own.rule().is_none())
    }

    /// Whether a change for `scopes` (or a delete) is asked about first: it
    /// can be for more than one, or it is for more than what is on screen.
    pub fn asks(&self, scopes: &[Scope]) -> bool {
        scopes.len() > 1 || (self.hides_meetings() && !scopes.is_empty())
    }

    /// Whether it can be given a repeat: not a meeting whose series is gone.
    pub fn can_repeat(&self) -> bool {
        self.series.is_some() || self.event.of.is_none()
    }

    /// When what repeats is: for a meeting, its series.
    fn repeats_from(&self) -> &When {
        self.series.as_ref().unwrap_or(&self.event.when)
    }

    /// What the fields show for it.
    pub fn draft(&self, zone: &Zone, zones: &impl Zones) -> Draft {
        Draft::of(&self.event, self.repeat.clone(), zone, zones)
    }

    /// What the fields `now` change of it, and nothing else. An emptied
    /// title changes nothing: an event has one.
    pub fn change(&self, now: &Draft, zone: &Zone, zones: &impl Zones) -> Change {
        let was = self.draft(zone, zones);
        let (title, place) = (one_line(&now.title), now.place.trim());
        Change {
            title: (now.title != was.title && title != was.title && !title.is_empty()).then_some(title),
            place: (now.place != was.place && place != was.place).then(|| place.to_string()),
            notes: (now.notes != was.notes).then(|| now.notes.clone()),
            color: (now.color != was.color).then_some(now.color),
            when: if now.same_when(&was) {
                None
            } else {
                now.when(Some(&self.event.when), zone, zones)
            },
            recurrence: (now.repeat != was.repeat).then(|| now.repeat.clone()),
        }
    }

    /// Which meetings `change` can be for: none when there is nothing to
    /// save, one when there is nothing to ask. One meeting has no repeat of
    /// its own, so a new repeat is for all of them or from this one on, which
    /// is not the same even on the last.
    pub fn scopes_of(&self, change: &Change) -> Vec<Scope> {
        if change.is_empty() {
            return Vec::new();
        }
        if change.recurrence.is_none() {
            return self.scopes.clone();
        }
        let first = self.series.as_ref().map(When::start_date);
        if first.zip(self.occurrence).is_some_and(|(first, date)| first < date) {
            vec![Scope::ThisAndFollowing, Scope::All]
        } else {
            vec![Scope::All]
        }
    }

    /// What saving the fields `now` sends, for `scope`: none when they say
    /// what it was. `new_id` names the later half of a series that is split.
    pub fn edit(&self, now: &Draft, scope: Scope, new_id: &str, zone: &Zone, zones: &impl Zones) -> Option<EventAction> {
        let change = self.change(now, zone, zones);
        if change.is_empty() {
            return None;
        }
        Some(EventAction::Edit {
            id: self.id.clone(),
            scope,
            occurrence: self.occurrence,
            change,
            new_id: (scope == Scope::ThisAndFollowing).then(|| EventId(new_id.to_string())),
        })
    }

    /// What deleting it sends, for `scope`.
    pub fn delete(&self, scope: Scope) -> EventAction {
        EventAction::Delete {
            id: self.id.clone(),
            scope,
            occurrence: self.occurrence,
        }
    }
}

/// What takes a delete back: each event it removed or cut short, as it was.
pub fn put_back(before: &Calendar, after: &Calendar) -> Vec<EventAction> {
    before
        .iter()
        .filter(|event| after.get(&event.id) != Some(*event))
        .map(|event| EventAction::Replace { event: event.clone() })
        .collect()
}

// ── On screen ───────────────────────────────────────────────────────

/// The six colours, by name and dot.
const COLORS: [(Color, &str, &str); 6] = [
    (Color::Neutral, "Grey", "bg-slate-500"),
    (Color::Primary, "Violet", "bg-violet-500"),
    (Color::Success, "Green", "bg-emerald-500"),
    (Color::Warning, "Amber", "bg-amber-500"),
    (Color::Danger, "Red", "bg-rose-500"),
    (Color::Info, "Blue", "bg-sky-500"),
];

const HEADER: &str = "flex shrink-0 items-start gap-2 pb-2 pl-5 pr-3 pt-2 md:pt-[max(1.25rem,env(safe-area-inset-top,0px))]";

/// The title: as big as a page's own on a phone.
const TITLE: &str = "max-h-40 min-w-0 flex-1 py-[7px] text-[24px] font-semibold leading-[30px] tracking-tight md:py-2 md:text-[22px] md:leading-7 md:tracking-[-0.01em]";

const BODY: &str =
    "min-h-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain pt-1 pb-[max(0.75rem,env(safe-area-inset-bottom,0px))] md:px-3";

/// Rows that belong together: from a tablet up one surface, on a phone the
/// sheet's own ground.
const GROUP: &str = "flex flex-col md:mb-3 md:divide-y md:divide-foreground/[0.06] md:rounded-[20px] md:bg-foreground/[0.05]";

/// A field that is typed in, as wide as its row.
const FIELD: &str = "min-w-0 flex-1 self-stretch bg-transparent text-[17px] text-foreground outline-none placeholder:text-foreground/35 md:text-[16px] md:placeholder:text-muted-foreground";

/// A day or a time on a phone: its words, with the device's own field lying
/// clear over them, so a tap on the words opens its picker. The words turn
/// violet while it is open.
const PICK: &str =
    "relative flex h-11 shrink-0 items-center justify-end px-2 tabular-nums active:opacity-60 max-md:focus-within:text-primary md:contents";

/// The device's own date or time field: clear on a phone (the mark that
/// opens it in a browser as big as it), from a tablet up the value at the
/// row's right edge.
const PICKER: &str = "absolute inset-0 size-full appearance-none opacity-0 max-md:[&::-webkit-calendar-picker-indicator]:absolute max-md:[&::-webkit-calendar-picker-indicator]:inset-0 max-md:[&::-webkit-calendar-picker-indicator]:size-full md:static md:h-auto md:min-h-9 md:rounded-[12px] md:bg-foreground/[0.07] md:px-2.5 md:text-center md:text-[15px] md:text-foreground md:opacity-100 md:outline-none md:focus-visible:ring-2 md:focus-visible:ring-primary/60";

/// A word that does something: violet on a phone, the bright pill from a
/// tablet up.
const DONE: &str = "h-11 shrink-0 px-2 text-[17px] font-semibold text-primary active:opacity-60 disabled:opacity-40 md:order-2 md:rounded-full md:bg-primary md:px-5 md:text-[15px] md:text-primary-foreground md:transition-transform md:duration-150 md:active:scale-95 md:active:opacity-100 md:disabled:opacity-40";

/// The store the editor writes to, as a prop.
#[derive(Clone)]
struct EventStore(EventsRef);

impl PartialEq for EventStore {
    fn eq(&self, other: &EventStore) -> bool {
        same_handle(&self.0, &other.0)
    }
}

/// The words of one field.
#[derive(Clone, Copy, PartialEq)]
struct Words {
    text: Signal<String>,
    /// How often they were replaced from elsewhere. The field is keyed by it,
    /// so it is made again with the new ones, and the others keep the hand
    /// that is typing in them.
    epoch: Signal<u32>,
}

impl Words {
    fn become_these(&mut self, wanted: &str) {
        if *self.text.peek() != wanted {
            self.text.set(wanted.to_string());
            self.epoch += 1;
        }
    }
}

fn use_words(first: &str) -> Words {
    Words {
        text: use_signal(|| first.to_string()),
        epoch: use_signal(|| 0),
    }
}

/// The fields as signals, the words apart from the rest: typing redraws
/// nothing, and nothing is written back into a field that is typed in (on a
/// phone that lands a frame late and eats the next letter).
#[derive(Clone, Copy, PartialEq)]
struct Fields {
    title: Words,
    place: Words,
    notes: Words,
    /// Everything but the words, which it holds as they were at the start.
    rest: Signal<Draft>,
}

impl Fields {
    fn now(&self) -> Draft {
        Draft {
            title: self.title.text.peek().clone(),
            place: self.place.text.peek().clone(),
            notes: self.notes.text.peek().clone(),
            ..self.rest.peek().clone()
        }
    }

    fn follow(&mut self, was: &Draft, now: &Draft) {
        let next = self.now().follow(was, now);
        self.title.become_these(&next.title);
        self.place.become_these(&next.place);
        self.notes.become_these(&next.notes);
        set_if_changed(&mut self.rest, next);
    }
}

fn use_fields(first: &Draft) -> Fields {
    Fields {
        title: use_words(&first.title),
        place: use_words(&first.place),
        notes: use_words(&first.notes),
        rest: use_signal(|| first.clone()),
    }
}

/// The question a repeating event asks before it is saved or deleted.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    deleting: bool,
    scopes: Vec<Scope>,
}

/// The editor, over the calendar. A new event is written by Save (or Enter
/// in its title); one that exists is saved by closing it, whichever way.
/// `on_close` is called once, when it is done or the event is gone.
#[component]
pub fn EventEditor(services: CalendarServices, editing: Editing, on_close: EventHandler<()>) -> Element {
    // Handed another event while it is open, it starts again with that one.
    let which = format!("{editing:?}");
    rsx! {
        for which in [which] {
            OpenEditor { key: "{which}", store: EventStore(services.events.clone()), editing: editing.clone(), on_close }
        }
    }
}

#[component]
fn OpenEditor(store: EventStore, editing: Editing, on_close: EventHandler<()>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let stored = use_signal(|| match &editing {
        Editing::New { .. } => None,
        Editing::Existing { id, date } => find(&store.0.calendar(), id, *date, &environment.zone(), &environment),
    });
    let first = use_hook(|| {
        let zone = environment.zone();
        let of_new = |title: &str, when: When| Draft::of(&event::Event::new("", title, when), None, &zone, &environment);
        Rc::new(match (&editing, &*stored.peek()) {
            (_, Some(opened)) => opened.draft(&zone, &environment),
            (Editing::New { when, title }, None) => of_new(title, when.clone()),
            // Gone before it opened: nothing is drawn, and the feed closes it.
            (Editing::Existing { .. }, None) => of_new("", When::all_day(environment.today())),
        })
    });
    let fields = use_fields(&first);
    let mut asking = use_signal(|| None::<Asked>);
    let blank = use_memo(move || fields.title.text.read().trim().is_empty());

    // Once: a second tap while the sheet is on its way out does nothing.
    let mut closed = use_signal(|| false);
    let close = use_callback(move |()| {
        if !*closed.peek() {
            closed.set(true);
            on_close.call(());
        }
    });

    {
        let (events, environment, editing) = (store.0.clone(), environment.clone(), editing.clone());
        let (mut stored, mut fields) = (stored, fields);
        use_feed(
            move || events.changes(),
            move |calendar: Calendar| {
                let Editing::Existing { id, date } = &editing else { return };
                let zone = environment.zone();
                let Some(now) = find(&calendar, id, *date, &zone, &environment) else {
                    // Said, or the fields go from under the hands of whoever
                    // is typing in them. What this one did itself has a toast.
                    let title = stored.peek().as_ref().map(|was| was.event.title.clone());
                    if let Some(title) = title
                        && !*closed.peek()
                    {
                        toasts.show("Event is gone", Some(&title), None);
                    }
                    close.call(());
                    return;
                };
                let was = stored.peek().as_ref().map(|was| was.draft(&zone, &environment));
                if let Some(was) = was {
                    fields.follow(&was, &now.draft(&zone, &environment));
                }
                set_if_changed(&mut stored, Some(now));
            },
        );
    }

    let save = {
        let (store, environment) = (store.clone(), environment.clone());
        use_callback(move |scope: Scope| {
            let (zone, now, new_id) = (environment.zone(), fields.now(), environment.new_id());
            let opened = stored.peek().clone();
            let action = match &opened {
                Some(opened) => opened.edit(&now, scope, &new_id, &zone, &environment),
                None => now.event(&new_id, &zone, &environment).map(|event| EventAction::Add { event }),
            };
            if *closed.peek() || (action.is_none() && opened.is_none()) {
                return;
            }
            if let Some(action) = action
                && let Err(why) = store.0.execute(action)
            {
                toasts.show("Could not save that", Some(&why.to_string()), None);
                return;
            }
            close.call(());
        })
    };
    // Done with an event that exists: save what changed, asking first which
    // meetings it is for when that makes a difference.
    let finish = {
        let environment = environment.clone();
        use_callback(move |()| {
            let (scopes, asks) = match &*stored.peek() {
                Some(opened) => {
                    let scopes = opened.scopes_of(&opened.change(&fields.now(), &environment.zone(), &environment));
                    let asks = opened.asks(&scopes);
                    (scopes, asks)
                }
                None => return,
            };
            if asks {
                asking.set(Some(Asked { deleting: false, scopes }));
            } else if let Some(only) = scopes.first() {
                save.call(*only);
            } else {
                close.call(());
            }
        })
    };
    // Left some other way (the browser's own Back): what changed is saved
    // here too, unless it has to be asked which meetings it is for.
    use_drop({
        let (store, environment) = (store.clone(), environment.clone());
        move || {
            if *closed.peek() {
                return;
            }
            let Some(opened) = stored.peek().clone() else { return };
            let (zone, now) = (environment.zone(), fields.now());
            let scopes = opened.scopes_of(&opened.change(&now, &zone, &environment));
            if !opened.asks(&scopes)
                && let [only] = scopes.as_slice()
                && let Some(action) = opened.edit(&now, *only, &environment.new_id(), &zone, &environment)
            {
                let _ = store.0.execute(action);
            }
        }
    });
    // Closed by the X, Escape or a tap beside it. A new event is not written
    // by that, but what was typed can still be had.
    let dismiss = {
        let (store, environment, first) = (store.clone(), environment.clone(), first.clone());
        use_callback(move |()| {
            if stored.peek().is_some() {
                finish.call(());
                return;
            }
            let now = fields.now();
            if now != *first
                && let Some(event) = now.named().event(&environment.new_id(), &environment.zone(), &environment)
            {
                let (events, title) = (store.0.clone(), event.title.clone());
                let undo = Undo::new(move || {
                    let _ = events.execute(EventAction::Add { event: event.clone() });
                });
                toasts.show("Event not added", Some(&title), Some(undo));
            }
            close.call(());
        })
    };
    let remove = {
        let (store, environment) = (store.clone(), environment.clone());
        use_callback(move |scope: Scope| {
            let Some(opened) = stored.peek().clone() else { return };
            let action = opened.delete(scope);
            let before = store.0.calendar();
            let back = before
                .apply(&environment, &action)
                .map(|after| put_back(&before, &after))
                .unwrap_or_default();
            if let Err(why) = store.0.execute(action) {
                toasts.show("Could not delete that", Some(&why.to_string()), None);
                return;
            }
            let events = store.0.clone();
            let undo = Undo::new(move || {
                for action in &back {
                    let _ = events.execute(action.clone());
                }
            });
            toasts.show("Event deleted", Some(&opened.event.title), Some(undo));
            close.call(());
        })
    };
    let ask_remove = use_callback(move |()| {
        let known = stored
            .peek()
            .as_ref()
            .map(|opened| (opened.scopes.clone(), opened.asks(&opened.scopes)));
        let Some((scopes, asks)) = known else { return };
        if asks {
            asking.set(Some(Asked { deleting: true, scopes }));
        } else if let Some(only) = scopes.first() {
            remove.call(*only);
        }
    });
    // A meeting that was left out is one again, at once: it is another day of
    // the calendar, and no field of this one.
    let restore = {
        let store = store.clone();
        use_callback(move |date: Date| {
            let id = stored.peek().as_ref().map(|opened| opened.id.clone());
            let Some(id) = id else { return };
            let skip = move |on: bool| EventAction::Skip { id: id.clone(), date, on };
            if let Err(why) = store.0.execute(skip(false)) {
                toasts.show("Could not put that back", Some(&why.to_string()), None);
                return;
            }
            let events = store.0.clone();
            let undo = Undo::new(move || {
                let _ = events.execute(skip(true));
            });
            toasts.show("Put back", Some(&date_short(date)), Some(undo));
        })
    };
    // Back from the question to the fields. The question had the keyboard, and
    // Escape is only heard where that is.
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let unask = use_callback(move |()| {
        asking.set(None);
        let at = panel.peek().clone();
        if let Some(at) = at {
            spawn(async move {
                let _ = at.set_focus(true).await;
            });
        }
    });
    // Escape, or a tap beside it: out of the question first, then of it all.
    let step_out = use_callback(move |()| {
        let is_asking = asking.peek().is_some();
        if is_asking {
            unask.call(());
        } else {
            dismiss.call(());
        }
    });
    let is_new = matches!(editing, Editing::New { .. });
    let done = use_callback(move |()| {
        if is_new {
            save.call(Scope::All);
        } else {
            finish.call(());
        }
    });

    let opened = stored.read().clone();
    if opened.is_none() && !is_new {
        return rsx! {};
    }
    let read_only = opened.clone().filter(|opened| opened.event.is_read_only());
    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/55 supports-[backdrop-filter]:backdrop-blur-[2px]",
            onclick: move |_| step_out.call(()),
        }
        // What the keyboard leaves of the screen; the sheet stands at its foot.
        div { class: "pointer-events-none fixed inset-x-0 top-[var(--vv-top,0px)] z-50 flex h-[var(--vv-h,100dvh)] flex-col justify-end pt-[calc(env(safe-area-inset-top,0px)+1.5rem)] md:inset-x-auto md:right-0 md:w-[24rem] md:pt-0",
            div {
                class: "pointer-events-auto relative flex max-h-full min-h-0 flex-col overflow-hidden rounded-t-[30px] bg-popover text-foreground shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:h-full md:rounded-none md:rounded-l-[24px]",
                role: "dialog",
                aria_modal: "true",
                aria_label: if is_new { "New event" } else { "Event" },
                "data-testid": "event-editor",
                tabindex: "-1",
                // So Escape is heard here; a new event's title takes it instead.
                onmounted: move |mounted: Event<MountedData>| {
                    panel.set(Some(mounted.data()));
                    if !is_new {
                        spawn(async move {
                            let _ = mounted.data().set_focus(true).await;
                        });
                    }
                },
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    // The calendar's own keys are not for what is typed here.
                    event.stop_propagation();
                    if event.key() == Key::Named(NamedKey::Escape) {
                        step_out.call(());
                    }
                },
                div { class: "mx-auto mt-2 h-[5px] w-9 shrink-0 rounded-full bg-foreground/20 md:hidden" }
                if let Some(opened) = read_only {
                    ReadOnly { opened, on_close: close }
                } else {
                    TitleRow {
                        fields,
                        is_new,
                        disabled: is_new && blank(),
                        on_done: done,
                        on_cancel: dismiss,
                    }
                    Rows { fields, opened, on_restore: restore, on_delete: ask_remove }
                }
                if let Some(Asked { deleting, scopes }) = asking() {
                    Question {
                        deleting,
                        scopes,
                        on_choose: move |scope: Scope| {
                            asking.set(None);
                            if deleting {
                                remove.call(scope);
                            } else {
                                save.call(scope);
                            }
                        },
                        on_discard: close,
                        on_back: unask,
                    }
                }
            }
        }
    }
}

/// The title, as the sheet's heading, with the word that ends it. On a phone
/// a new event's X stands where the rows have their symbols.
#[component]
fn TitleRow(fields: Fields, is_new: bool, disabled: bool, on_done: EventHandler<()>, on_cancel: EventHandler<()>) -> Element {
    let mut title = fields.title.text;
    let epoch = *fields.title.epoch.read();
    let words = title.peek().clone();
    let rows = use_memo(move || lines(&title.read(), 22, 4));
    rsx! {
        div { class: HEADER,
            if is_new {
                Close { on_close: on_cancel, leads: true }
            }
            // A list of one, so a new epoch is a new field.
            for epoch in [epoch] {
                textarea {
                    key: "{epoch}",
                    rows: "{rows()}",
                    class: "{TITLE} resize-none bg-transparent text-foreground outline-none [field-sizing:content] placeholder:text-foreground/35 md:placeholder:text-muted-foreground",
                    aria_label: "Event title",
                    placeholder: "Event title",
                    enterkeyhint: "done",
                    initial_value: "{words}",
                    onmounted: move |mounted: Event<MountedData>| {
                        if is_new {
                            spawn(async move {
                                let _ = mounted.data().set_focus(true).await;
                            });
                        }
                    },
                    oninput: move |event| title.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                            event.prevent_default();
                            on_done.call(());
                        }
                    },
                }
            }
            button {
                r#type: "button",
                class: DONE,
                disabled,
                onclick: move |_| on_done.call(()),
                if is_new { "Save" } else { "Done" }
            }
        }
    }
}

/// The X the sheet closes with: plain on a phone, round from a tablet up.
#[component]
fn Close(
    on_close: EventHandler<()>,
    /// Whether it stands before the title on a phone, over the symbols.
    #[props(default)]
    leads: bool,
) -> Element {
    let place = if leads {
        "max-md:-ml-[11px] max-md:-mr-[5px] md:order-1"
    } else {
        ""
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex size-11 shrink-0 items-center justify-center text-foreground/70 active:opacity-60 md:rounded-full md:bg-foreground/[0.07] md:text-foreground md:transition-transform md:duration-150 md:active:scale-95 md:active:opacity-100 [&>svg]:size-[22px] md:[&>svg]:size-[18px] {place}",
            aria_label: "Close",
            onclick: move |_| on_close.call(()),
            X { size: 22 }
        }
    }
}

/// One row. On a phone: its symbol, what it holds from the same line on as
/// every other row, and a hairline under that to the edge. From a tablet up
/// it is a line of its group, and the symbol stays away.
#[component]
fn Row(symbol: Element, children: Element) -> Element {
    rsx! {
        div { class: "flex items-start gap-3.5 pl-5 md:block md:pl-0",
            span { class: "flex h-[54px] w-[22px] shrink-0 items-center justify-center text-foreground/50 md:hidden", {symbol} }
            div { class: "relative flex min-h-[54px] min-w-0 flex-1 items-center justify-between gap-3 border-b border-foreground/7 pr-5 text-[17px] text-foreground md:border-b-0 md:px-4 md:text-[16px]",
                {children}
            }
        }
    }
}

/// Everything under the title: when, colour, place and notes, what it is
/// linked to, what happened to it, and Delete.
#[component]
fn Rows(fields: Fields, opened: Option<Opened>, on_restore: EventHandler<Date>, on_delete: EventHandler<()>) -> Element {
    let (mut rest, mut place, mut notes) = (fields.rest, fields.place.text, fields.notes.text);
    let draft = rest.read().clone();
    let (place_epoch, notes_epoch) = (*fields.place.epoch.read(), *fields.notes.epoch.read());
    let (place_words, notes_words) = (place.peek().clone(), notes.peek().clone());
    let notes_rows = use_memo(move || lines(&notes.read(), 34, 8));
    let environment = use_environment();
    let today = environment.today();
    let own_rule = opened
        .as_ref()
        .and_then(|opened| Some((opened.repeat.as_deref()?, opened.repeats_from())));
    let choices = repeat_choices(own_rule, &environment);
    let can_repeat = opened.as_ref().is_none_or(Opened::can_repeat);
    let skipped = opened.as_ref().map(|opened| opened.left_out.clone()).unwrap_or_default();
    rsx! {
        div { class: BODY,
            div { class: GROUP,
                Row { symbol: rsx! { Clock { size: 22 } },
                    span { class: "min-w-0 truncate", "All day" }
                    div { class: "flex shrink-0 [&>button]:tap",
                        Switch {
                            label: "All day",
                            on: draft.all_day,
                            on_toggle: move |on: bool| rest.with_mut(|draft| draft.set_all_day(on)),
                        }
                    }
                }
                WhenRow {
                    label: "Starts",
                    at: draft.start,
                    today,
                    all_day: draft.all_day,
                    on_date: move |date: Date| rest.with_mut(|draft| draft.set_start(DateTime::new(date, draft.start.time))),
                    on_time: move |time: TimeOfDay| rest.with_mut(|draft| draft.set_start(DateTime::new(draft.start.date, time))),
                }
                WhenRow {
                    label: "Ends",
                    at: draft.end,
                    today,
                    all_day: draft.all_day,
                    earliest: Some(draft.start.date),
                    on_date: move |date: Date| rest.with_mut(|draft| draft.set_end_date(date)),
                    on_time: move |time: TimeOfDay| rest.with_mut(|draft| draft.set_end_time(time)),
                }
                if can_repeat {
                    RepeatRow {
                        picked: draft.repeat.clone().unwrap_or_default(),
                        choices,
                        on_pick: move |rule: String| rest.with_mut(|draft| draft.repeat = (!rule.is_empty()).then_some(rule)),
                    }
                }
                if !skipped.is_empty() {
                    LeftOut { dates: skipped, today, on_restore }
                }
            }
            div { class: GROUP,
                ColorRow { picked: draft.color, on_pick: move |color: Color| rest.with_mut(|draft| draft.color = color) }
            }
            div { class: GROUP,
                Row { symbol: rsx! { MapPin { size: 22 } },
                    for epoch in [place_epoch] {
                        input {
                            key: "{epoch}",
                            r#type: "text",
                            class: FIELD,
                            aria_label: "Place",
                            placeholder: "Place",
                            initial_value: "{place_words}",
                            oninput: move |event| place.set(event.value()),
                        }
                    }
                }
                Row { symbol: rsx! { TextAlignStart { size: 22 } },
                    for epoch in [notes_epoch] {
                        textarea {
                            key: "{epoch}",
                            rows: "{notes_rows()}",
                            class: "{FIELD} block resize-none py-[14.5px] leading-6 [field-sizing:content] md:min-h-24 md:py-3.5",
                            aria_label: "Notes",
                            placeholder: "Notes",
                            initial_value: "{notes_words}",
                            oninput: move |event| notes.set(event.value()),
                        }
                    }
                }
            }
            if let Some(opened) = opened {
                About { opened }
                div { class: GROUP,
                    button {
                        r#type: "button",
                        class: "flex min-h-[54px] w-full items-center gap-3.5 px-5 text-left text-[17px] text-rose-400 active:bg-foreground/5 [&>svg]:size-[22px] md:gap-3 md:rounded-[20px] md:px-4 md:text-[16px] md:active:bg-foreground/[0.04] md:[&>svg]:size-[17px]",
                        onclick: move |_| on_delete.call(()),
                        Trash { size: 22 }
                        "Delete event"
                    }
                }
            }
        }
    }
}

/// One end of the event: its day, and its time unless it is all day, in the
/// device's own pickers. A day before `earliest` is not taken.
#[component]
fn WhenRow(
    label: String,
    at: DateTime,
    today: Date,
    all_day: bool,
    #[props(default)] earliest: Option<Date>,
    on_date: EventHandler<Date>,
    on_time: EventHandler<TimeOfDay>,
) -> Element {
    // Drawn again when a field is left, so one that was left half typed (or
    // on a day that was not taken) shows what is set.
    let mut left = use_signal(|| 0u32);
    let _ = *left.read();
    let time = format!("{:02}:{:02}", at.time.hour(), at.time.minute());
    let (day_said, time_said) = (day_words(at.date, today), time_words(at.time));
    rsx! {
        Row { symbol: rsx! {},
            span { class: "min-w-0 truncate", "{label}" }
            div { class: "-mr-2 flex shrink-0 items-center md:mr-0 md:gap-2",
                label { class: PICK,
                    span { class: "whitespace-nowrap md:hidden", "{day_said}" }
                    input {
                        r#type: "date",
                        class: "{PICKER} md:w-[8.75rem]",
                        aria_label: "{label}, day",
                        min: earliest.map(|date| date.to_string()),
                        value: "{at.date}",
                        onchange: move |event| {
                            if let Some(date) = typed_date(&event.value()) {
                                on_date.call(date);
                            }
                        },
                        onblur: move |_| left += 1,
                    }
                }
                if !all_day {
                    // As wide for every hour, so the days line up too.
                    label { class: "{PICK} min-w-[5.75rem]",
                        span { class: "whitespace-nowrap md:hidden", "{time_said}" }
                        input {
                            r#type: "time",
                            class: "{PICKER} md:w-[7.25rem]",
                            aria_label: "{label}, time",
                            value: "{time}",
                            onchange: move |event| {
                                if let Ok(time) = event.value().parse::<TimeOfDay>() {
                                    on_time.call(time);
                                }
                            },
                            onblur: move |_| left += 1,
                        }
                    }
                }
            }
        }
    }
}

/// How it repeats, in the device's own picker. On a phone that lies clear
/// over the whole row.
#[component]
fn RepeatRow(picked: String, choices: Vec<(String, String)>, on_pick: EventHandler<String>) -> Element {
    let said = choices
        .iter()
        .find(|(rule, _)| *rule == picked)
        .map(|(_, words)| words.clone())
        .unwrap_or_default();
    rsx! {
        Row { symbol: rsx! { Repeat { size: 22 } },
            span { class: "shrink-0", "Repeats" }
            div { class: "flex min-w-0 items-center text-foreground/45 active:opacity-60 md:relative md:text-muted-foreground md:active:opacity-100",
                span { class: "min-w-0 truncate md:hidden", "{said}" }
                select {
                    class: "absolute inset-0 size-full appearance-none opacity-0 md:static md:h-auto md:min-h-9 md:w-auto md:max-w-[13.5rem] md:truncate md:rounded-[12px] md:bg-transparent md:pl-2 md:pr-6 md:text-right md:text-[16px] md:opacity-100 md:outline-none md:[field-sizing:content] md:[text-align-last:right] md:focus-visible:ring-2 md:focus-visible:ring-primary/60",
                    aria_label: "Repeats",
                    onchange: move |event| on_pick.call(event.value()),
                    for (rule, words) in choices {
                        option { key: "{words}", value: "{rule}", selected: rule == picked, "{words}" }
                    }
                }
                span { class: "pointer-events-none absolute right-0 hidden md:block",
                    ChevronsUpDown { size: 15 }
                }
            }
        }
    }
}

/// The meetings its series leaves out, each with the way back.
#[component]
fn LeftOut(dates: Vec<Date>, today: Date, on_restore: EventHandler<Date>) -> Element {
    let days: Vec<(Date, String)> = dates.into_iter().map(|date| (date, day_words(date, today))).collect();
    rsx! {
        Row { symbol: rsx! { CalendarX { size: 22 } },
            div { class: "flex min-w-0 flex-1 flex-col",
                for (date, words) in days {
                    div { key: "{date}", class: "flex min-h-[54px] items-center justify-between gap-3",
                        span { class: "min-w-0 truncate text-foreground/45 md:text-muted-foreground", "Not on {words}" }
                        button {
                            r#type: "button",
                            class: "-mr-2 h-11 shrink-0 px-2 font-medium text-foreground/70 active:opacity-60 md:hover:text-foreground",
                            aria_label: "Put {words} back",
                            onclick: move |_| on_restore.call(date),
                            "Put back"
                        }
                    }
                }
            }
        }
    }
}

/// The six colours as dots, a finger wide each. The one it has wears a ring
/// on a phone, a check from a tablet up.
#[component]
fn ColorRow(picked: Color, on_pick: EventHandler<Color>) -> Element {
    rsx! {
        Row { symbol: rsx! { Palette { size: 22 } },
            span { class: "hidden shrink-0 md:block", "Colour" }
            div { class: "-mx-2.5 flex min-w-0 flex-1 justify-between md:-mr-2 md:ml-0 md:justify-end", role: "radiogroup", aria_label: "Colour",
                for (color, name, dot) in COLORS {
                    button {
                        key: "{name}",
                        r#type: "button",
                        role: "radio",
                        aria_checked: if color == picked { "true" } else { "false" },
                        aria_label: "{name}",
                        class: "group flex h-11 min-w-0 max-w-11 flex-1 items-center justify-center md:max-w-10",
                        onclick: move |_| on_pick.call(color),
                        span {
                            class: "flex size-6 shrink-0 items-center justify-center rounded-full text-white transition-transform duration-150 group-active:scale-90 md:size-7 {dot}",
                            class: if color == picked { "max-md:ring-2 max-md:ring-foreground/90 max-md:ring-offset-[3px] max-md:ring-offset-popover" },
                            if color == picked {
                                span { class: "hidden md:block", Check { size: 14 } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What an event says beside its fields: the app it is from, what it is
/// linked to, and what happened to it. Nothing at all for most.
#[component]
fn About(opened: Opened) -> Element {
    let environment = use_environment();
    let zone = environment.zone();
    let app = opened.event.app.as_ref().map(|app| capital(&app.app));
    let past: Vec<String> = opened
        .history
        .iter()
        .map(|note| {
            let day = environment.zoned(&zone, note.at).map(|at| format!("{}: ", date_short(at.date())));
            format!("{}{}", day.unwrap_or_default(), note.text)
        })
        .collect();
    let has_links = !opened.event.links.is_empty();
    rsx! {
        if app.is_some() || has_links {
            div { class: GROUP,
                if let Some(app) = app {
                    SaidRow { symbol: rsx! { AppWindow { size: 22 } }, label: "From", words: app }
                }
                if has_links {
                    Row { symbol: rsx! { LinkSymbol { size: 22 } },
                        div { class: "flex min-w-0 flex-1 flex-col",
                            for (at, link) in opened.event.links.iter().enumerate() {
                                LinkLine {
                                    key: "{at}",
                                    target: link.target().to_string(),
                                    words: link_words(link.target(), link.shown()),
                                    relation: link.relation().replace(['-', '_'], " "),
                                }
                            }
                        }
                    }
                }
            }
        }
        if !past.is_empty() {
            div { class: GROUP,
                Row { symbol: rsx! { FileClock { size: 22 } },
                    div { class: "flex min-w-0 flex-1 flex-col gap-3 py-4 text-[15px] leading-[22px] text-foreground/45 md:py-3.5 md:text-muted-foreground",
                        for (at, line) in past.into_iter().enumerate() {
                            p { key: "{at}", class: "break-words", "{line}" }
                        }
                    }
                }
            }
        }
    }
}

/// One thing an event is linked to: an address opens in the browser, another
/// app's own link only says what it is.
#[component]
fn LinkLine(target: String, words: String, relation: String) -> Element {
    rsx! {
        div { class: "flex min-h-[54px] items-center justify-between gap-3",
            if is_web(&target) {
                a {
                    class: "flex min-h-11 min-w-0 flex-1 items-center text-primary active:opacity-60 md:hover:underline",
                    href: "{target}",
                    target: "_blank",
                    rel: "noopener noreferrer",
                    span { class: "min-w-0 truncate", "{words}" }
                }
            } else {
                span { class: "min-w-0 truncate", title: "{target}", "{words}" }
            }
            if !relation.is_empty() {
                span { class: "shrink-0 text-foreground/45 md:text-muted-foreground", "{relation}" }
            }
        }
    }
}

/// An event another app owns: what it says, and nothing to change.
#[component]
fn ReadOnly(opened: Opened, on_close: EventHandler<()>) -> Element {
    let environment = use_environment();
    let draft = opened.draft(&environment.zone(), &environment);
    let is_one_day = draft.all_day && draft.start.date == draft.end.date;
    let (start, end) = (said(draft.start, draft.all_day), said(draft.end, draft.all_day));
    let repeats = draft
        .repeat
        .as_deref()
        .map(|rule| repeat_words(rule, opened.repeats_from(), &environment));
    rsx! {
        div { class: HEADER,
            h2 { class: "{TITLE} overflow-y-auto break-words", "{draft.title}" }
            Close { on_close }
        }
        div { class: BODY,
            div { class: GROUP,
                if is_one_day {
                    SaidRow { symbol: rsx! { Clock { size: 22 } }, label: "All day", words: start }
                } else {
                    SaidRow { symbol: rsx! { Clock { size: 22 } }, label: "Starts", words: start }
                    SaidRow { symbol: rsx! {}, label: "Ends", words: end }
                }
                if let Some(repeats) = repeats {
                    SaidRow { symbol: rsx! { Repeat { size: 22 } }, label: "Repeats", words: repeats }
                }
            }
            if !draft.place.is_empty() || !draft.notes.is_empty() {
                div { class: GROUP,
                    if !draft.place.is_empty() {
                        Row { symbol: rsx! { MapPin { size: 22 } },
                            p { class: "min-w-0 break-words py-3.5 leading-6", "{draft.place}" }
                        }
                    }
                    if !draft.notes.is_empty() {
                        Row { symbol: rsx! { TextAlignStart { size: 22 } },
                            p { class: "min-w-0 whitespace-pre-wrap break-words py-3.5 leading-6", "{draft.notes}" }
                        }
                    }
                }
            }
            About { opened }
        }
    }
}

/// A row that only says its value.
#[component]
fn SaidRow(symbol: Element, label: String, words: String) -> Element {
    rsx! {
        Row { symbol,
            span { class: "shrink-0", "{label}" }
            span { class: "min-w-0 break-words py-3.5 text-right leading-6 text-foreground/45 md:text-muted-foreground", "{words}" }
        }
    }
}

fn scope_words(scope: Scope) -> &'static str {
    SCOPES.iter().find(|(known, _)| *known == scope).map_or("", |(_, words)| *words)
}

/// What is asked before a save or a delete: which meetings, or, where it can
/// only be all of them, whether all of them.
fn question_words(deleting: bool, scopes: &[Scope]) -> &'static str {
    match (deleting, scopes.len() > 1) {
        (true, true) => "Delete which events?",
        (false, true) => "Change which events?",
        (true, false) => "It repeats. Delete every one?",
        (false, false) => "It repeats. Change every one?",
    }
}

/// An answer of the question, and its words with the hairline over them.
const ANSWER: &str = "flex w-full pl-5 text-left text-[17px] active:bg-foreground/5 md:border-t md:border-foreground/[0.08] md:pl-4 md:text-[16px] md:hover:bg-foreground/[0.04] md:active:bg-foreground/[0.06]";
const ANSWER_WORDS: &str = "flex min-h-[54px] min-w-0 flex-1 items-center border-t border-foreground/7 pr-5 md:border-t-0 md:pr-4";

/// Which meetings a save or a delete is for, over the foot of the sheet. A
/// tap beside it goes back to the fields.
#[component]
fn Question(
    deleting: bool,
    scopes: Vec<Scope>,
    on_choose: EventHandler<Scope>,
    on_discard: EventHandler<()>,
    on_back: EventHandler<()>,
) -> Element {
    let title = question_words(deleting, &scopes);
    let ink = if deleting { "text-rose-400" } else { "text-foreground" };
    rsx! {
        div {
            class: "absolute inset-0 z-30 flex flex-col justify-end bg-black/60 md:px-3 md:pb-[max(0.75rem,env(safe-area-inset-bottom,0px))] md:pt-3",
            onclick: move |_| on_back.call(()),
            div {
                class: "overflow-hidden rounded-t-[30px] bg-popover pb-[max(0.75rem,env(safe-area-inset-bottom,0px))] pt-2 shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:rounded-[20px] md:pb-0 md:pt-0 md:shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)]",
                role: "alertdialog",
                aria_label: "{title}",
                tabindex: "-1",
                onmounted: move |mounted: Event<MountedData>| {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                },
                onclick: move |event| event.stop_propagation(),
                p { class: "px-5 pb-2.5 pt-3.5 text-[15px] font-semibold text-foreground/50 md:px-4 md:text-[13px] md:font-medium md:text-muted-foreground", "{title}" }
                for scope in scopes {
                    button {
                        key: "{scope_words(scope)}",
                        r#type: "button",
                        class: "{ANSWER} {ink}",
                        onclick: move |_| on_choose.call(scope),
                        span { class: ANSWER_WORDS, "{scope_words(scope)}" }
                    }
                }
                if !deleting {
                    button {
                        r#type: "button",
                        class: "{ANSWER} text-foreground/50 md:text-muted-foreground",
                        onclick: move |_| on_discard.call(()),
                        span { class: ANSWER_WORDS, "Discard changes" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use event::{AppLink, Replaces};
    use event_fake::MemoryEvents;
    use kit::{Device, Environment, KitProvider};
    use time::{FixedZones, Offset, Rules, ZoneTable};

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn clock(text: &str) -> TimeOfDay {
        text.parse().expect("a time of day")
    }

    /// "2026-12-11 22:00", on a wall.
    fn on(text: &str) -> DateTime {
        let (date, time) = text.split_once(' ').expect("a day and a time");
        DateTime::new(day(date), clock(time))
    }

    fn instant(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("an instant")
    }

    /// New York in 2026: five hours behind, four from March 8 to November 1.
    fn new_york() -> (Zone, ZoneTable) {
        let rules = Rules {
            initial: Offset(-5 * 3600),
            changes: vec![
                (instant("2026-03-08T07:00:00Z"), Offset(-4 * 3600)),
                (instant("2026-11-01T06:00:00Z"), Offset(-5 * 3600)),
            ],
        };
        (Zone::new("America/New_York"), ZoneTable::new().with("America/New_York", rules))
    }

    fn timed(from: &str, to: &str) -> When {
        When::timed(Zoned::utc(instant(from)), Zoned::utc(instant(to))).expect("a span")
    }

    fn drafted(when: When) -> Draft {
        Draft::of(&event::Event::new("e", "Dinner", when), None, &Zone::utc(), &FixedZones)
    }

    fn said_when(draft: &Draft) -> When {
        draft.when(None, &Zone::utc(), &FixedZones).expect("a time")
    }

    /// Every Friday at 9, from December 4.
    fn standup(rule: &str) -> Calendar {
        let mut series = event::Event::new("standup", "Standup", timed("2026-12-04T09:00:00Z", "2026-12-04T09:30:00Z"));
        series.recurrence = Some(Recurrence::new(rule));
        Calendar::from_events([series])
    }

    fn open(calendar: &Calendar, id: &str, date: Option<&str>) -> Option<Opened> {
        find(calendar, &EventId(id.into()), date.map(day), &Zone::utc(), &FixedZones)
    }

    fn draft_of(opened: &Opened) -> Draft {
        opened.draft(&Zone::utc(), &FixedZones)
    }

    fn change_of(opened: &Opened, now: &Draft) -> Change {
        opened.change(now, &Zone::utc(), &FixedZones)
    }

    fn after<'a>(calendar: &Calendar, actions: impl IntoIterator<Item = &'a EventAction>) -> Calendar {
        actions
            .into_iter()
            .fold(calendar.clone(), |now, action| now.apply(&FixedZones, action).expect("allowed"))
    }

    fn save(calendar: &Calendar, opened: &Opened, now: &Draft, scope: Scope) -> Calendar {
        after(calendar, &opened.edit(now, scope, "later", &Zone::utc(), &FixedZones))
    }

    // ── the fields ──

    #[test]
    fn moving_the_start_keeps_the_length() {
        let mut draft = drafted(timed("2026-12-11T22:00:00Z", "2026-12-12T01:00:00Z"));
        draft.set_start(on("2026-12-13 23:30"));
        assert_eq!((draft.start, draft.end), (on("2026-12-13 23:30"), on("2026-12-14 02:30")));
        assert_eq!(said_when(&draft), timed("2026-12-13T23:30:00Z", "2026-12-14T02:30:00Z"));
    }

    #[test]
    fn an_end_is_never_before_the_start() {
        let mut draft = drafted(timed("2026-12-11T22:00:00Z", "2026-12-12T01:00:00Z"));
        draft.set_end_date(day("2026-12-03"));
        assert_eq!(draft.end, on("2026-12-12 01:00"), "a day before the start is not taken");
        draft.set_end_date(day("2026-12-11"));
        assert_eq!(draft.end, on("2026-12-11 22:15"), "01:00 on the first day is before it starts");
    }

    #[test]
    fn an_end_past_midnight_is_the_next_day_and_can_come_back() {
        let mut draft = drafted(timed("2026-12-11T22:00:00Z", "2026-12-11T23:00:00Z"));
        draft.set_end_time(clock("01:00"));
        assert_eq!(draft.end, on("2026-12-12 01:00"));
        draft.set_end_time(clock("23:45"));
        assert_eq!(draft.end, on("2026-12-11 23:45"), "typed digit by digit, the day follows the time");
        let mut trip = drafted(timed("2026-12-11T10:00:00Z", "2026-12-13T12:00:00Z"));
        trip.set_end_time(clock("08:00"));
        assert_eq!(
            trip.end,
            on("2026-12-13 08:00"),
            "more than a day long, the day is the one that was picked"
        );
    }

    #[test]
    fn a_day_that_was_picked_stays_when_the_time_is_set() {
        let mut draft = drafted(timed("2026-12-11T10:00:00Z", "2026-12-11T11:00:00Z"));
        draft.set_end_date(day("2026-12-12"));
        for time in ["01:00", "12:00", "09:00"] {
            draft.set_end_time(clock(time));
            assert_eq!(draft.end, DateTime::new(day("2026-12-12"), clock(time)));
        }
        draft.set_end_date(day("2026-12-11"));
        draft.set_end_time(clock("01:00"));
        assert_eq!(draft.end, on("2026-12-12 01:00"), "on the day picked it would end before it starts");
        draft.set_end_time(clock("11:00"));
        assert_eq!(draft.end, on("2026-12-11 11:00"), "and then the time says the day again");
    }

    #[test]
    fn all_day_covers_its_last_day() {
        let trip = When::AllDay {
            first: day("2026-12-11"),
            days: 3,
        };
        let mut draft = drafted(trip.clone());
        assert_eq!((draft.start.date, draft.end.date), (day("2026-12-11"), day("2026-12-13")));
        assert_eq!(said_when(&draft), trip);
        draft.set_start(DateTime::new(day("2026-12-30"), draft.start.time));
        let moved = When::AllDay {
            first: day("2026-12-30"),
            days: 3,
        };
        assert_eq!(said_when(&draft), moved, "into the next year, as long as before");
        draft.set_end_date(day("2026-12-30"));
        assert_eq!(said_when(&draft), When::all_day(day("2026-12-30")));
    }

    #[test]
    fn all_day_on_and_off_is_as_before() {
        for (from, to, days) in [
            ("2026-12-11T22:00:00Z", "2026-12-12T00:00:00Z", 1),
            ("2026-12-11T22:00:00Z", "2026-12-12T01:00:00Z", 2),
            ("2026-12-11T09:00:00Z", "2026-12-11T10:00:00Z", 1),
        ] {
            let before = drafted(timed(from, to));
            let mut draft = before.clone();
            draft.set_all_day(true);
            assert_eq!(
                said_when(&draft),
                When::AllDay {
                    first: day("2026-12-11"),
                    days
                }
            );
            draft.set_all_day(false);
            assert_eq!(draft, before);
        }
        let mut day_off = drafted(When::all_day(day("2026-12-11")));
        day_off.set_all_day(false);
        assert_eq!(said_when(&day_off), timed("2026-12-11T09:00:00Z", "2026-12-11T10:00:00Z"));
    }

    #[test]
    fn the_wall_keeps_its_time_across_the_clocks_changing() {
        let (zone, zones) = new_york();
        let at = |text: &str| zones.at_local(&zone, on(text)).expect("known");
        let when = When::timed(at("2026-03-07 19:00"), at("2026-03-07 20:00")).expect("a span");
        let mut draft = Draft::of(&event::Event::new("e", "Dinner", when.clone()), None, &zone, &zones);
        draft.set_start(on("2026-03-09 19:00"));
        let Some(When::Timed { start, end }) = draft.when(Some(&when), &zone, &zones) else {
            panic!("timed")
        };
        assert_eq!(start.instant, instant("2026-03-09T23:00:00Z"), "19:00 is an hour earlier in summer");
        assert_eq!(end.instant, instant("2026-03-10T00:00:00Z"));
        // The night the clocks go forward is an hour shorter than its wall.
        draft.set_start(on("2026-03-07 22:00"));
        draft.set_end_time(clock("06:00"));
        let night = draft.when(None, &zone, &zones).expect("a time");
        assert_eq!(night.length(), Duration::hours(7));
    }

    #[test]
    fn an_end_left_alone_is_the_moment_it_was() {
        let (zone, zones) = new_york();
        // 1:30 happens twice on November 1: this one starts at the second.
        let second = zones.zoned(&zone, instant("2026-11-01T06:30:00Z")).expect("known");
        let end = zones.zoned(&zone, instant("2026-11-01T07:30:00Z")).expect("known");
        let when = When::timed(second.clone(), end).expect("a span");
        let mut draft = Draft::of(&event::Event::new("e", "Night bus", when.clone()), None, &zone, &zones);
        assert_eq!(draft.start, on("2026-11-01 01:30"));
        draft.set_end_time(clock("03:00"));
        let Some(When::Timed { start, end }) = draft.when(Some(&when), &zone, &zones) else {
            panic!("timed")
        };
        assert_eq!((start, end.instant), (second, instant("2026-11-01T08:00:00Z")));
    }

    #[test]
    fn an_event_keeps_the_zone_it_was_written_in() {
        let (zone, zones) = new_york();
        let paris = Zone::fixed(Offset(3600));
        let at = |text: &str| zones.zoned(&paris, instant(text)).expect("known");
        let when = When::timed(at("2026-12-11T18:00:00Z"), at("2026-12-11T19:00:00Z")).expect("a span");
        let mut draft = Draft::of(&event::Event::new("e", "Call", when.clone()), None, &zone, &zones);
        assert_eq!(draft.start, on("2026-12-11 13:00"), "read on my wall");
        draft.set_start(on("2026-12-11 14:00"));
        let Some(When::Timed { start, .. }) = draft.when(Some(&when), &zone, &zones) else {
            panic!("timed")
        };
        assert_eq!((start.instant, start.zone), (instant("2026-12-11T19:00:00Z"), paris));
    }

    #[test]
    fn a_new_event_needs_a_title() {
        let mut draft = drafted(timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"));
        draft.title = "  ".into();
        assert_eq!(draft.event("id", &Zone::utc(), &FixedZones), None);
        draft.title = " Dinner\nwith Ana ".into();
        draft.repeat = Some("FREQ=WEEKLY".into());
        draft.color = Color::Danger;
        let made = draft.event("id", &Zone::utc(), &FixedZones).expect("an event");
        assert_eq!((made.id.0.as_str(), made.title.as_str()), ("id", "Dinner with Ana"));
        assert_eq!((made.color, made.recurrence), (Color::Danger, Some(Recurrence::new("FREQ=WEEKLY"))));
        assert_eq!(made.when, timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"));
    }

    #[test]
    fn an_event_left_without_a_title_is_named_by_what_was_typed() {
        let bare = drafted(timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"));
        let title = |title: &str, place: &str, notes: &str| {
            let draft = Draft {
                title: title.into(),
                place: place.into(),
                notes: notes.into(),
                ..bare.clone()
            };
            draft.named().title
        };
        assert_eq!(title("Dinner", "Home", "Wine"), "Dinner");
        assert_eq!(title(" ", " Home ", "Wine"), "Home");
        assert_eq!(title("", "", "\nWine\nBread"), "Wine");
        assert_eq!(title("", " ", " "), "", "nothing was typed, so nothing is kept");
    }

    #[test]
    fn a_change_from_elsewhere_reaches_what_was_not_touched() {
        let was = drafted(timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"));
        let mut here = was.clone();
        here.title = "Dinner with Ana".into();
        let mut there = drafted(timed("2026-12-12T18:00:00Z", "2026-12-12T19:00:00Z"));
        there.title = "Supper".into();
        there.color = Color::Info;
        let now = here.follow(&was, &there);
        assert_eq!(
            (now.title.as_str(), now.color, now.start),
            ("Dinner with Ana", Color::Info, there.start)
        );
        here.set_end_time(clock("21:00"));
        assert_eq!(here.follow(&was, &there).start, was.start, "a time being set is not moved away");
    }

    #[test]
    fn a_half_typed_year_is_not_a_date() {
        assert_eq!(
            ["0002-12-11", "0202-12-11", "", "2026-12-11"].map(typed_date),
            [None, None, None, Some(day("2026-12-11"))]
        );
    }

    // ── repeats ──

    #[test]
    fn a_rule_from_another_calendar_is_one_of_the_list_when_it_means_it() {
        let friday = day("2026-12-04");
        for (raw, key) in [
            ("FREQ=WEEKLY;BYDAY=FR", "FREQ=WEEKLY"),
            ("FREQ=WEEKLY;INTERVAL=1;WKST=MO", "FREQ=WEEKLY"),
            ("FREQ=WEEKLY;INTERVAL=2;BYDAY=FR", "FREQ=WEEKLY;INTERVAL=2"),
            ("FREQ=WEEKLY;BYDAY=FR,TH,WE,TU,MO", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
            ("FREQ=WEEKLY;WKST=SU;INTERVAL=2;BYDAY=FR", "FREQ=WEEKLY;INTERVAL=2"),
            ("FREQ=MONTHLY;BYMONTHDAY=4", "FREQ=MONTHLY"),
            ("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=4", "FREQ=YEARLY"),
            ("FREQ=YEARLY;BYMONTH=6;BYMONTHDAY=4", "FREQ=YEARLY;BYMONTH=6;BYMONTHDAY=4"),
            ("FREQ=WEEKLY;BYDAY=TU", "FREQ=WEEKLY;BYDAY=TU"),
            ("FREQ=WEEKLY;COUNT=3", "FREQ=WEEKLY;COUNT=3"),
            ("FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO", "FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO"),
        ] {
            assert_eq!(repeat_key(raw, friday), key, "{raw}");
        }
        assert!(REPEATS.iter().skip(1).all(|(rule, _)| repeat_key(rule, friday) == *rule));
    }

    #[test]
    fn a_rule_of_its_own_is_said_in_words() {
        let (zone, zones) = new_york();
        let at = |text: &str| zones.at_local(&zone, on(text)).expect("known");
        let evening = When::timed(at("2026-12-04 19:00"), at("2026-12-04 20:00")).expect("a span");
        for (raw, words) in [
            ("FREQ=WEEKLY;INTERVAL=3", "Every 3 weeks"),
            ("FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20270601", "Weekly on Mon, Wed until Jun 1 2027"),
            ("FREQ=DAILY;UNTIL=20270601T035959Z", "Daily until May 31 2027"),
            ("FREQ=MONTHLY;BYDAY=1SU", "Monthly on the first Sun"),
            ("FREQ=MONTHLY;BYMONTHDAY=-1", "Monthly on the last day"),
            ("FREQ=DAILY;COUNT=10", "Daily, 10 times"),
            ("FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO", "Monthly on the first Mon"),
            ("FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR", "Monthly on the last weekday"),
            ("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", "Yearly on the fourth Thu in November"),
            ("FREQ=YEARLY;BYDAY=20MO", "Custom"),
            ("FREQ=HOURLY", "Custom"),
            ("FREQ=WEEKLY", "Every week"),
        ] {
            assert_eq!(repeat_words(raw, &evening, &zones), words, "{raw}");
        }
        assert_eq!(repeat_choices(Some(("FREQ=WEEKLY", &evening)), &zones).len(), REPEATS.len());
        let own = repeat_choices(Some(("FREQ=WEEKLY;INTERVAL=3", &evening)), &zones);
        assert_eq!(
            own.last(),
            Some(&("FREQ=WEEKLY;INTERVAL=3".to_string(), "Every 3 weeks".to_string()))
        );
    }

    // ── what is open ──

    #[test]
    fn a_meeting_opens_by_its_series_or_its_own_id_at_its_own_time() {
        let calendar = standup("FREQ=WEEKLY");
        let opened = open(&calendar, "standup", Some("2026-12-11")).expect("a meeting");
        assert_eq!(opened.event.when, timed("2026-12-11T09:00:00Z", "2026-12-11T09:30:00Z"));
        assert_eq!((opened.id.0.as_str(), opened.repeat.as_deref()), ("standup", Some("FREQ=WEEKLY")));
        assert_eq!(open(&calendar, "standup@2026-12-11", None), Some(opened));
        assert_eq!(open(&calendar, "standup", Some("2026-12-12")), None, "no meeting that day");
        assert_eq!(open(&calendar, "gone@elsewhere.example", None), None);
        let skipped = after(
            &calendar,
            &[EventAction::Skip {
                id: EventId("standup".into()),
                date: day("2026-12-11"),
                on: true,
            }],
        );
        assert_eq!(open(&skipped, "standup", Some("2026-12-11")), None, "skipped while it was open");
    }

    #[test]
    fn only_the_scopes_that_differ_are_asked() {
        let calendar = standup("FREQ=WEEKLY;COUNT=3");
        let scopes = |date: &str| open(&calendar, "standup", Some(date)).expect("a meeting").scopes;
        assert_eq!(scopes("2026-12-04"), [Scope::This, Scope::All]);
        assert_eq!(scopes("2026-12-11"), [Scope::This, Scope::ThisAndFollowing, Scope::All]);
        assert_eq!(scopes("2026-12-18"), [Scope::This, Scope::All]);
        let once = open(&standup("FREQ=WEEKLY;COUNT=1"), "standup", Some("2026-12-04")).expect("a meeting");
        assert_eq!(once.scopes, [Scope::All]);

        let opened = open(&calendar, "standup", Some("2026-12-11")).expect("a meeting");
        let mut draft = draft_of(&opened);
        assert!(
            opened.scopes_of(&change_of(&opened, &draft)).is_empty(),
            "nothing changed, nothing asked"
        );
        draft.repeat = Some("FREQ=DAILY".into());
        assert_eq!(
            opened.scopes_of(&change_of(&opened, &draft)),
            [Scope::ThisAndFollowing, Scope::All],
            "one meeting has no repeat of its own"
        );
        for (date, wanted) in [
            ("2026-12-04", vec![Scope::All]),
            ("2026-12-18", vec![Scope::ThisAndFollowing, Scope::All]),
        ] {
            let opened = open(&calendar, "standup", Some(date)).expect("a meeting");
            let mut draft = draft_of(&opened);
            draft.repeat = Some("FREQ=DAILY".into());
            assert_eq!(opened.scopes_of(&change_of(&opened, &draft)), wanted, "a new repeat from {date}");
        }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let mut event = event::Event::new("dinner", "Dinner", timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"));
        event.notes = "Bring wine".into();
        let calendar = Calendar::from_events([event]);
        let opened = open(&calendar, "dinner", None).expect("an event");
        let mut draft = draft_of(&opened);
        assert_eq!(opened.edit(&draft, Scope::All, "later", &Zone::utc(), &FixedZones), None);
        draft.title = "   ".into();
        assert!(change_of(&opened, &draft).is_empty(), "an emptied title changes nothing");
        draft.title = "Supper ".into();
        draft.place = "Home".into();
        let wanted = Change {
            title: Some("Supper".into()),
            place: Some("Home".into()),
            ..Change::default()
        };
        assert_eq!(change_of(&opened, &draft), wanted);
        let saved = save(&calendar, &opened, &draft, Scope::All);
        let event = saved.get(&EventId("dinner".into())).expect("still there");
        assert_eq!((event.title.as_str(), event.notes.as_str()), ("Supper", "Bring wine"));
    }

    #[test]
    fn a_repeat_can_be_given_and_taken_away() {
        let one = Calendar::from_events([event::Event::new(
            "dinner",
            "Dinner",
            timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z"),
        )]);
        let opened = open(&one, "dinner", None).expect("an event");
        let mut draft = draft_of(&opened);
        draft.repeat = Some("FREQ=WEEKLY".into());
        assert_eq!(opened.scopes_of(&change_of(&opened, &draft)), [Scope::All]);
        let weekly = save(&one, &opened, &draft, Scope::All);
        let meeting = open(&weekly, "dinner", Some("2026-12-18")).expect("next week's");
        let mut draft = draft_of(&meeting);
        draft.repeat = None;
        let ended = save(&weekly, &meeting, &draft, Scope::ThisAndFollowing);
        assert!(
            open(&ended, "later", None).is_some_and(|last| last.repeat.is_none()),
            "the last one, on its own"
        );
        assert_eq!(open(&ended, "dinner", Some("2026-12-25")), None);
    }

    #[test]
    fn one_meeting_changed_becomes_an_event_of_its_own() {
        let calendar = standup("FREQ=WEEKLY");
        let opened = open(&calendar, "standup", Some("2026-12-11")).expect("a meeting");
        let mut draft = draft_of(&opened);
        draft.set_start(on("2026-12-11 14:00"));
        let calendar = save(&calendar, &opened, &draft, Scope::This);
        let own = open(&calendar, "standup", Some("2026-12-11")).expect("the same meeting");
        assert_eq!(own.event.when, timed("2026-12-11T14:00:00Z", "2026-12-11T14:30:00Z"));
        assert_eq!(open(&calendar, "standup@2026-12-11", None), Some(own.clone()));

        // Named again for all of them, it takes the name too.
        let mut draft = draft_of(&own);
        draft.title = "Check-in".into();
        let all = save(&calendar, &own, &draft, Scope::All);
        for date in ["2026-12-04", "2026-12-11", "2026-12-18"] {
            assert_eq!(
                open(&all, "standup", Some(date)).expect("a meeting").event.title,
                "Check-in",
                "{date}"
            );
        }
        let just_it = save(&calendar, &own, &draft, Scope::This);
        assert_eq!(
            open(&just_it, "standup", Some("2026-12-18")).expect("a meeting").event.title,
            "Standup"
        );
        assert_eq!(
            open(&just_it, "standup", Some("2026-12-11")).expect("a meeting").event.title,
            "Check-in"
        );
    }

    #[test]
    fn a_meeting_of_its_own_moves_with_its_series() {
        let calendar = standup("FREQ=WEEKLY");
        let opened = open(&calendar, "standup", Some("2026-12-11")).expect("a meeting");
        let mut draft = draft_of(&opened);
        draft.title = "Retro".into();
        let calendar = save(&calendar, &opened, &draft, Scope::This);
        let own = open(&calendar, "standup@2026-12-11", None).expect("the meeting");
        let mut draft = draft_of(&own);
        draft.set_start(on("2026-12-12 10:00"));
        let moved = save(&calendar, &own, &draft, Scope::All);
        for (date, title) in [("2026-12-05", "Standup"), ("2026-12-12", "Retro"), ("2026-12-19", "Standup")] {
            let meeting = open(&moved, "standup", Some(date)).expect("a Saturday");
            assert_eq!(
                (meeting.event.title.as_str(), draft_of(&meeting).start.time),
                (title, clock("10:00")),
                "{date}"
            );
        }
        assert_eq!(open(&moved, "standup", Some("2026-12-11")), None, "no Friday is left");
    }

    #[test]
    fn a_series_turned_all_day_keeps_its_first_meetings() {
        let calendar = standup("FREQ=WEEKLY");
        let opened = open(&calendar, "standup", Some("2026-12-18")).expect("a meeting");
        let mut draft = draft_of(&opened);
        draft.set_all_day(true);
        let all = save(&calendar, &opened, &draft, Scope::All);
        let series = all.get(&EventId("standup".into())).expect("the series");
        assert_eq!(series.when, When::all_day(day("2026-12-04")));
        let split = save(&calendar, &opened, &draft, Scope::ThisAndFollowing);
        let later = split.get(&EventId("later".into())).expect("the later half");
        assert_eq!(later.when, When::all_day(day("2026-12-18")));
    }

    #[test]
    fn a_delete_can_be_taken_back_whole() {
        let mut calendar = standup("FREQ=WEEKLY");
        let opened = open(&calendar, "standup", Some("2026-12-18")).expect("a meeting");
        let mut draft = draft_of(&opened);
        draft.title = "Retro".into();
        calendar = save(&calendar, &opened, &draft, Scope::This);
        for (date, scope) in [
            ("2026-12-11", Scope::This),
            ("2026-12-18", Scope::This),
            ("2026-12-11", Scope::ThisAndFollowing),
            ("2026-12-11", Scope::All),
        ] {
            let opened = open(&calendar, "standup", Some(date)).expect("a meeting");
            let gone = after(&calendar, &[opened.delete(scope)]);
            assert_eq!(open(&gone, "standup", Some(date)), None, "{scope:?} of {date}");
            assert_eq!(after(&gone, &put_back(&calendar, &gone)), calendar, "{scope:?} of {date}");
        }
    }

    #[test]
    fn a_meeting_whose_series_is_gone_is_just_an_event() {
        let mut left = event::Event::new("left", "Left over", timed("2026-12-11T09:00:00Z", "2026-12-11T09:30:00Z"));
        left.of = Some(Replaces {
            series: EventId("nowhere".into()),
            occurrence: day("2026-12-11"),
        });
        let calendar = Calendar::from_events([left]);
        let opened = open(&calendar, "left", Some("2026-12-11")).expect("an event");
        assert!(!opened.can_repeat());
        assert_eq!(opened.scopes, [Scope::This]);
        assert_eq!(
            open(&calendar, "nowhere", Some("2026-12-11")),
            Some(opened.clone()),
            "the calendar opens a meeting by its series"
        );
        assert_eq!(open(&calendar, "nowhere", Some("2026-12-18")), None);
        let mut draft = draft_of(&opened);
        draft.title = "Picked up".into();
        let saved = save(&calendar, &opened, &draft, Scope::This);
        assert_eq!(saved.get(&EventId("left".into())).expect("still there").title, "Picked up");
        assert!(after(&calendar, &[opened.delete(Scope::This)]).is_empty());
    }

    // ── on screen ──

    #[derive(Props, Clone, PartialEq)]
    struct Harness {
        store: EventStore,
        editing: Editing,
    }

    fn harness(props: Harness) -> Element {
        rsx! {
            KitProvider { environment: Environment::fixed(instant("2026-12-11T10:15:00Z")), device: Device::in_memory(),
                OpenEditor { store: props.store.clone(), editing: props.editing.clone(), on_close: |_| {} }
            }
        }
    }

    fn render(calendar: &Calendar, editing: Editing) -> String {
        let events = MemoryEvents::new();
        for event in calendar.iter() {
            events.execute(EventAction::Add { event: event.clone() }).expect("added");
        }
        let store = EventStore(Arc::new(events));
        let mut dom = VirtualDom::new_with_props(harness, Harness { store, editing });
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    fn existing(id: &str, date: Option<&str>) -> Editing {
        Editing::Existing {
            id: EventId(id.into()),
            date: date.map(day),
        }
    }

    #[test]
    fn an_event_shows_its_fields() {
        let html = render(&standup("FREQ=WEEKLY;INTERVAL=3"), existing("standup", Some("2026-12-25")));
        for shown in ["Standup", "2026-12-25", "09:30", "Every 3 weeks", "Delete event", "Done"] {
            assert!(html.contains(shown), "{shown}: {html}");
        }
    }

    #[test]
    fn a_new_event_has_nothing_to_delete() {
        let when = timed("2026-12-11T18:00:00Z", "2026-12-11T19:00:00Z");
        let title = "Dinner".to_string();
        let html = render(&Calendar::new(), Editing::New { when, title });
        assert!(html.contains("Dinner") && html.contains("Save"), "{html}");
        assert!(!html.contains("Delete event"), "{html}");
    }

    #[test]
    fn another_apps_event_is_only_shown() {
        let mut meal = event::Event::new("meal", "Lunch: soup", timed("2026-12-11T12:00:00Z", "2026-12-11T13:00:00Z"));
        meal.app = Some(AppLink {
            app: "season".into(),
            link: "/season/meal/1".into(),
            read_only: true,
        });
        let html = render(&Calendar::from_events([meal]), existing("meal", None));
        for shown in ["Lunch: soup", "Fri Dec 11, 12 PM", "Season"] {
            assert!(html.contains(shown), "{shown}: {html}");
        }
        assert!(
            !html.contains("<input") && !html.contains("<textarea") && !html.contains("Delete"),
            "{html}"
        );
    }

    #[test]
    fn an_event_that_is_gone_draws_nothing() {
        assert!(!render(&Calendar::new(), existing("standup", None)).contains("event-editor"));
    }
}
