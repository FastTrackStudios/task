//! The days a rule gives. One way for all of it: each period (a day, week,
//! month or year) offers its days, every `BY` part leaves out the ones it
//! doesn't name, `BYSETPOS` picks from what is left, and `COUNT` counts them,
//! the start first.

use alloc::vec::Vec;

use super::{ByDay, Freq, Rule, Until};
use crate::{Date, date::is_leap, month_length};

/// The furthest [`Rule::next_after`] looks: Feb 29 on a Monday comes every 28
/// years, and across 2100 every 40.
const FURTHEST: i64 = 366 * 60;

impl Rule {
    /// The dates it falls on within `from..=to`, starting on `start` (its
    /// first date: the occasion's own, in the rule or not). Exceptions are the
    /// caller's to leave out; `COUNT` counts them, as RFC 5545 does.
    ///
    /// `UNTIL` is read by its date here; hand in the rule [`Rule::read_for`]
    /// gives when the occasion has a time.
    pub fn dates(&self, start: Date, from: Date, to: Date) -> Vec<Date> {
        let mut out = Vec::new();
        self.each(start, from, to, |date| {
            out.push(date);
            true
        });
        out
    }

    /// The first date after `after` it falls on, with `start` as its first
    /// date. None when the rule has run out.
    pub fn next_after(&self, start: Date, after: Date) -> Option<Date> {
        let first = after.plus_days(1)?;
        let furthest = first.plus_days(FURTHEST).unwrap_or(Date::LAST);
        let mut next = None;
        self.each(start, first, furthest, |date| {
            next = Some(date);
            false
        });
        next
    }

    /// The first date its parts name, on or after `start`: `start` itself,
    /// unless the series was started on another day ("every Monday", from a
    /// Wednesday). None when it ends before that.
    pub fn first_named(&self, start: Date) -> Option<Date> {
        let furthest = start.plus_days(FURTHEST).unwrap_or(Date::LAST);
        let last = self.until.and_then(Until::date).map_or(furthest, |until| until.min(furthest));
        let mut first = None;
        self.filled_from(start).each_named(start, start, last, |date| {
            first = Some(date);
            false
        });
        first
    }

    /// Whether its parts name `date`, counting weeks or months from `start`,
    /// also before it and past its end.
    pub(super) fn in_step(&self, start: Date, date: Date) -> bool {
        let mut found = false;
        self.filled_from(start).each_named(start, date, date, |_| {
            found = true;
            false
        });
        found
    }

    /// Every date within `from..=to` its parts name, counting from `start`,
    /// also before it and past its end.
    pub(super) fn named_between(&self, start: Date, from: Date, to: Date) -> Vec<Date> {
        let mut out = Vec::new();
        self.filled_from(start).each_named(start, from, to, |date| {
            out.push(date);
            true
        });
        out
    }

    /// Its last date, when it has an end.
    pub(super) fn last_date(&self, start: Date) -> Option<Date> {
        let counted = match self.count {
            Some(count) => self.nth(start, count.checked_sub(1)?),
            None => None,
        };
        counted.or_else(|| {
            let until = self.until.and_then(Until::date)?;
            let from = until.plus_days(-FURTHEST).unwrap_or(Date::FIRST);
            self.dates(start, from, until).pop()
        })
    }

    /// Its `n`th date (the first is 0), counting from `start`.
    pub fn nth(&self, start: Date, n: u32) -> Option<Date> {
        let mut left = n;
        let mut found = None;
        self.each(start, start, Date::LAST, |date| {
            if left == 0 {
                found = Some(date);
            }
            left = left.saturating_sub(1);
            found.is_none()
        });
        found
    }

    /// Whether it falls on `date`.
    pub fn falls_on(&self, start: Date, date: Date) -> bool {
        let mut found = false;
        self.each(start, date, date, |_| {
            found = true;
            false
        });
        found
    }

