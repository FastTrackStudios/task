//! A series dragged to another day: what its rule becomes, and where each of
//! its meetings went.

use alloc::{collections::BTreeSet, vec, vec::Vec};

use super::{
    ByDay, Freq, Rule, Until,
    days::{is_nth, is_nth_week, month_number, month_of},
};
use crate::{Date, Weekday, month_length};

/// A series after one of its meetings was dragged from a date to another,
/// for the whole series. Its rule and first date say where the meetings are
/// now; [`Moved::date`] says where the one that was on a date went, which is
/// what the dates left out and the meetings changed on their own need, or
/// they come back to life. [`Moved::added`] are the dates the new rule has
/// that no meeting went to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub rule: Rule,
    pub start: Date,
    was: Rule,
    was_start: Date,
    from: Date,
    to: Date,
    way: Way,
    /// Where the first meeting is now, when it is on a day its rule doesn't
    /// name ("every Monday", started on a Wednesday).
    odd: Option<Date>,
}

/// How the meetings go along with the dragged one.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Way {
    /// They don't.
    Alone,
    /// The ones on its weekday by as many days, the others by theirs.
    Days { by: i64, others: i64 },
    /// Each from its place in a month to a place in another.
    Months(Vec<Step>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Step {
    was: Place,
    now: Place,
    months: i64,
}

/// A day, as a month counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Any,
    Day(i8),
    Nth(ByDay),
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
            way: Way::Alone,
            odd: None,
        };
        if from == to {
            return moved;
        }
        (moved.rule, moved.way) = self.plain().dragged(start, from, to);
        moved.start = moved.first();
        moved.end();
        moved
    }

    /// The same days, said the way a drag can change: "the second Tuesday"
    /// is `BYDAY=2TU`, however a program wrote it.
    fn plain(&self) -> Rule {
        let mut rule = self.clone();
        if rule.freq == Freq::Weekly && !rule.by_set_pos.is_empty() && rule.by_month_day.is_empty() {
            let mut days: Vec<Weekday> = rule.by_day.iter().map(|entry| entry.weekday).collect();
            days.sort_by_key(|day| into_week(*day, rule.week_start));
            days.dedup();
            let count = days.len() as i64;
            let picked: Vec<ByDay> = (1..)
                .zip(days)
                .filter(|(at, _)| rule.by_set_pos.iter().any(|n| is_nth(*at, count, i64::from(*n))))
                .map(|(_, weekday)| ByDay { ordinal: 0, weekday })
                .collect();
            if !picked.is_empty() {
                rule.by_day = picked;
            }
            rule.by_set_pos.clear();
        } else if rule.freq == Freq::Daily {
            rule.by_set_pos.clear();
        }
        let every = matches!(rule.freq, Freq::Daily | Freq::Weekly) && rule.interval <= 1;
        if every && !rule.by_month_day.is_empty() && rule.by_set_pos.is_empty() {
            rule.freq = Freq::Monthly;
        }
        let one_month = rule.freq == Freq::Monthly || (rule.freq == Freq::Yearly && rule.by_month.len() == 1);
        let only_days = rule.by_month_day.is_empty() && rule.by_year_day.is_empty() && rule.by_week_no.is_empty();
        if let ([n @ -5..=5], [entry], true) = (rule.by_set_pos.as_slice(), rule.by_day.as_slice(), one_month && only_days)
            && entry.ordinal == 0
        {
            rule.by_day = vec![ByDay {
                ordinal: *n as i8,
                weekday: entry.weekday,
            }];
            rule.by_set_pos.clear();
        }
        rule
    }

    /// What it becomes, and how its meetings get there.
    fn dragged(&self, start: Date, from: Date, to: Date) -> (Rule, Way) {
        let named = self.in_step(start, from);
        // The first meeting of "every Monday" on a Wednesday isn't one of the
        // Mondays: it goes alone, as long as it stays the first.
        if from == start && !named && self.may_lead(to, self.first_named(start)) {
            return (self.clone(), Way::Alone);
        }
        match self.freq {
            Freq::Daily | Freq::Weekly => self.weeks_dragged(from, to, named),
            Freq::Monthly | Freq::Yearly => self.months_dragged(start, from, to, named),
        }
    }

    /// Whether a series can start on `odd`, a day it doesn't name, with
    /// `first` its next date.
    fn may_lead(&self, odd: Date, first: Option<Date>) -> bool {
        let Some(first) = first else { return true };
        let uncounted = Rule {
            count: None,
            ..self.clone()
        };
        odd < first && uncounted.falls_on(odd, first)
    }

    fn weeks_dragged(&self, from: Date, to: Date, named: bool) -> (Rule, Way) {
        let by = to.days_after(from);
        let mut rule = self.clone();
        let others = if self.by_day.len() < 2 || !named || (self.freq == Freq::Daily && self.interval > 1) {
            rule.turn(by);
            if self.interval > 1 && (self.by_day.len() > 1 || !named) {
                rule.week_start = turned(rule.week_start, by);
            }
            by
        } else {
            rule.by_day = weekday_to(&self.by_day, from, to);
            let (others, week_start) = self.weeks_moved(from, to);
            rule.week_start = week_start;
            others
        };
        (rule, Way::Days { by, others })
    }

    /// Every weekday it names, `by` days on.
    fn turn(&mut self, by: i64) {
        for entry in &mut self.by_day {
            entry.weekday = turned(entry.weekday, by);
        }
        self.by_day.sort_by_key(|entry| entry.weekday);
        self.by_day = each_once(&self.by_day);
    }

    /// Several days in every other week are one group. When the days still
    /// fit in seven the others stay, and the week starts on the first of
    /// them; else the whole group goes to the week the one was dragged to.
    /// How many days the others move, and what a week starts on now.
    fn weeks_moved(&self, from: Date, to: Date) -> (i64, Weekday) {
        if self.freq != Freq::Weekly || self.interval <= 1 {
            return (0, self.week_start);
        }
        let was = into_week(from.weekday(), self.week_start);
        let by = to.days_after(from);
        let places = |of: fn(i64, i64) -> i64| {
            let others = self
                .by_day
                .iter()
                .map(|entry| into_week(entry.weekday, self.week_start) - was)
                .filter(|place| *place != 0);
            others.fold(by, of)
        };
        let (first, last) = (places(i64::min), places(i64::max));
        match from.plus_days(first) {
            Some(first_day) if last - first < 7 => (0, first_day.weekday()),
            _ => (7 * (was + by).div_euclid(7), self.week_start),
        }
    }

    fn months_dragged(&self, start: Date, from: Date, to: Date, named: bool) -> (Rule, Way) {
        let simple = self.by_set_pos.is_empty() && self.by_week_no.is_empty() && self.by_year_day.is_empty();
        let every_weekday = !self.by_day.is_empty() && self.by_day.iter().all(|entry| entry.ordinal == 0);
        if named && simple && every_weekday && self.by_month_day.is_empty() {
            // "Thursdays in summer": the months are a filter, not a place.
            let rule = Rule {
                by_day: weekday_to(&self.by_day, from, to),
                ..self.clone()
            };
            let by = to.days_after(from);
            return (rule, Way::Days { by, others: 0 });
        }
        let along = match named {
            true if simple => self.places_dragged(start, from, to).or_else(|| self.days_dragged(from, to)),
            true => self.days_dragged(from, to),
            false => None,
        };
        // "The last working day of the month" has no neighbour: it becomes
        // the day it was dropped on.
        along.unwrap_or_else(|| self.one_day(from, to))
    }

    /// Its days, as places in a month; none when they are no such thing.
    fn places(&self, start: Date) -> Option<Vec<Place>> {
        if self.by_day.is_empty() {
            return Some(if self.by_month_day.is_empty() {
                vec![Place::Day(start.day() as i8)]
            } else {
                self.by_month_day.iter().copied().map(Place::Day).collect()
            });
        }
        let in_year = self.freq == Freq::Yearly && self.by_month.is_empty();
        if !self.by_month_day.is_empty() || in_year || self.by_day.iter().any(|entry| entry.ordinal == 0) {
            return None;
        }
        Some(self.by_day.iter().copied().map(Place::Nth).collect())
    }

    /// The place the dragged meeting has goes where it was dropped. The
    /// others stay, or go to the same month when the months are counted in
    /// twos or named.
    fn places_dragged(&self, start: Date, from: Date, to: Date) -> Option<(Rule, Way)> {
        let months = month_number(to) - month_number(from);
        let together = self.interval > 1 || !self.by_month.is_empty();
        let steps: Vec<Step> = self
            .places(start)?
            .into_iter()
            .map(|was| {
                let dragged = was.names(from);
                Step {
                    was,
                    now: if dragged { was.dropped(from, to) } else { was },
                    months: if dragged || together { months } else { 0 },
                }
            })
            .collect();
        let now = each_once(&steps.iter().map(|step| step.now).collect::<Vec<_>>());
        let days: Vec<i8> = now
            .iter()
            .filter_map(|place| if let Place::Day(day) = place { Some(*day) } else { None })
            .collect();
        let mut rule = self.clone();
        if !self.by_day.is_empty() {
            rule.by_day = now
                .iter()
                .filter_map(|place| if let Place::Nth(entry) = place { Some(*entry) } else { None })
                .collect();
        } else if !self.by_month_day.is_empty() {
            rule.by_month_day = days;
        } else if days.first().is_some_and(|day| *day < 0) {
            // A bare rule takes its day from its start, which can't say "the last".
            rule.by_month_day = days;
            if self.freq == Freq::Yearly && self.by_month.is_empty() {
                rule.by_month = vec![from.month()];
            }
        }
        rule.by_month = months_on(&rule.by_month, months);
        Some((rule, Way::Months(steps)))
    }

    /// "The Friday that is a 13th": both numbers go along, as long as every
    /// month has such a day.
    fn days_dragged(&self, from: Date, to: Date) -> Option<(Rule, Way)> {
        let by = to.days_after(from);
        if self.by_month_day.is_empty()
            || !self.by_week_no.is_empty()
            || !self.by_year_day.is_empty()
            || self.by_day.iter().any(|entry| entry.ordinal != 0)
        {
            return None;
        }
        let stays = |day: i64| (1..=28).contains(&day.abs());
        let mut days = Vec::new();
        for was in self.by_month_day.iter().copied().map(i64::from) {
            let now = was + by;
            if !stays(was) || !stays(now) || (was > 0) != (now > 0) {
                return None;
            }
            days.push(now as i8);
        }
        let mut rule = Rule {
            by_month_day: days,
            ..self.clone()
        };
        rule.turn(by);
        Some((rule, Way::Days { by, others: by }))
    }

    /// One day a month, or a year: the one it was dropped on.
    fn one_day(&self, from: Date, to: Date) -> (Rule, Way) {
        let months = month_number(to) - month_number(from);
        let simple = self.by_set_pos.is_empty() && self.by_week_no.is_empty() && self.by_year_day.is_empty();
        let once = self.freq == Freq::Yearly && (self.by_month.is_empty() || !simple);
        let day = if to.day() <= 28 { to.day() as i8 } else { from_the_end(to) };
        let rule = Rule {
            by_day: Vec::new(),
            by_set_pos: Vec::new(),
            by_week_no: Vec::new(),
            by_year_day: Vec::new(),
            by_month_day: vec![day],
            by_month: if once {
                vec![to.month()]
            } else {
                months_on(&self.by_month, months)
            },
            ..self.clone()
        };
        let step = Step {
            was: Place::Any,
            now: Place::Day(day),
            months,
        };
        (rule, Way::Months(vec![step]))
    }
}

