//! How a repeating to-do moves on to its next occurrence, and back to the
//! last one when that wasn't done after all.

use alloc::string::ToString;

use time::{Date, Freq, Rule, Until, month_length};

use crate::{Anchor, Repeat, Status, Todo};

/// The to-do after one occurrence is completed on `on`, if it repeats and
/// there is a next one; none when it doesn't (so it is simply done).
pub(crate) fn rolled_forward(todo: &Todo, on: Date) -> Option<Todo> {
    let repeat = todo.repeat.as_ref()?;
    let rule = repeat.rule()?;
    let current = todo.occurrence_date().unwrap_or(on);
    let next = match repeat.anchor {
        // The calendar decides: the first date after today, or after the one
        // just finished when that was still ahead.
        Anchor::Scheduled => rule.next_after(current, current.max(on))?,
        Anchor::Completion => counted_from(&rule, on)?,
    };
    let mut rolled = moved_to(todo, next);
    rolled.repeat = Some(with_fewer_left(repeat, &rule, dates_used(&rule, repeat.anchor, current, next))?);
    // Counted from the day it was done: one done early was done that day, and
    // the date it was for is still to come.
    rolled.completed.insert(match repeat.anchor {
        Anchor::Scheduled => current,
        Anchor::Completion => current.min(on),
    });
    rolled.completed_on = Some(on);
    rolled.status = Status::Open;
    rolled.waiting = None;
    Some(rolled)
}

/// The to-do with its last finished occurrence not done after all: it is for
/// that date again. None when it doesn't repeat, or was never done.
pub(crate) fn taken_back(todo: &Todo) -> Option<Todo> {
    let repeat = todo.repeat.as_ref()?;
    let rule = repeat.rule()?;
    let last = *todo.completed.last()?;
    let mut back = moved_to(todo, last);
    if let Some(count) = rule.count {
        // The date it rolled to then, wherever a person has put it since.
        let uncounted = Rule {
            count: None,
            ..rule.clone()
        };
        let rolled_to = todo.completed_on.and_then(|on| uncounted.next_after(last, on.max(last)));
        if let Some(current) = rolled_to.or(todo.occurrence_date()) {
            let used = dates_used(&rule, repeat.anchor, last, current);
            back.repeat = Some(with_left(repeat, &rule, count.saturating_add(used)));
        }
    }
    back.completed.remove(&last);
    back.completed_on = None;
    Some(back)
}

/// The to-do on another date. The plan stays as far from the deadline as it
/// was; a time slot was for the old date, and a new one is the person's to choose.
fn moved_to(todo: &Todo, to: Date) -> Todo {
    let moved_by = todo.occurrence_date().map_or(0, |current| to.days_after(current));
    Todo {
        due: (todo.due.is_some() || todo.scheduled.is_none()).then_some(to),
        scheduled: todo.scheduled.and_then(|scheduled| scheduled.plus_days(moved_by)),
        placed: None,
        ..todo.clone()
    }
}

/// The next date when the interval counts from the day it was done: so many
/// days, weeks, months or years later. A month later than the 31st is the
/// last day of a shorter month, never the month after it: the rent done on
/// January 31 is due again in February. (The calendar's own rule skips a
/// month without that day, which is right for [`Anchor::Scheduled`].)
fn counted_from(rule: &Rule, done: Date) -> Option<Date> {
    let months = match rule.freq {
        Freq::Monthly => rule.interval,
        Freq::Yearly => rule.interval.checked_mul(12)?,
        Freq::Daily | Freq::Weekly => return rule.next_after(done, done),
    };
    if names_its_days(rule) {
        return rule.next_after(done, done);
    }
    let next = months_later(done, months)?;
    let last = rule.until.and_then(Until::date);
    last.is_none_or(|last| next <= last).then_some(next)
}

/// Whether the rule says which days ("the first Sunday"), and not only how often.
fn names_its_days(rule: &Rule) -> bool {
    !(rule.by_month.is_empty()
        && rule.by_week_no.is_empty()
        && rule.by_year_day.is_empty()
        && rule.by_month_day.is_empty()
        && rule.by_day.is_empty())
}

/// The same day `months` later, or the last of that month when it is shorter.
fn months_later(date: Date, months: u32) -> Option<Date> {
    let month = i64::from(date.month()) - 1 + i64::from(months);
    let year = i32::try_from(i64::from(date.year()) + month / 12).ok()?;
    let month = u8::try_from(month % 12 + 1).ok()?;
    Date::new(year, month, date.day().min(month_length(year, month)))
}

/// How many of a rule's dates it takes from one occurrence to the next: on
/// the calendar the ones missed between them too, and one when the interval
/// counts from the day it was done.
fn dates_used(rule: &Rule, anchor: Anchor, from: Date, to: Date) -> u32 {
    match anchor {
        Anchor::Completion => 1,
        Anchor::Scheduled => {
            let uncounted = Rule {
                count: None,
                ..rule.clone()
            };
            uncounted.count_before(from, to).max(1)
        }
    }
}

/// The repeat with `used` dates fewer to go, when it counts them: a `COUNT` is
/// what is left of it. None when that was the last.
fn with_fewer_left(repeat: &Repeat, rule: &Rule, used: u32) -> Option<Repeat> {
    match rule.count {
        None => Some(repeat.clone()),
        Some(count) if count > used => Some(with_left(repeat, rule, count - used)),
        Some(_) => None,
    }
}

fn with_left(repeat: &Repeat, rule: &Rule, count: u32) -> Repeat {
    let rule = Rule {
        count: Some(count),
        ..rule.clone()
    };
    Repeat {
        rule: rule.to_string(),
        anchor: repeat.anchor,
    }
}