    /// Hand each date within `from..=to` to `take`, in order, until it says
    /// false. `start` is always the first of them, whatever the parts say:
    /// that is the meeting a person made (RFC 5545 section 3.8.5.3, and what
    /// phones show).
    fn each(&self, start: Date, from: Date, to: Date, mut take: impl FnMut(Date) -> bool) {
        let last = self.until.and_then(Until::date).map_or(to, |until| until.min(to));
        // More than the calendar has days, when nothing is counted.
        let mut left = self.count.unwrap_or(u32::MAX);
        if left == 0 || last < start {
            return;
        }
        // With a COUNT every date before the range counts, so begin at the
        // start; without one, just before the range.
        let mut first = if self.count.is_some() { start } else { from.max(start) };
        if first == start {
            left -= 1;
            if (start >= from && !take(start)) || left == 0 {
                return;
            }
            let Some(next) = start.plus_days(1) else { return };
            first = next;
        }
        self.filled_from(start).each_named(start, first, last, |date| {
            left -= 1;
            (date < from || take(date)) && left > 0
        });
    }

    /// Hand each date within `from..=to` its parts name to `take`, in order,
    /// until it says false. Periods are counted from `start`, both ways; its
    /// end and its count are the caller's. Needs [`Rule::filled_from`].
    fn each_named(&self, start: Date, from: Date, to: Date, mut take: impl FnMut(Date) -> bool) {
        let mut n = self.first_period(start, from);
        loop {
            let Some((first, length)) = self.period(start, n) else {
                // Before the calendar began, or after its end.
                if n < 0 {
                    n += 1;
                    continue;
                }
                return;
            };
            if first > to.days_since_epoch() {
                return;
            }
            for date in self.days_of(first, length) {
                if date > to {
                    return;
                }
                if date >= from && !take(date) {
                    return;
                }
            }
            n += 1;
        }
    }

    /// The rule with what it leaves unsaid taken from its start: a bare
    /// `FREQ=MONTHLY` is the start's day of the month.
    fn filled_from(&self, start: Date) -> Rule {
        let mut rule = self.clone();
        if rule.narrows() {
            if !rule.by_week_no.is_empty() && rule.by_day.is_empty() {
                rule.by_day.push(ByDay {
                    ordinal: 0,
                    weekday: start.weekday(),
                });
            }
            return rule;
        }
        match rule.freq {
            Freq::Daily => {}
            Freq::Weekly => rule.by_day.push(ByDay {
                ordinal: 0,
                weekday: start.weekday(),
            }),
            Freq::Monthly => rule.by_month_day.push(start.day() as i8),
            Freq::Yearly => {
                if rule.by_month.is_empty() {
                    rule.by_month.push(start.month());
                }
                rule.by_month_day.push(start.day() as i8);
            }
        }
        rule
    }

    /// A period that surely ends before `from`, near it.
    fn first_period(&self, start: Date, from: Date) -> i64 {
        let away = from.days_after(start);
        let (shortest, longest) = match self.freq {
            Freq::Daily => (1, 1),
            Freq::Weekly => (7, 7),
            Freq::Monthly => (28, 31),
            Freq::Yearly => (365, 366),
        };
        let length = if away < 0 { shortest } else { longest };
        away.div_euclid(length * i64::from(self.interval.max(1))) - 1
    }

    /// The `n`th period from the one `start` is in: its first day and how
    /// many it has. None past the calendar's end.
    fn period(&self, start: Date, n: i64) -> Option<(i64, i64)> {
        let step = n.checked_mul(i64::from(self.interval.max(1)))?;
        let day = start.days_since_epoch();
        let (first, length) = match self.freq {
            Freq::Daily => (day.checked_add(step)?, 1),
            Freq::Weekly => {
                let into = i64::from((start.weekday().number() + 7 - self.week_start.number()) % 7);
                ((day - into).checked_add(step.checked_mul(7)?)?, 7)
            }
            Freq::Monthly => {
                let months = month_number(start).checked_add(step)?;
                let (year, month) = month_of(months)?;
                let before: i64 = (1..month).map(|earlier| i64::from(month_length(year, earlier))).sum();
                (days_to_year(year) + before, i64::from(month_length(year, month)))
            }
            Freq::Yearly => {
                let year = i32::try_from(i64::from(start.year()).checked_add(step)?).ok()?;
                (days_to_year(year), year_length(year))
            }
        };
        Some((first, length))
    }

    /// The days of one period, in order.
    fn days_of(&self, first: i64, length: i64) -> Vec<Date> {
        let days: Vec<Date> = (first..first + length)
            .filter_map(Date::from_days)
            .filter(|date| self.names(*date))
            .collect();
        if self.by_set_pos.is_empty() {
            return days;
        }
        days.iter()
            .enumerate()
            .filter(|(at, _)| {
                self.by_set_pos
                    .iter()
                    .any(|n| is_nth(*at as i64 + 1, days.len() as i64, i64::from(*n)))
            })
            .map(|(_, date)| *date)
            .collect()
    }

