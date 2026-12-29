//! The days a rule gives. One way for all of it: each period (a day, week,
//! month or year) offers its days, every `BY` part leaves out the ones it
//! doesn't name, `BYSETPOS` picks from what is left, and `COUNT` counts them.

use alloc::vec::Vec;

use super::{ByDay, Freq, Rule};
use crate::{Date, date::is_leap, month_length};

/// The furthest [`Rule::next_after`] looks: Feb 29 on a Monday comes every 28
/// years, and across 2100 every 40.
const FURTHEST: i64 = 366 * 60;

impl Rule {
    /// The dates it falls on within `from..=to`, starting on `start` (its
    /// first possible date: the occasion's own). Exceptions are the caller's
    /// to leave out; `COUNT` counts them, as RFC 5545 does.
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
    /// possible date. None when the rule has run out.
    pub fn next_after(&self, start: Date, after: Date) -> Option<Date> {
        let first = after.plus_days(1)?;
        let mut next = None;
        self.each(start, first, first.plus_days(FURTHEST)?, |date| {
            next = Some(date);
            false
        });
        next
    }

    /// Its `n`th date (the first is 0), counting from `start`.
    pub fn nth(&self, start: Date, n: u32) -> Option<Date> {
        let mut left = n;
        let mut found = None;
        let furthest = Date::new(9999, 12, 31)?;
        self.each(start, start, furthest, |date| {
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
    /// false.
    fn each(&self, start: Date, from: Date, to: Date, mut take: impl FnMut(Date) -> bool) {
        let rule = self.filled_from(start);
        let last = rule.until.and_then(super::Until::date).map_or(to, |until| until.min(to));
        let mut seen: u32 = 0;
        // With a COUNT every date before the range counts, so start at the
        // start; without one, start just before the range.
        let mut period = if rule.count.is_some() {
            0
        } else {
            rule.periods_before(start, from)
        };
        while let Some((first, length)) = rule.period(start, period) {
            if first > last.days_since_epoch() {
                return;
            }
            for date in rule.days_of(first, length) {
                if date < start {
                    continue;
                }
                if date > last {
                    return;
                }
                seen = seen.saturating_add(1);
                if date >= from && !take(date) {
                    return;
                }
                if rule.count.is_some_and(|count| seen >= count) {
                    return;
                }
            }
            period += 1;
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

    /// How many whole periods surely end before `from`.
    fn periods_before(&self, start: Date, from: Date) -> i64 {
        let longest = match self.freq {
            Freq::Daily => 1,
            Freq::Weekly => 7,
            Freq::Monthly => 31,
            Freq::Yearly => 366,
        };
        (from.days_after(start) / (longest * i64::from(self.interval.max(1))) - 1).max(0)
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
                let months = (i64::from(start.month()) - 1).checked_add(step)?;
                let year = i32::try_from(i64::from(start.year()) + months.div_euclid(12)).ok()?;
                let month = (months.rem_euclid(12) + 1) as u8;
                (Date::new(year, month, 1)?.days_since_epoch(), i64::from(month_length(year, month)))
            }
            Freq::Yearly => {
                let year = i32::try_from(i64::from(start.year()).checked_add(step)?).ok()?;
                (Date::new(year, 1, 1)?.days_since_epoch(), year_length(year))
            }
        };
        Date::from_days(first)?;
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
        if entry.ordinal == 0 {
            return true;
        }
        let (at, length) = if self.freq == Freq::Yearly && self.by_month.is_empty() {
            (day_of_year(date), year_length(date.year()))
        } else {
            (i64::from(date.day()), i64::from(month_length(date.year(), date.month())))
        };
        let (from_front, from_back) = ((at - 1) / 7 + 1, (length - at) / 7 + 1);
        match i64::from(entry.ordinal) {
            n if n > 0 => from_front == n,
            n => from_back == -n,
        }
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
fn is_nth(at: i64, length: i64, n: i64) -> bool {
    at == if n > 0 { n } else { length + 1 + n }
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
