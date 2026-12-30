//! Recurring dates: RFC 5545's `RRULE`, expanded over a range of dates.
//! Started as Drive's `drive-spine/src/recur.rs` (its tests are kept); now
//! the whole of the RFC that says *days*, because outside calendars send all
//! of it: the last weekday of the month, every other week counted from
//! Sunday, Christmas as `FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25`.
//!
//! Supported: `FREQ` (`DAILY`, `WEEKLY`, `MONTHLY`, `YEARLY`), `INTERVAL`,
//! `BYMONTH`, `BYWEEKNO`, `BYYEARDAY`, `BYMONTHDAY`, `BYDAY` (with an ordinal
//! under `MONTHLY` and `YEARLY`: `1SU`, `-1FR`), `BYSETPOS`, `WKST`, `UNTIL`
//! and `COUNT`. The rule says which *days*: the time of day is the event's
//! own, and what the wall clock means on that day is [`crate::Zones`]'.
//!
//! A rule that says more than days (`FREQ=HOURLY`, `BYHOUR`) or counts in
//! another calendar (`RSCALE=HEBREW`) does not parse. That is on purpose: an
//! event keeps the raw text beside the parsed rule, so a CalDAV round trip
//! never loses a rule Task can't expand.
//!
//! **`UNTIL` is three different things** ([`Until`]) and reading it as a date
//! alone is wrong by a day: Google ends a New York evening series on May 31
//! with `UNTIL=20270601T035959Z`. [`Rule::read_for`] turns it into the last
//! date on the event's own wall; [`Rule::written_for`] turns that back into
//! the moment other calendars expect.

use alloc::{format, string::String, string::ToString, vec::Vec};
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Date, DateTime, Instant, TimeError, TimeOfDay, Weekday, When, Zoned, Zones};

mod days;
mod moved;

pub use moved::Moved;

/// How often a rule repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Freq {
    Daily,
    #[default]
    Weekly,
    Monthly,
    Yearly,
}

/// One `BYDAY` entry: a weekday, with an ordinal under `MONTHLY` or `YEARLY`
/// (1 = the first, -1 = the last; 0 = every one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ByDay {
    pub ordinal: i8,
    pub weekday: Weekday,
}

/// The last it may happen, as the rule was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Until {
    /// The last day it may fall on, inclusive (`20270601`).
    Day(Date),
    /// A reading of the event's own wall clock, inclusive (`20270601T190000`).
    Wall(DateTime),
    /// A moment, inclusive (`20270601T035959Z`): what calendars send for an
    /// event with a time.
    At(Instant),
}

impl Until {
    /// The date in it, as written: right for an all-day event, and a day off
    /// for a timed one in some zones ([`Rule::read_for`] knows better).
    pub fn date(self) -> Option<Date> {
        match self {
            Until::Day(date) => Some(date),
            Until::Wall(wall) => Some(wall.date),
            Until::At(at) => at.utc().map(|wall| wall.date),
        }
    }
}

/// A recurrence rule.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    pub freq: Freq,
    /// Every `interval` days, weeks, months or years (at least 1).
    pub interval: u32,
    /// Only in these months (1 to 12).
    pub by_month: Vec<u8>,
    /// Only in these weeks of the year (`-1`: the last), under `YEARLY`.
    pub by_week_no: Vec<i8>,
    /// Only on these days of the year (`-1`: the last).
    pub by_year_day: Vec<i16>,
    /// Only on these days of the month (`-1`: the last).
    pub by_month_day: Vec<i8>,
    pub by_day: Vec<ByDay>,
    /// Of the days a period gives, only these (`-1`: the last).
    pub by_set_pos: Vec<i16>,
    /// The day a week starts on: what "every other week" counts in.
    pub week_start: Weekday,
    pub until: Option<Until>,
    /// How many times it happens in all, counted from its first date.
    pub count: Option<u32>,
}

fn bad(why: impl fmt::Display) -> TimeError {
    TimeError::BadRule(why.to_string())
}

impl Rule {
    /// Every week on these weekdays.
    pub fn weekly(days: &[Weekday]) -> Rule {
        Rule {
            freq: Freq::Weekly,
            interval: 1,
            by_day: days
                .iter()
                .map(|weekday| ByDay {
                    ordinal: 0,
                    weekday: *weekday,
                })
                .collect(),
            ..Rule::default()
        }
    }

    /// Every `interval` days, weeks, months or years, from the start date.
    pub fn every(freq: Freq, interval: u32) -> Rule {
        Rule {
            freq,
            interval: interval.max(1),
            ..Rule::default()
        }
    }