impl Place {
    fn names(self, date: Date) -> bool {
        let (day, length) = (i64::from(date.day()), i64::from(month_length(date.year(), date.month())));
        match self {
            Place::Any => true,
            Place::Day(n) => is_nth(day, length, i64::from(n)),
            Place::Nth(entry) => date.weekday() == entry.weekday && is_nth_week(day, length, entry.ordinal),
        }
    }

    /// The day it names in a month ([`month_number`]), if that has one.
    fn in_month(self, month: i64) -> Option<Date> {
        let (year, month) = month_of(month)?;
        (1..=month_length(year, month))
            .filter_map(|day| Date::new(year, month, day))
            .find(|date| self.names(*date))
    }

    /// The place `to` is, said the way this one says `from`.
    fn dropped(self, from: Date, to: Date) -> Place {
        let is_last = to.day() == month_length(to.year(), to.month());
        let months = month_number(to) - month_number(from);
        match self {
            Place::Day(n) if n < 0 && months == 0 => Place::Day(from_the_end(to)),
            // Back over the end of a month (the 1st, to the 31st before it)
            // it is the last day: not every month has a 31st.
            Place::Day(_) if is_last && months < 0 => Place::Day(-1),
            Place::Any | Place::Day(_) => Place::Day(to.day() as i8),
            Place::Nth(entry) => Place::Nth(ByDay {
                ordinal: ordinal(entry.ordinal, from, to),
                weekday: to.weekday(),
            }),
        }
    }
}

