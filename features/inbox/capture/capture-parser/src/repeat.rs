//! Repeats as people say them, read from the start of a text.
//!
//! | Said | Rule |
//! |---|---|
//! | `daily`, `every 2 weeks`, `every other month` | the unit, with its interval |
//! | `every monday`, `every mon, wed and fri`, `every weekday`, `every weekend` | `WEEKLY` on those days |
//! | `monthly on the 15th`, `every 3 months on the last day`, `every 1st of the month`, `on the 1st of every month` | `MONTHLY` on that day |
//! | `every first monday`, `every last friday of the month` | `MONTHLY` on that weekday |
//! | `every december 24th`, `every year on 24 december` | `YEARLY` on that day |
//!
//! **A day some months lack is the last they have.** `every month on the 31st`
//! is the 28th in February: a rule with only a 31 in it skips five months of
//! the year, and rent is due in those too.
//!
//! ## Which anchor, and why it matters
//!
//! - **A phrase naming its days is `Scheduled`.** `every monday` means the
//!   calendar decides: a standup happens Monday whether or not you made last
//!   Monday's.
//! - **A bare interval is `Completion`.** `every 2 weeks` means two weeks
//!   after you did it. Anchoring a habit to the calendar generates a pile of
//!   overdue copies the first week you miss.

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use time::{Date, Freq, Rule, Weekday, month_length};
use todo::Anchor;

use crate::{
    Phrase, next_weekday,
    words::{after_word, digits, is_ended, next_word},
};

/// The repeat `text` starts with, and how many bytes of it that took.
pub(crate) fn read(text: &str, today: Date) -> Option<(Phrase, usize)> {
    let (cadence, rest) = unit_first(text)
        .or_else(|| days_first(text))
        .or_else(|| month_last(text))
        .filter(|(_, rest)| is_ended(rest))?;
    let phrase = Phrase {
        rule: cadence.rule(),
        anchor: cadence.anchor(),
        first: cadence.first(today)?,
    };
    Some((phrase, text.len() - rest.len()))
}

/// How often, and on which days.
struct Cadence {
    freq: Freq,
    interval: u32,
    days: Days,
}

/// The days a repeat names.
enum Days {
    /// None: it counts from when it was done.
    Unnamed,
    /// `monday`, `mon, wed and fri`, `weekday`.
    OfWeek(Vec<Weekday>),
    /// `the 1st`.
    OfMonth(u8),
    /// `the last day`.
    LastOfMonth,
    /// `the first monday`, or `the last friday` as -1.
    NthOfMonth(i8, Weekday),
    /// `december 24`.
    OfYear { month: u8, day: u8 },
}

impl Cadence {
    /// An RFC 5545 rule body.
    fn rule(&self) -> String {
        let every = self.rule_without_interval();
        if self.interval > 1 {
            format!("{every};INTERVAL={}", self.interval)
        } else {
            every
        }
    }

    fn rule_without_interval(&self) -> String {
        let freq = match self.freq {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        };
        format!("FREQ={freq}{}", self.days.parts())
    }

    fn anchor(&self) -> Anchor {
        match self.days {
            Days::Unnamed => Anchor::Completion,
            Days::OfWeek(_) | Days::OfMonth(_) | Days::LastOfMonth | Days::NthOfMonth(..) | Days::OfYear { .. } => Anchor::Scheduled,
        }
    }

    /// The first day it lands on: the next one it names, whatever the interval.
    /// `every other friday` starts this Friday, and the interval counts from
    /// there. A single weekday is never today, as [`next_weekday`] has it.
    fn first(&self, today: Date) -> Option<Date> {
        match &self.days {
            Days::Unnamed => Some(today),
            Days::OfWeek(days) if days.len() == 1 => days.first().map(|day| next_weekday(today, *day)),
            Days::OfWeek(_) | Days::OfMonth(_) | Days::LastOfMonth | Days::NthOfMonth(..) | Days::OfYear { .. } => {
                Rule::parse(&self.rule_without_interval())
                    .ok()?
                    .next_after(today, today.plus_days(-1)?)
            }
        }
    }
}

impl Days {
    /// The parts of a rule that name them, each with its `;`.
    fn parts(&self) -> String {
        match self {
            Days::Unnamed => String::new(),
            Days::OfWeek(days) => {
                let codes: Vec<&str> = days.iter().map(|day| day.code()).collect();
                format!(";BYDAY={}", codes.join(","))
            }
            Days::OfMonth(day) => day_or_the_last(*day),
            Days::LastOfMonth => ";BYMONTHDAY=-1".to_string(),
            Days::NthOfMonth(nth, weekday) => format!(";BYDAY={nth}{}", weekday.code()),
            Days::OfYear { month: 2, day } => format!(";BYMONTH=2{}", day_or_the_last(*day)),
            Days::OfYear { month, day } => format!(";BYMONTH={month};BYMONTHDAY={day}"),
        }
    }
}