    /// Read an `RRULE` (with or without the `RRULE:` prefix).
    ///
    /// # Errors
    ///
    /// [`TimeError::BadRule`] for text that is no rule, and for a rule that
    /// says more than days.
    pub fn parse(text: &str) -> Result<Rule, TimeError> {
        let text = text.trim();
        let text = text.strip_prefix("RRULE:").unwrap_or(text);
        let mut rule = Rule {
            interval: 1,
            ..Rule::default()
        };
        let mut freq = None;
        for part in text.split(';').filter(|part| !part.trim().is_empty()) {
            let (key, value) = part.split_once('=').ok_or_else(|| bad(format_args!("not KEY=VALUE: {part}")))?;
            let (key, value) = (key.trim().to_ascii_uppercase(), value.trim());
            match key.as_str() {
                "FREQ" => {
                    freq = Some(match value.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(bad(format_args!("FREQ {value} is not supported"))),
                    });
                }
                "INTERVAL" => rule.interval = number(&key, value, 1, u32::MAX)?,
                "COUNT" => rule.count = Some(number(&key, value, 1, u32::MAX)?),
                "BYMONTH" => rule.by_month = numbers(&key, value, 1, 12)?,
                "BYWEEKNO" => rule.by_week_no = signed(&key, value, 53)?,
                "BYYEARDAY" => rule.by_year_day = signed(&key, value, 366)?,
                "BYMONTHDAY" => rule.by_month_day = signed(&key, value, 31)?,
                "BYSETPOS" => rule.by_set_pos = signed(&key, value, 366)?,
                "BYDAY" => {
                    rule.by_day = value.split(',').map(parse_by_day).collect::<Result<_, _>>()?;
                }
                "WKST" => {
                    rule.week_start = Weekday::from_code(&value.to_ascii_uppercase()).ok_or_else(|| bad(format_args!("WKST {value}")))?;
                }
                "UNTIL" => rule.until = Some(parse_until(value)?),
                // RFC 7529, in the one calendar and with the one answer to a
                // missing day that a rule without it has too.
                "RSCALE" if value.eq_ignore_ascii_case("GREGORIAN") => {}
                "SKIP" if value.eq_ignore_ascii_case("OMIT") => {}
                other => return Err(bad(format_args!("{other} {value} is not supported"))),
            }
        }
        rule.freq = freq.ok_or_else(|| bad("no FREQ"))?;
        rule.check()?;
        Ok(rule)
    }

    /// What RFC 5545 forbids and no two calendars read alike.
    fn check(&self) -> Result<(), TimeError> {
        let ordinals = self.by_day.iter().any(|entry| entry.ordinal != 0);
        if ordinals && !matches!(self.freq, Freq::Monthly | Freq::Yearly) {
            return Err(bad("an ordinal BYDAY (1SU) needs FREQ=MONTHLY or YEARLY"));
        }
        if ordinals && !self.by_week_no.is_empty() {
            return Err(bad("an ordinal BYDAY (1SU) can't be counted within BYWEEKNO"));
        }
        if !self.by_week_no.is_empty() && self.freq != Freq::Yearly {
            return Err(bad("BYWEEKNO needs FREQ=YEARLY"));
        }
        if !self.by_set_pos.is_empty() && !self.narrows() && self.by_month.is_empty() {
            return Err(bad("BYSETPOS picks from what another BY part gives"));
        }
        Ok(())
    }

    /// Whether it says which days itself, or takes them from its start.
    fn narrows(&self) -> bool {
        !(self.by_week_no.is_empty() && self.by_year_day.is_empty() && self.by_month_day.is_empty() && self.by_day.is_empty())
    }

    /// The rule with its end as the last **date** a meeting of `when` may
    /// fall on, on that event's own wall: what the date arithmetic here
    /// works in. A meeting exactly at the end is still one.
    pub fn read_for(&self, when: &When, zones: &impl Zones) -> Rule {
        let last = match (self.until, when) {
            (None | Some(Until::Day(_)), _) => return self.clone(),
            (Some(until), When::AllDay { .. }) => until.date(),
            (Some(Until::Wall(wall)), When::Timed { start, .. }) => last_day(wall, start),
            (Some(Until::At(at)), When::Timed { start, .. }) => {
                let offset = zones.offset_at(&start.zone, at).unwrap_or(start.offset);
                match DateTime::from_wall_seconds(at.0 + i64::from(offset.0)) {
                    Some(there) => last_day(there, start),
                    // "Forever", written as the calendar's last second, is
                    // past its end on a wall further east.
                    None => Until::At(at).date(),
                }
            }
        };
        Rule {
            until: last.map(Until::Day),
            ..self.clone()
        }
    }

    /// The rule as other calendars must read it for an event with this
    /// `when`: a timed series ends at a moment in UTC (RFC 5545 section
    /// 3.3.10). A phone reads a bare date there as that day's midnight, and
    /// loses the last meeting.
    pub fn written_for(&self, when: &When, zones: &impl Zones) -> Rule {
        let until = match (self.until, when) {
            (None, _) => None,
            (Some(until), When::AllDay { .. }) => until.date().map(Until::Day),
            (Some(Until::At(at)), When::Timed { .. }) => Some(Until::At(at)),
            (Some(until), When::Timed { start, .. }) => {
                let wall = match until {
                    Until::Wall(wall) => wall,
                    Until::Day(date) => DateTime::new(date, start.local().time),
                    Until::At(at) => return self.with_until(Until::At(at)),
                };
                let at = zones
                    .at_local(&start.zone, wall)
                    .map_or_else(|| Instant(wall.wall_seconds() - i64::from(start.offset.0)), |there| there.instant);
                // A day so late that its evening is past the calendar's end
                // stays a day.
                Some(if at.utc().is_some() { Until::At(at) } else { until })
            }
        };
        Rule { until, ..self.clone() }
    }

    fn with_until(&self, until: Until) -> Rule {
        Rule {
            until: Some(until),
            ..self.clone()
        }
    }

    /// How many of its dates fall before `date`, `start` the first of them.
    pub fn count_before(&self, start: Date, date: Date) -> u32 {
        let Some(last) = date.plus_days(-1) else { return 0 };
        if last < start {
            return 0;
        }
        u32::try_from(self.dates(start, start, last).len()).unwrap_or(u32::MAX)
    }

    /// The same rule, ending the day before `date`: what the earlier part of
    /// a series becomes when it is split at `date`. A `COUNT` becomes the
    /// number of dates left before it, so the rule means the same days.
    pub fn ending_before(&self, start: Date, date: Date) -> Rule {
        let mut rule = self.clone();
        let before = date.plus_days(-1);
        match (rule.count, before) {
            (Some(_), _) => rule.count = Some(self.count_before(start, date)),
            (None, None) => rule.count = Some(0),
            // Never later than it ended already.
            (None, Some(before)) if rule.until.and_then(Until::date).is_none_or(|until| until > before) => {
                rule.until = Some(Until::Day(before));
            }
            (None, Some(_)) => {}
        }
        rule
    }

    /// The same rule as it carries on from `date`: what the later part of a
    /// split series becomes. A `COUNT` is what was left of it.
    pub fn starting_at(&self, start: Date, date: Date) -> Rule {
        let mut rule = self.clone();
        if let Some(count) = rule.count {
            rule.count = Some(count.saturating_sub(self.count_before(start, date)));
        }
        rule
    }

    /// Its label as the editor's repeat presets say it: `weekly`, `biweekly`,
    /// `monthly`, `daily`, `yearly`, or `every N <unit>s`.
    pub fn describe(&self) -> String {
        let unit = match self.freq {
            Freq::Daily => "day",
            Freq::Weekly => "week",
            Freq::Monthly => "month",
            Freq::Yearly => "year",
        };
        match (self.freq, self.interval.max(1)) {
            (Freq::Daily, 1) => "daily".into(),
            (Freq::Weekly, 1) => "weekly".into(),
            (Freq::Weekly, 2) => "biweekly".into(),
            (Freq::Monthly, 1) => "monthly".into(),
            (Freq::Yearly, 1) => "yearly".into(),
            (_, n) => format!("every {n} {unit}s"),
        }
    }
}