/// Which of its month's weekdays `to` is, counted from the end `was` counts
/// from. Not every month has a fifth of a weekday, so across the end of a
/// month it counts from the other end ("the first Tuesday", dragged from the
/// 1st to the Monday before it, is the last Monday).
fn ordinal(was: i8, from: Date, to: Date) -> i8 {
    let front = ((to.day() - 1) / 7 + 1) as i8;
    let back = -(((month_length(to.year(), to.month()) - to.day()) / 7 + 1) as i8);
    let months = month_number(to) - month_number(from);
    if months < 0 && back == -1 {
        -1
    } else if months != 0 || was > 0 {
        if front == 5 && was != 5 { -1 } else { front }
    } else if back == -5 && was != -5 {
        1
    } else {
        back
    }
}

/// `date`'s day counted from its month's end: the last is -1.
fn from_the_end(date: Date) -> i8 {
    date.day() as i8 - month_length(date.year(), date.month()) as i8 - 1
}

/// How many days into a week that starts on `week_start` a weekday is.
fn into_week(day: Weekday, week_start: Weekday) -> i64 {
    i64::from((day.number() + 7 - week_start.number()) % 7)
}

fn turned(day: Weekday, by: i64) -> Weekday {
    let number = (i64::from(day.number()) + by).rem_euclid(7);
    Weekday::from_number(number as u8).unwrap_or(day)
}

