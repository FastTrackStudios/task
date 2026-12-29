//! A series dragged to another day: what its rule becomes, and where each of
//! its meetings went.

use alloc::vec;

use super::{ByDay, Freq, Rule, Until};
use crate::{Date, Weekday, month_length};

/// A series after one of its meetings was dragged from a date to another,
/// for the whole series. Its rule and first date say where the meetings are
/// now; [`Moved::date`] says where the one that was on a date went, which is
/// what the dates left out and the meetings changed on their own need, or
/// they come back to life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub rule: Rule,
    pub start: Date,
    was: Rule,
    was_start: Date,
    from: Date,
    to: Date,
    /// How many days the meetings on the other weekdays moved.
    others: i64,
}

impl Rule {
    /// This rule, starting on `start`, once its meeting on `from` is on `to`
    /// instead and every meeting like it moved the same way.
    ///
    /// - "Every Tuesday" dragged to a Wednesday is every Wednesday.
    /// - "Monday, Wednesday, Friday" with the Monday dragged to Tuesday is
    ///   Tuesday, Wednesday, Friday: the other days stay.
    /// - "The first Sunday" dragged to the second Saturday is the second
    ///   Saturday; "the 15th" dragged to the 16th is the 16th.
    ///
    /// Hand in the rule [`Rule::read_for`] gives, so its end is a date.
    pub fn moved(&self, start: Date, from: Date, to: Date) -> Moved {
        let mut moved = Moved {
            rule: self.clone(),
            start,
            was: self.clone(),
            was_start: start,
            from,
            to,
            others: 0,
        };
        if from == to {
            return moved;
        }
        moved.rule = self.with_days(from, to);
        (moved.others, moved.rule.week_start) = self.weeks_moved(from, to);
        moved.start = moved.first();
        if let Some(until) = self.until.and_then(Until::date) {
            moved.rule.until = moved.last(until).map(Until::Day);
        }
        moved
    }

    /// Several days in every other week are one group. When the days still
    /// fit in seven the others stay, and the week starts on the first of
    /// them; else the whole group goes to the week the one was dragged to.
    /// How many days the others move, and what a week starts on now.
    fn weeks_moved(&self, from: Date, to: Date) -> (i64, Weekday) {
        if self.freq != Freq::Weekly || self.interval == 1 || self.by_day.len() < 2 || !self.by_set_pos.is_empty() {
            return (0, self.week_start);
        }
        let into_week = |weekday: Weekday| i64::from((weekday.number() + 7 - self.week_start.number()) % 7);
        let was = into_week(from.weekday());
        let by = to.days_after(from);
        let places = |of: fn(i64, i64) -> i64| {
            let others = self
                .by_day
                .iter()
                .map(|entry| into_week(entry.weekday) - was)
                .filter(|place| *place != 0);
            others.fold(by, of)
        };
        let (first, last) = (places(i64::min), places(i64::max));
        match from.plus_days(first) {
            Some(first_day) if last - first < 7 => (0, first_day.weekday()),
            _ => (7 * (was + by).div_euclid(7), self.week_start),
        }
    }

    /// The `BY` parts after `from` became `to`.
    fn with_days(&self, from: Date, to: Date) -> Rule {
        let mut rule = self.clone();
        match rule.freq {
            // "The first of these days each week" is one day: it is this one now.
            Freq::Weekly if rule.by_set_pos.len() == 1 => {
                rule.by_set_pos.clear();
                rule.by_day = vec![ByDay {
                    ordinal: 0,
                    weekday: to.weekday(),
                }];
            }
            Freq::Daily | Freq::Weekly => {
                for entry in &mut rule.by_day {
                    if entry.weekday == from.weekday() {
                        entry.weekday = to.weekday();
                    }
                }
                rule.by_day.sort_by_key(|entry| entry.weekday);
                rule.by_day.dedup();
            }
            Freq::Monthly | Freq::Yearly if !rule.narrows() => {
                if rule.freq == Freq::Yearly && !rule.by_month.is_empty() {
                    carry_month(&mut rule, from, to);
                }
                if rule.freq == Freq::Monthly && day_of_month(from, to) < 0 {
                    rule.by_month_day = vec![-1];
                }
            }
            Freq::Monthly | Freq::Yearly => {
                let simple = rule.by_set_pos.is_empty() && rule.by_week_no.is_empty() && rule.by_year_day.is_empty();
                let within_year = rule.freq == Freq::Yearly && rule.by_month.is_empty();
                match (rule.by_day.as_slice(), rule.by_month_day.as_slice()) {
                    ([entry], []) if simple && entry.ordinal != 0 && !within_year => {
                        rule.by_day = vec![same_ordinal(*entry, to)];
                    }
                    ([], days) if simple && !days.is_empty() => {
                        let length = month_length(from.year(), from.month()) as i8;
                        let stays = (from.year(), from.month()) == (to.year(), to.month());
                        for day in &mut rule.by_month_day {
                            if *day == from.day() as i8 {
                                *day = day_of_month(from, to);
                            } else if *day == from.day() as i8 - length - 1 {
                                // Counted from the end, unless it left the month.
                                *day = to.day() as i8 - if stays { length + 1 } else { 0 };
                            }
                        }
                    }
                    // "The last weekday of the month" has no neighbour: it
                    // becomes the day it was dropped on.
                    _ => {
                        rule.by_day.clear();
                        rule.by_set_pos.clear();
                        rule.by_week_no.clear();
                        rule.by_year_day.clear();
                        rule.by_month_day = vec![to.day() as i8];
                        if within_year {
                            rule.by_month = vec![to.month()];
                        }
                    }
                }
                carry_month(&mut rule, from, to);
            }
        }
        rule
    }
}