/// The last day a meeting starting at `start`'s time of day may fall on, when
/// nothing may start after `end` on the same wall.
fn last_day(end: DateTime, start: &Zoned) -> Option<Date> {
    if start.local().time <= end.time {
        Some(end.date)
    } else {
        end.date.plus_days(-1)
    }
}

fn number<T: core::str::FromStr + PartialOrd>(key: &str, value: &str, least: T, most: T) -> Result<T, TimeError> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|n| *n >= least && *n <= most)
        .ok_or_else(|| bad(format_args!("{key} {value}")))
}

fn numbers<T: core::str::FromStr + PartialOrd + Copy>(key: &str, value: &str, least: T, most: T) -> Result<Vec<T>, TimeError> {
    value.split(',').map(|entry| number(key, entry, least, most)).collect()
}

/// Numbers counted from either end: 1 to `most`, or -1 to -`most`.
fn signed<T: core::str::FromStr + PartialOrd + Copy + Into<i64> + TryFrom<i64>>(
    key: &str,
    value: &str,
    most: i64,
) -> Result<Vec<T>, TimeError> {
    value
        .split(',')
        .map(|entry| {
            let n: i64 = number(key, entry, -most, most)?;
            (n != 0)
                .then(|| T::try_from(n).ok())
                .flatten()
                .ok_or_else(|| bad(format_args!("{key} {entry}")))
        })
        .collect()
}