/// `day` of the month, or the last a shorter month has: of the days from the
/// 28th up to it, the last there is.
fn day_or_the_last(day: u8) -> String {
    if day <= 28 {
        return format!(";BYMONTHDAY={day}");
    }
    let days: Vec<String> = (28..=day).map(|day| day.to_string()).collect();
    format!(";BYMONTHDAY={};BYSETPOS=-1", days.join(","))
}

// ── the ways to say one ─────────────────────────────────────────────────

/// `monthly` or `every 3 months`, perhaps with its days: `on the 1st`.
fn unit_first(text: &str) -> Option<(Cadence, &str)> {
    let (freq, interval, rest) = match adverb(text) {
        Some((freq, rest)) => (freq, 1, rest),
        None => every_unit(text)?,
    };
    let (days, rest) = after_word(rest, "on")
        .and_then(|rest| days_within(freq, rest))
        .filter(|(_, rest)| is_ended(rest))
        .unwrap_or((Days::Unnamed, rest));
    Some((Cadence { freq, interval, days }, rest))
}

/// `every monday and thursday`, `every first monday`, `every 1st of the
/// month`, `every december 24th`.
fn days_first(text: &str) -> Option<(Cadence, &str)> {
    let text = after_word(text, "every")?;
    let (interval, rest) = interval(text);
    if let Some((days, rest)) = weekdays(rest) {
        let freq = Freq::Weekly;
        return Some((Cadence { freq, interval, days }, rest));
    }
    let (freq, (days, rest)) = match day_of_each_month(text) {
        Some(found) => (Freq::Monthly, found),
        None => (Freq::Yearly, day_of_year(text)?),
    };
    let interval = 1;
    Some((Cadence { freq, interval, days }, rest))
}

/// `on the 1st of every month`.
fn month_last(text: &str) -> Option<(Cadence, &str)> {
    let (days, rest) = day_of_month(past(past(text, "on"), "the"))?;
    let (freq, interval, rest) = every_unit(past(rest, "of"))?;
    (freq == Freq::Monthly).then_some((Cadence { freq, interval, days }, rest))
}

/// The days `on` can name in one such unit.
fn days_within(freq: Freq, text: &str) -> Option<(Days, &str)> {
    match freq {
        Freq::Daily => None,
        Freq::Weekly => weekdays(text),
        Freq::Monthly => {
            let (days, rest) = day_of_month(past(text, "the"))?;
            Some((days, after_of_the_month(rest).unwrap_or(rest)))
        }
        Freq::Yearly => day_of_year(past(text, "the")),
    }
}

// ── how often ───────────────────────────────────────────────────────────

fn adverb(text: &str) -> Option<(Freq, &str)> {
    let (word, rest) = next_word(text)?;
    let freq = match word.to_ascii_lowercase().as_str() {
        "daily" => Freq::Daily,
        "weekly" => Freq::Weekly,
        "monthly" => Freq::Monthly,
        "yearly" | "annually" => Freq::Yearly,
        _ => return None,
    };
    Some((freq, rest))
}

/// `every month`, `every other month`, `every 3 months`.
fn every_unit(text: &str) -> Option<(Freq, u32, &str)> {
    let (interval, rest) = interval(after_word(text, "every")?);
    let (word, rest) = next_word(rest)?;
    let freq = match word.to_ascii_lowercase().as_str() {
        "day" | "days" => Freq::Daily,
        "week" | "weeks" => Freq::Weekly,
        "month" | "months" => Freq::Monthly,
        "year" | "years" => Freq::Yearly,
        _ => return None,
    };
    Some((freq, interval, rest))
}

/// `other` or a number; 1, and nothing taken, when there is neither.
fn interval(text: &str) -> (u32, &str) {
    let typed = next_word(text).and_then(|(word, rest)| {
        let interval: u32 = if word.eq_ignore_ascii_case("other") {
            2
        } else {
            word.parse().ok()?
        };
        (interval > 0).then_some((interval, rest))
    });
    typed.unwrap_or((1, text))
}

// ── on which days ───────────────────────────────────────────────────────

/// `monday`, `mon, wed and fri`, `weekday`, `weekend`.
fn weekdays(text: &str) -> Option<(Days, &str)> {
    let (mut days, mut rest) = named_weekdays(text)?;
    while let Some((more, after)) = more_weekdays(rest) {
        days.extend(more);
        rest = after;
    }
    days.sort_unstable();
    days.dedup();
    Some((Days::OfWeek(days), rest))
}