/// The day of the month a drag to `to` means. Dragged back over the end of a
/// month (the 1st, to the 31st before it) it is the last day: not every month
/// has a 31st.
fn day_of_month(from: Date, to: Date) -> i8 {
    let is_last = to.day() == month_length(to.year(), to.month());
    if is_last && to < from.first_of_month() {
        -1
    } else {
        to.day() as i8
    }
}

fn carry_month(rule: &mut Rule, from: Date, to: Date) {
    for month in &mut rule.by_month {
        if *month == from.month() {
            *month = to.month();
        }
    }
    rule.by_month.sort_unstable();
    rule.by_month.dedup();
}

/// `to` said the way `entry` says a day: counted from the same end. Not
/// every month has a fifth of a weekday, so a drag across the end of a month
/// counts from the other end ("the first Tuesday", dragged from the 1st to
/// the Monday before it, is the last Monday).
fn same_ordinal(entry: ByDay, to: Date) -> ByDay {
    let length = month_length(to.year(), to.month());
    let from_start = ((to.day() - 1) / 7 + 1) as i8;
    let from_end = -(((length - to.day()) / 7 + 1) as i8);
    let ordinal = match (entry.ordinal > 0, from_start, from_end) {
        (true, 5, _) => -1,
        (true, nth, _) => nth,
        (false, _, -5) => 1,
        (false, _, nth) => nth,
    };
    ByDay {
        ordinal,
        weekday: to.weekday(),
    }
}

impl Moved {
    /// Where the meeting that was on `old` is now. None when there was none
    /// on that date.
    pub fn date(&self, old: Date) -> Option<Date> {
        if !self.was.falls_on(self.was_start, old) {
            return None;
        }
        if self.from == self.to {
            return Some(old);
        }
        self.carried(old, &self.rule)
    }

    /// Where `rule`, the moved one, has the meeting that was on `old`.
    fn carried(&self, old: Date, rule: &Rule) -> Option<Date> {
        let by = self.to.days_after(self.from);
        match self.was.freq {
            // The meetings on the dragged one's weekday move by as many days,
            // the others not at all or by whole weeks.
            Freq::Daily | Freq::Weekly if self.was.by_day.len() < 2 || old.weekday() == self.from.weekday() => old.plus_days(by),
            Freq::Daily | Freq::Weekly => old.plus_days(self.others),
            // Months are not one length: the new meeting nearest to where
            // the drag alone would put it.
            Freq::Monthly | Freq::Yearly => nearest(rule, self.start, old.plus_days(by)?),
        }
    }

    /// The first date of the moved series.
    fn first(&self) -> Date {
        let by = self.to.days_after(self.from);
        let near = self.was_start.plus_days(by).unwrap_or(self.was_start);
        // The first few meetings can change places: the earliest leads.
        let before = self.was_start.plus_days(-1).unwrap_or(self.was_start);
        let was_first = self.was.next_after(self.was_start, before).unwrap_or(self.was_start);
        let firsts = |days: i64| {
            let last = was_first.plus_days(days).unwrap_or(was_first);
            self.was.dates(self.was_start, was_first, last).into_iter()
        };
        let first = match self.was.freq {
            Freq::Daily | Freq::Weekly => firsts(6).filter_map(|old| self.carried(old, &self.rule)).min(),
            Freq::Monthly | Freq::Yearly if self.rule.narrows() => {
                let every = Rule {
                    until: None,
                    count: None,
                    interval: 1,
                    ..self.rule.clone()
                };
                let from = near.plus_days(-366).unwrap_or(near);
                firsts(27).filter_map(|old| nearest(&every, from, old.plus_days(by)?)).min()
            }
            Freq::Monthly | Freq::Yearly => None,
        };
        first.unwrap_or(near)
    }

    /// The last date it may fall on, when the last one before was `until`.
    fn last(&self, until: Date) -> Option<Date> {
        let endless = Rule {
            until: None,
            ..self.rule.clone()
        };
        let recent = until.plus_days(-366 * 4).unwrap_or(until).max(self.was_start);
        self.was
            .dates(self.was_start, recent, until)
            .into_iter()
            .rev()
            .take(7)
            .filter_map(|old| self.carried(old, &endless))
            .max()
            .or(Some(until))
    }
}

/// The date of `rule` nearest to `near`, at most half a month away.
fn nearest(rule: &Rule, start: Date, near: Date) -> Option<Date> {
    rule.dates(start, near.plus_days(-16)?, near.plus_days(16)?)
        .into_iter()
        .min_by_key(|date| date.days_after(near).abs())
}