fn parse_by_day(entry: &str) -> Result<ByDay, TimeError> {
    let entry = entry.trim().to_ascii_uppercase();
    let wrong = || bad(format_args!("BYDAY {entry}"));
    let at = entry.len().checked_sub(2).ok_or_else(wrong)?;
    let (ordinal, day) = entry.split_at_checked(at).ok_or_else(wrong)?;
    let weekday = Weekday::from_code(day).ok_or_else(wrong)?;
    let ordinal: i8 = match ordinal.trim_start_matches('+') {
        "" if ordinal.is_empty() => 0,
        digits => digits
            .parse()
            .ok()
            .filter(|n: &i8| (-53..=53).contains(n) && *n != 0)
            .ok_or_else(wrong)?,
    };
    Ok(ByDay { ordinal, weekday })
}

/// `20270601`, `2027-06-01`, `20270601T190000`, `20270601T035959Z`.
fn parse_until(value: &str) -> Result<Until, TimeError> {
    let wrong = || bad(format_args!("UNTIL {value}"));
    let digits = |text: &str| text.chars().filter(char::is_ascii_digit).collect::<String>();
    let (day, clock) = value.split_once(['T', 't']).unwrap_or((value, ""));
    let date: Date = digits(day).parse().map_err(|_| wrong())?;
    if clock.is_empty() {
        return Ok(Until::Day(date));
    }
    let clock_digits = digits(clock);
    let two = |at: usize| clock_digits.get(at..at + 2).and_then(|text| text.parse::<u8>().ok());
    // A leap second (`:60`) is the minute's last.
    let time = TimeOfDay::new(two(0).ok_or_else(wrong)?, two(2).ok_or_else(wrong)?, two(4).unwrap_or(0).min(59)).ok_or_else(wrong)?;
    let wall = DateTime::new(date, time);
    Ok(if clock.ends_with(['Z', 'z']) {
        Until::At(Instant(wall.wall_seconds()))
    } else {
        Until::Wall(wall)
    })
}

impl fmt::Display for Until {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (wall, zone) = match self {
            Until::Day(date) => return write!(f, "{:04}{:02}{:02}", date.year(), date.month(), date.day()),
            Until::Wall(wall) => (*wall, ""),
            Until::At(at) => (at.utc().ok_or(fmt::Error)?, "Z"),
        };
        let (date, time) = (wall.date, wall.time);
        write!(
            f,
            "{:04}{:02}{:02}T{:02}{:02}{:02}{zone}",
            date.year(),
            date.month(),
            date.day(),
            time.hour(),
            time.minute(),
            time.second()
        )
    }
}

fn list<T: fmt::Display>(f: &mut fmt::Formatter<'_>, key: &str, values: &[T]) -> fmt::Result {
    for (at, value) in values.iter().enumerate() {
        match at {
            0 => write!(f, ";{key}={value}")?,
            _ => write!(f, ",{value}")?,
        }
    }
    Ok(())
}

impl fmt::Display for ByDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ordinal != 0 {
            write!(f, "{}", self.ordinal)?;
        }
        f.write_str(self.weekday.code())
    }
}

impl fmt::Display for Rule {
    /// The rule as an `RRULE` value (`FREQ=WEEKLY;BYDAY=SU`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let freq = match self.freq {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        };
        write!(f, "FREQ={freq}")?;
        if self.interval > 1 {
            write!(f, ";INTERVAL={}", self.interval)?;
        }
        list(f, "BYMONTH", &self.by_month)?;
        list(f, "BYWEEKNO", &self.by_week_no)?;
        list(f, "BYYEARDAY", &self.by_year_day)?;
        list(f, "BYMONTHDAY", &self.by_month_day)?;
        list(f, "BYDAY", &self.by_day)?;
        list(f, "BYSETPOS", &self.by_set_pos)?;
        if self.week_start != Weekday::Monday {
            write!(f, ";WKST={}", self.week_start.code())?;
        }
        if let Some(until) = self.until {
            write!(f, ";UNTIL={until}")?;
        }
        if let Some(count) = self.count {
            write!(f, ";COUNT={count}")?;
        }
        Ok(())
    }
}
