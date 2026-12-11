//! Recurring dates: an RFC 5545 `RRULE` subset, expanded over a range of
//! dates. Ported from Drive's `drive-spine/src/recur.rs`, with its tests,
//! onto [`Date`]. Enough for things that meet on a schedule: every Sunday,
//! every other Tuesday, the first Sunday of each month, every weekday until
//! June, ten lessons.
//!
//! Supported: `FREQ` (`DAILY`, `WEEKLY`, `MONTHLY`, `YEARLY`), `INTERVAL`,
//! `BYDAY` (`SU`, `MO,WE`; with an ordinal under `MONTHLY`: `1SU`, `-1FR`),
//! `BYMONTHDAY` (`15`, `-1`), `UNTIL` (a date `20270601` or `2027-06-01`; a
//! date-time `20270601T235959Z` is read by its date) and `COUNT`. Weeks
//! start on Monday. The rule says which *days*: the time of day is the
//! event's own, and what the wall clock means on that day is [`crate::Zones`]'.
//!
//! A rule outside this subset (`BYSETPOS`, `BYMONTH`, `FREQ=HOURLY`…) does
//! not parse. That is on purpose and an event keeps the raw text beside
//! the parsed rule, so a CalDAV round trip never loses a rule Task can't
//! expand.

use alloc::{format, string::String, string::ToString, vec, vec::Vec};
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Date, TimeError, Weekday, month_length};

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

/// One `BYDAY` entry: a weekday, with an ordinal under `MONTHLY` (1 = the
/// first in the month, -1 = the last; 0 = every one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ByDay {
    pub ordinal: i8,
    pub weekday: Weekday,
}

/// A recurrence rule.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    pub freq: Freq,
    /// Every `interval` days, weeks, months or years (at least 1).
    pub interval: u32,
    pub by_day: Vec<ByDay>,
    /// Days of the month (`-1`: the last), under `MONTHLY`.
    pub by_month_day: Vec<i8>,
    /// The last date it may fall on, inclusive.
    pub until: Option<Date>,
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
            let value = value.trim();
            match key.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match value.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(bad(format_args!("FREQ {value} is not supported"))),
                    });
                }
                "INTERVAL" => {
                    rule.interval = value
                        .parse()
                        .ok()
                        .filter(|n| *n >= 1)
                        .ok_or_else(|| bad(format_args!("INTERVAL {value}")))?;
                }
                "BYDAY" => {
                    for entry in value.split(',') {
                        rule.by_day.push(parse_by_day(entry)?);
                    }
                }
                "BYMONTHDAY" => {
                    for entry in value.split(',') {
                        let day: i8 = entry
                            .trim()
                            .parse()
                            .ok()
                            .filter(|n: &i8| (-31..=31).contains(n) && *n != 0)
                            .ok_or_else(|| bad(format_args!("BYMONTHDAY {entry}")))?;
                        rule.by_month_day.push(day);
                    }
                }
                "UNTIL" => {
                    let digits: String = value.chars().filter(char::is_ascii_digit).take(8).collect();
                    let date = digits.parse::<Date>().map_err(|_| bad(format_args!("UNTIL {value}")))?;
                    rule.until = Some(date);
                }
                "COUNT" => rule.count = Some(value.parse().map_err(|_| bad(format_args!("COUNT {value}")))?),
                "WKST" => {} // weeks start on Monday here
                other => return Err(bad(format_args!("{other} is not supported"))),
            }
        }
        rule.freq = freq.ok_or_else(|| bad("no FREQ"))?;
        if rule.freq != Freq::Monthly && rule.by_day.iter().any(|entry| entry.ordinal != 0) {
            return Err(bad("an ordinal BYDAY (1SU) needs FREQ=MONTHLY"));
        }
        Ok(rule)
    }

    /// The dates it falls on within `from..=to`, starting on `start` (its
    /// first possible date: the occasion's own). Exceptions are the
    /// caller's to leave out; `COUNT` counts them, as RFC 5545 does.
    pub fn dates(&self, start: Date, from: Date, to: Date) -> Vec<Date> {
        let (s, from, to) = (start.days_since_epoch(), from.days_since_epoch(), to.days_since_epoch());
        let end = match self.until {
            Some(until) => until.days_since_epoch().min(to),
            None => to,
        };
        let step = i64::from(self.interval.max(1));
        let (start_year, start_month, start_day) = (i64::from(start.year()), i64::from(start.month()), u32::from(start.day()));
        let mut out = Vec::new();
        let mut seen: u32 = 0;
        // Each period (a day, week, month or year) gives its dates in
        // order; stop past the end, or once COUNT is reached.
        for k in 0.. {
            let (period_start, mut candidates): (i64, Vec<i64>) = match self.freq {
                Freq::Daily => {
                    let day = s + k * step;
                    let wanted = self.by_day.is_empty() || self.by_day.iter().any(|entry| entry.weekday.number() == weekday_of(day));
                    (day, if wanted { vec![day] } else { vec![] })
                }
                Freq::Weekly => {
                    let monday = s - i64::from(weekday_of(s)) + 7 * k * step;
                    let weekdays: Vec<u8> = if self.by_day.is_empty() {
                        vec![weekday_of(s)]
                    } else {
                        self.by_day.iter().map(|entry| entry.weekday.number()).collect()
                    };
                    (monday, weekdays.into_iter().map(|weekday| monday + i64::from(weekday)).collect())
                }
                Freq::Monthly => {
                    let months = start_month - 1 + k * step;
                    let (year, month) = (start_year + months.div_euclid(12), (months.rem_euclid(12) + 1) as u8);
                    (
                        day_number(year, month, 1).unwrap_or(i64::MAX),
                        self.month_days(year, month, start_day),
                    )
                }
                Freq::Yearly => {
                    let year = start_year + k * step;
                    (
                        day_number(year, 1, 1).unwrap_or(i64::MAX),
                        day_number(year, start_month as u8, start_day as u8).into_iter().collect(),
                    )
                }
            };
            if period_start > end {
                break;
            }
            candidates.sort_unstable();
            candidates.dedup();
            for day in candidates.into_iter().filter(|day| *day >= s) {
                if day > end || self.count.is_some_and(|count| seen >= count) {
                    return out;
                }
                seen += 1;
                if day >= from {
                    out.extend(Date::from_days(day));
                }
            }
            if self.count.is_some_and(|count| seen >= count) {
                break;
            }
        }
        out
    }

    /// The first date after `after` it falls on, with `start` as its first
    /// possible date. None when the rule has run out.
    pub fn next_after(&self, start: Date, after: Date) -> Option<Date> {
        let first = after.plus_days(1)?;
        // Ten years is further than any rule here skips; a rule with no
        // date in that stretch (Feb 29 of a 400-year gap) is over.
        let last = first.plus_days(366 * 10)?;
        self.dates(start, first, last).into_iter().next()
    }

    /// How many of its dates fall before `date`, counting from `start`.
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
        match rule.count {
            Some(_) => rule.count = Some(self.count_before(start, date)),
            None => rule.until = date.plus_days(-1),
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

    /// The days of `month` of `year` a monthly rule falls on.
    fn month_days(&self, year: i64, month: u8, start_day: u32) -> Vec<i64> {
        let Some(first) = day_number(year, month, 1) else {
            return Vec::new();
        };
        let length = i64::from(month_length(year as i32, month));
        let mut out = Vec::new();
        if !self.by_day.is_empty() {
            for entry in &self.by_day {
                let all: Vec<i64> = (0..length)
                    .map(|offset| first + offset)
                    .filter(|day| weekday_of(*day) == entry.weekday.number())
                    .collect();
                match entry.ordinal {
                    0 => out.extend(all),
                    n if n > 0 => out.extend(all.get(n as usize - 1)),
                    n => out.extend(all.len().checked_sub(usize::from(n.unsigned_abs())).map(|at| all[at])),
                }
            }
        } else {
            let wanted: Vec<i8> = if self.by_month_day.is_empty() {
                vec![start_day as i8]
            } else {
                self.by_month_day.clone()
            };
            for n in wanted {
                let day = if n > 0 { i64::from(n) } else { length + 1 + i64::from(n) };
                // A day the month does not have is skipped (31 in April).
                if (1..=length).contains(&day) {
                    out.push(first + day - 1);
                }
            }
        }
        out
    }
}