fn weekday_to(days: &[ByDay], from: Date, to: Date) -> Vec<ByDay> {
    let mut days = days.to_vec();
    for entry in &mut days {
        if entry.weekday == from.weekday() {
            entry.weekday = to.weekday();
        }
    }
    days.sort_by_key(|entry| entry.weekday);
    each_once(&days)
}

fn months_on(months: &[u8], by: i64) -> Vec<u8> {
    let on: BTreeSet<u8> = months
        .iter()
        .map(|month| ((i64::from(*month) - 1 + by).rem_euclid(12) + 1) as u8)
        .collect();
    on.into_iter().collect()
}

fn each_once<T: Copy + PartialEq>(all: &[T]) -> Vec<T> {
    let mut once: Vec<T> = Vec::new();
    for one in all {
        if !once.contains(one) {
            once.push(*one);
        }
    }
    once
}

impl Moved {
    /// Where the meeting that was on `old` is now. None when there was none
    /// on that date, or when its month has no such day.
    pub fn date(&self, old: Date) -> Option<Date> {
        if self.was.falls_on(self.was_start, old) {
            self.went(old)
        } else {
            None
        }
    }

    /// The dates the new rule has that no meeting went to, beside its ends:
    /// a Tuesday that was before the first class, once the Thursday moved to
    /// the Monday before it.
    pub fn added(&self) -> Vec<Date> {
        if self.from == self.to {
            return Vec::new();
        }
        let counted = self.was.count.and_then(|_| self.was.last_date(self.was_start));
        if let Some(last) = counted {
            let went: BTreeSet<Date> = self
                .was
                .dates(self.was_start, self.was_start, last)
                .into_iter()
                .filter_map(|old| self.went(old))
                .collect();
            let Some(now_last) = went.last() else { return Vec::new() };
            let mut now = self.rule.dates(self.start, self.start, *now_last);
            now.retain(|date| !went.contains(date));
            return now;
        }
        let reach = self.reach();
        let mut spans = vec![(self.was_start.plus_days(-reach), self.was_start.plus_days(-1))];
        if let Some(until) = self.was.until.and_then(Until::date) {
            let after = until
                .plus_days(1)
                .map(|first| (Some(first), until.plus_days(reach).or(Some(Date::LAST))));
            spans.extend(after);
        }
        // Where the meetings would have gone that never were.
        let mut added = BTreeSet::new();
        for (first, last) in spans {
            let Some(last) = last else { continue };
            for old in self.was.named_between(self.was_start, first.unwrap_or(Date::FIRST), last) {
                if self.was.falls_on(self.was_start, old) {
                    continue;
                }
                if let Some(new) = self.went(old)
                    && self.rule.falls_on(self.start, new)
                    && !self.came_to(new)
                {
                    added.insert(new);
                }
            }
        }
        added.into_iter().collect()
    }