    /// Whether every `BY` part it has names `date`.
    fn names(&self, date: Date) -> bool {
        let day = i64::from(date.day());
        let month = i64::from(month_length(date.year(), date.month()));
        let day_of_year = day_of_year(date);
        (self.by_month.is_empty() || self.by_month.contains(&date.month()))
            && (self.by_month_day.is_empty() || self.by_month_day.iter().any(|n| is_nth(day, month, i64::from(*n))))
            && (self.by_year_day.is_empty()
                || self
                    .by_year_day
                    .iter()
                    .any(|n| is_nth(day_of_year, year_length(date.year()), i64::from(*n))))
            && (self.by_week_no.is_empty() || {
                let (week, weeks) = self.week_of(date);
                self.by_week_no.iter().any(|n| is_nth(week, weeks, i64::from(*n)))
            })
            && (self.by_day.is_empty() || self.by_day.iter().any(|entry| self.is_that_day(entry, date)))
    }

    /// Whether `date` is `entry`'s weekday, and the one its ordinal counts: in
    /// its month, or in its year for a yearly rule that names no month.
    fn is_that_day(&self, entry: &ByDay, date: Date) -> bool {
        if date.weekday() != entry.weekday {
            return false;
        }
        let (at, length) = if self.freq == Freq::Yearly && self.by_month.is_empty() {
            (day_of_year(date), year_length(date.year()))
        } else {
            (i64::from(date.day()), i64::from(month_length(date.year(), date.month())))
        };
        is_nth_week(at, length, entry.ordinal)
    }

    /// The week `date` is in, and how many weeks that week's year has: the
    /// first week is the first with four days in the year (ISO 8601, with
    /// the rule's own first day of the week).
    fn week_of(&self, date: Date) -> (i64, i64) {
        let day = date.days_since_epoch();
        let into = i64::from((date.weekday().number() + 7 - self.week_start.number()) % 7);
        // The week belongs to the year its fourth day is in.
        let year = Date::from_days(day - into + 3).map_or(date.year(), Date::year);
        let first = self.first_week(year);
        ((day - first).div_euclid(7) + 1, (self.first_week(year + 1) - first) / 7)
    }

    /// The day `year`'s first week starts on.
    fn first_week(&self, year: i32) -> i64 {
        // Day four of the year is in its first week whatever the weekday.
        let fourth = days_to_year(year) + 3;
        let into = (weekday_number(fourth) + 7 - i64::from(self.week_start.number())) % 7;
        fourth - into
    }
}

/// Whether the `at`th of `length` is the one `n` counts to, from the front or
/// (negative) from the back.
pub(super) fn is_nth(at: i64, length: i64, n: i64) -> bool {
    at == if n > 0 { n } else { length + 1 + n }
}

/// Whether day `at` of `length` is in the `n`th week of them, from the front
/// or (negative) from the back; any week will do for 0.
pub(super) fn is_nth_week(at: i64, length: i64, n: i8) -> bool {
    match i64::from(n) {
        0 => true,
        n if n > 0 => (at - 1) / 7 + 1 == n,
        n => (length - at) / 7 + 1 == -n,
    }
}

/// Months since the year 0.
pub(super) fn month_number(date: Date) -> i64 {
    i64::from(date.year()) * 12 + i64::from(date.month()) - 1
}

/// The year and month a [`month_number`] is, also just outside the calendar.
pub(super) fn month_of(number: i64) -> Option<(i32, u8)> {
    let year = i32::try_from(number.div_euclid(12)).ok()?;
    Some((year, (number.rem_euclid(12) + 1) as u8))
}

fn year_length(year: i32) -> i64 {
    if is_leap(year) { 366 } else { 365 }
}

fn day_of_year(date: Date) -> i64 {
    date.days_since_epoch() - days_to_year(date.year()) + 1
}

/// The day number of January 1st, also just outside the calendar's years.
fn days_to_year(year: i32) -> i64 {
    let before = i64::from(year) - 1;
    before * 365 + before.div_euclid(4) - before.div_euclid(100) + before.div_euclid(400) - 719_162
}

/// 0 = Monday … 6 = Sunday; 1970-01-01 was a Thursday.
fn weekday_number(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}