fn parse_by_day(entry: &str) -> Result<ByDay, TimeError> {
    let entry = entry.trim().to_ascii_uppercase();
    let at = entry.len().checked_sub(2).ok_or_else(|| bad(format_args!("BYDAY {entry}")))?;
    let (ordinal, day) = entry.split_at_checked(at).ok_or_else(|| bad(format_args!("BYDAY {entry}")))?;
    let weekday = Weekday::from_code(day).ok_or_else(|| bad(format_args!("BYDAY {entry}")))?;
    let ordinal: i8 = if ordinal.is_empty() {
        0
    } else {
        ordinal
            .trim_start_matches('+')
            .parse()
            .ok()
            .filter(|n: &i8| (-5..=5).contains(n) && *n != 0)
            .ok_or_else(|| bad(format_args!("BYDAY {entry}")))?
    };
    Ok(ByDay { ordinal, weekday })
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
        if !self.by_day.is_empty() {
            f.write_str(";BYDAY=")?;
            for (at, entry) in self.by_day.iter().enumerate() {
                if at > 0 {
                    f.write_str(",")?;
                }
                if entry.ordinal != 0 {
                    write!(f, "{}", entry.ordinal)?;
                }
                f.write_str(entry.weekday.code())?;
            }
        }
        if !self.by_month_day.is_empty() {
            f.write_str(";BYMONTHDAY=")?;
            for (at, day) in self.by_month_day.iter().enumerate() {
                if at > 0 {
                    f.write_str(",")?;
                }
                write!(f, "{day}")?;
            }
        }
        if let Some(until) = self.until {
            write!(f, ";UNTIL={:04}{:02}{:02}", until.year(), until.month(), until.day())?;
        }
        if let Some(count) = self.count {
            write!(f, ";COUNT={count}")?;
        }
        Ok(())
    }
}

/// The weekday of a day number: 0 = Monday … 6 = Sunday.
fn weekday_of(days: i64) -> u8 {
    // 1970-01-01 was a Thursday.
    (days + 3).rem_euclid(7) as u8
}

fn day_number(year: i64, month: u8, day: u8) -> Option<i64> {
    Date::new(i32::try_from(year).ok()?, month, day).map(Date::days_since_epoch)
}