    /// Whether a meeting there was went to `new`.
    fn came_to(&self, new: Date) -> bool {
        let first = new.plus_days(-self.reach()).unwrap_or(Date::FIRST);
        let last = new.plus_days(self.reach()).unwrap_or(Date::LAST);
        self.was
            .dates(self.was_start, first, last)
            .into_iter()
            .any(|old| self.went(old) == Some(new))
    }

    fn by(&self) -> i64 {
        self.to.days_after(self.from)
    }

    /// The furthest a meeting goes, and a year to spare.
    fn reach(&self) -> i64 {
        self.by().abs() + 366
    }

    /// Where a meeting on `old` goes, whether there was one or not.
    fn went(&self, old: Date) -> Option<Date> {
        if self.odd.is_some() && old == self.was_start {
            return self.odd;
        }
        match &self.way {
            Way::Alone if old == self.from => Some(self.to),
            Way::Alone => Some(old),
            Way::Days { by, .. } if old.weekday() == self.from.weekday() => old.plus_days(*by),
            Way::Days { others, .. } => old.plus_days(*others),
            Way::Months(steps) => steps
                .iter()
                .filter(|step| step.was.names(old))
                .find_map(|step| step.now.in_month(self.month_after(old, step.months))),
        }
    }

    /// The month a meeting on `old` goes to. In a rule that counts years or
    /// has one month a year, it keeps to those.
    fn month_after(&self, old: Date, months: i64) -> i64 {
        let month = month_number(old) + months;
        let one = match self.rule.by_month.as_slice() {
            [only] => Some(i64::from(*only) - 1),
            _ => None,
        };
        if self.rule.freq != Freq::Yearly || (one.is_none() && self.rule.interval <= 1) {
            return month;
        }
        let year = i64::from(old.year()) + i64::from(self.to.year()) - i64::from(self.from.year());
        year * 12 + one.unwrap_or_else(|| month.rem_euclid(12))
    }

    /// The first date of the moved series; notes where a first meeting went
    /// that its rule doesn't name.
    fn first(&mut self) -> Date {
        let until = self.from.max(self.was_start).plus_days(self.reach()).unwrap_or(Date::LAST);
        let odd = !self.was.in_step(self.was_start, self.was_start);
        let olds = self.was.dates(self.was_start, self.was_start, until);
        // "Tuesdays, every other month": the months counted stay the same.
        let keeps =
            matches!(self.way, Way::Days { .. }) && matches!(self.rule.freq, Freq::Monthly | Freq::Yearly) && self.rule.interval > 1;
        let first = olds
            .into_iter()
            .skip(usize::from(odd))
            .filter_map(|old| self.went(old))
            .filter(|new| !keeps || self.rule.in_step(self.was_start, *new))
            .min();
        let along = self.was_start.plus_days(self.by()).unwrap_or(self.was_start);
        if !odd {
            return first.unwrap_or(along);
        }
        let stays = (self.from != self.was_start).then_some(self.was_start);
        for start in stays.into_iter().chain([along]) {
            if self.rule.may_lead(start, first) {
                self.odd = Some(start);
                return start;
            }
        }
        self.odd = Some(self.was_start);
        first.unwrap_or(self.was_start)
    }

    /// Its end, where its last meeting went.
    fn end(&mut self) {
        let Some(last) = self.was.last_date(self.was_start) else { return };
        let since = if self.was.count.is_some() {
            self.was_start
        } else {
            let recent = self.from.min(last).plus_days(-self.reach()).unwrap_or(Date::FIRST);
            recent.max(self.was_start)
        };
        let went: Vec<Option<Date>> = self
            .was
            .dates(self.was_start, since, last)
            .into_iter()
            .map(|old| self.went(old))
            .collect();
        let Some(now_last) = went.iter().flatten().max().copied() else {
            return;
        };
        if self.was.until.is_some() {
            self.rule.until = Some(Until::Day(now_last));
        }
        if self.was.count.is_some() {
            self.rule.count = None;
            // A month without the new day still counts as one of them.
            let without = went.iter().filter(|new| new.is_none()).count();
            let count = self.rule.dates(self.start, self.start, now_last).len() + without;
            self.rule.count = Some(u32::try_from(count).unwrap_or(u32::MAX));
        }
    }
}