/// The next of a list, after a comma, an `and`, or both.
fn more_weekdays(text: &str) -> Option<(Vec<Weekday>, &str)> {
    let after_comma = text.strip_prefix(',');
    let after_and = after_word(after_comma.unwrap_or(text), "and");
    let (days, rest) = named_weekdays(after_and.or(after_comma)?)?;
    is_ended(rest).then_some((days, rest))
}

/// The days of the week one word names.
fn named_weekdays(text: &str) -> Option<(Vec<Weekday>, &str)> {
    let (word, rest) = next_word(text)?;
    let days: Vec<Weekday> = match word.to_ascii_lowercase().as_str() {
        "weekday" | "weekdays" => Weekday::ALL.into_iter().take(5).collect(),
        "weekend" | "weekends" => vec![Weekday::Saturday, Weekday::Sunday],
        _ => vec![Weekday::from_word(word)?],
    };
    Some((days, rest))
}

/// After `every`: a weekday of the month says enough (`first monday`), but a
/// number needs `of the month`, because "every 3rd take" is no day.
fn day_of_each_month(text: &str) -> Option<(Days, &str)> {
    let (days, rest) = day_of_month(text)?;
    let says_enough = matches!(days, Days::NthOfMonth(..)).then_some(rest);
    Some((days, after_of_the_month(rest).or(says_enough)?))
}

/// `1st`, `last day`, `first monday`, `last friday`.
fn day_of_month(text: &str) -> Option<(Days, &str)> {
    let (word, rest) = next_word(text)?;
    let nth = ordinal(word)?;
    let day = u8::try_from(nth).map_or(Days::LastOfMonth, Days::OfMonth);
    if let Some(after) = after_word(rest, "day") {
        return Some((day, after));
    }
    let weekday = next_word(rest).and_then(|(word, after)| Some((Weekday::from_word(word)?, after)));
    match weekday.filter(|_| nth <= 5) {
        Some((weekday, after)) => Some((Days::NthOfMonth(nth, weekday), after)),
        // "the last" alone does not say of what.
        None => (nth > 0).then_some((day, rest)),
    }
}

/// `december 24`, `dec 24th`, `24 december`, `24th of december`.
fn day_of_year(text: &str) -> Option<(Days, &str)> {
    let (first, rest) = next_word(text)?;
    let (month, day, rest) = match month_named(first) {
        Some(month) => {
            let (day, rest) = next_word(rest)?;
            (month, day_number(day)?, rest)
        }
        None => {
            let (name, rest) = next_word(past(rest, "of"))?;
            (month_named(name)?, day_number(first)?, rest)
        }
    };
    // 2000 was a leap year, so it has every day a year can have.
    (day <= month_length(2000, month)).then_some((Days::OfYear { month, day }, rest))
}

/// `first` or `1st`: which one it is, and -1 for the last.
fn ordinal(word: &str) -> Option<i8> {
    match word.to_ascii_lowercase().as_str() {
        "first" => Some(1),
        "second" => Some(2),
        "third" => Some(3),
        "fourth" => Some(4),
        "fifth" => Some(5),
        "last" => Some(-1),
        _ if digits(word).1.is_empty() => None,
        _ => i8::try_from(day_number(word)?).ok(),
    }
}

/// `24` or `24th`, as a day a month can have.
fn day_number(word: &str) -> Option<u8> {
    let (number, ending) = digits(word);
    let is_day = matches!(ending.to_ascii_lowercase().as_str(), "" | "st" | "nd" | "rd" | "th");
    number.parse().ok().filter(|day: &u8| is_day && (1..=31).contains(day))
}

/// The month a word names, in full or by its short name.
fn month_named(word: &str) -> Option<u8> {
    Some(match word.to_ascii_lowercase().as_str() {
        "january" | "jan" => 1,
        "february" | "feb" => 2,
        "march" | "mar" => 3,
        "april" | "apr" => 4,
        "may" => 5,
        "june" | "jun" => 6,
        "july" | "jul" => 7,
        "august" | "aug" => 8,
        "september" | "sep" | "sept" => 9,
        "october" | "oct" => 10,
        "november" | "nov" => 11,
        "december" | "dec" => 12,
        _ => return None,
    })
}

fn after_of_the_month(text: &str) -> Option<&str> {
    after_word(after_word(after_word(text, "of")?, "the")?, "month")
}

/// The text without `word`, when that is the next one.
fn past<'a>(text: &'a str, word: &str) -> &'a str {
    after_word(text, word).unwrap_or(text)
}

#[cfg(test)]
mod tests;
