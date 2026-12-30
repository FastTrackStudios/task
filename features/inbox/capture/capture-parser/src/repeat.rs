//! Repeats as people say them, read from the start of a text.
//!
//! | Said | Rule |
//! |---|---|
//! | `daily`, `every 2 weeks`, `every other month` | the unit, with its interval |
//! | `every monday`, `each mon wed fri`, `every monday to friday`, `every weekday`, `every weekend` | `WEEKLY` on those days |
//! | `every morning`, `each night` | `DAILY`, in that part of the day |
//! | `monthly on the 15th`, `monthly on the 1st and 15th`, `every 3 months on the last day`, `every 1st of the month`, `on the 1st of every month` | `MONTHLY` on that day |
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
    Phrase,
    clock::Part,
    next_weekday,
    words::{after_word, digits, is_ended, next_word},
};

/// A repeat that was read.
pub(crate) struct Found {
    pub(crate) phrase: Phrase,
    /// `every morning` says when in the day as well.
    pub(crate) part: Option<Part>,
    /// It is a single word, `daily` or `monthly`, which can as well describe
    /// something: "the monthly report".
    pub(crate) is_adverb: bool,
    /// How many bytes of the text it took.
    pub(crate) bytes: usize,
}

/// The repeat `text` starts with.
pub(crate) fn read(text: &str, today: Date) -> Option<Found> {
    let (cadence, rest) = unit_first(text)
        .or_else(|| days_first(text))
        .or_else(|| month_last(text))
        .filter(|(cadence, rest)| is_ended(rest) && cadence.days.fit_one_rule())?;
    let phrase = Phrase {
        rule: cadence.rule(),
        anchor: cadence.anchor(),
        first: cadence.first(today)?,
    };
    Some(Found {
        phrase,
        part: cadence.part,
        is_adverb: adverb(text).is_some() && matches!(cadence.days, Days::Unnamed),
        bytes: text.len() - rest.len(),
    })
}

/// How often, and on which days.
struct Cadence {
    freq: Freq,
    interval: u32,
    days: Days,
    part: Option<Part>,
}

/// The days a repeat names.
enum Days {
    /// None: it counts from when it was done.
    Unnamed,
    /// `monday`, `mon, wed and fri`, `weekday`.
    OfWeek(Vec<Weekday>),
    /// `the 1st and 15th`, in order; -1 is the last day, and comes last.
    OfMonth(Vec<i8>),
    /// `the first monday`, `the 1st and 3rd friday`; the last one is -1.
    NthOfMonth(Vec<i8>, Weekday),
    /// `december 24`.
    OfYear { month: u8, day: i8 },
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
            Days::OfWeek(_) | Days::OfMonth(_) | Days::NthOfMonth(..) | Days::OfYear { .. } => Anchor::Scheduled,
        }
    }

    /// The first day it lands on: the next one it names, whatever the interval.
    /// `every other friday` starts this Friday, and the interval counts from
    /// there. A single weekday is never today, as [`next_weekday`] has it.
    fn first(&self, today: Date) -> Option<Date> {
        match &self.days {
            Days::Unnamed => Some(today),
            Days::OfWeek(days) if days.len() == 1 => days.first().map(|day| next_weekday(today, *day)),
            Days::OfWeek(_) | Days::OfMonth(_) | Days::NthOfMonth(..) | Days::OfYear { .. } => Rule::parse(&self.rule_without_interval())
                .ok()?
                .next_after(today, today.plus_days(-1)?),
        }
    }
}

impl Days {
    /// Whether one rule can say them: of the days some months lack, only one.
    fn fit_one_rule(&self) -> bool {
        match self {
            Days::OfMonth(days) => days.iter().filter(|day| !(1..=28).contains(*day)).count() <= 1,
            Days::Unnamed | Days::OfWeek(_) | Days::NthOfMonth(..) | Days::OfYear { .. } => true,
        }
    }

    /// The parts of a rule that name them, each with its `;`.
    fn parts(&self) -> String {
        match self {
            Days::Unnamed => String::new(),
            Days::OfWeek(days) => {
                let codes: Vec<&str> = days.iter().map(|day| day.code()).collect();
                format!(";BYDAY={}", codes.join(","))
            }
            Days::OfMonth(days) => days_or_the_last(days),
            Days::NthOfMonth(nths, weekday) => {
                let days: Vec<String> = nths.iter().map(|nth| format!("{nth}{}", weekday.code())).collect();
                format!(";BYDAY={}", days.join(","))
            }
            Days::OfYear { month: 2, day } => format!(";BYMONTH=2{}", days_or_the_last(&[*day])),
            Days::OfYear { month, day } => format!(";BYMONTH={month};BYMONTHDAY={day}"),
        }
    }
}

/// `days` of the month, the one some months lack as the last they have: of the
/// days from the 28th up to it, the last there is.
fn days_or_the_last(days: &[i8]) -> String {
    let listed = |days: &[i8]| days.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
    let Some(late) = days.iter().copied().find(|day| *day > 28) else {
        return format!(";BYMONTHDAY={}", listed(days));
    };
    let mut early: Vec<i8> = days.iter().copied().filter(|day| (1..28).contains(day)).collect();
    // A 28th that was asked for is in every month, before the last.
    let kept = early.len() + usize::from(days.contains(&28));
    early.extend(28..=late);
    let positions: Vec<String> = (1..=kept).map(|at| at.to_string()).chain(["-1".to_string()]).collect();
    format!(";BYMONTHDAY={};BYSETPOS={}", listed(&early), positions.join(","))
}

// ── the ways to say one ─────────────────────────────────────────────────

/// `monthly` or `every 3 months`, perhaps with its days: `on the 1st`.
fn unit_first(text: &str) -> Option<(Cadence, &str)> {
    let (unit, rest) = match adverb(text) {
        Some((freq, rest)) => (
            Unit {
                freq,
                interval: 1,
                part: None,
            },
            rest,
        ),
        None => every_unit(text)?,
    };
    let Unit { freq, interval, part } = unit;
    let (days, rest) = after_word(rest, "on")
        .and_then(|rest| days_within(freq, rest))
        .filter(|(_, rest)| is_ended(rest))
        .unwrap_or((Days::Unnamed, rest));
    Some((
        Cadence {
            freq,
            interval,
            days,
            part,
        },
        rest,
    ))
}

/// `every monday and thursday`, `every first monday`, `every 1st of the
/// month`, `every december 24th`.
fn days_first(text: &str) -> Option<(Cadence, &str)> {
    let text = after_every(text)?;
    let (interval, rest) = interval(text);
    let part = None;
    if let Some((days, rest)) = weekdays(rest) {
        let freq = Freq::Weekly;
        return Some((
            Cadence {
                freq,
                interval,
                days,
                part,
            },
            rest,
        ));
    }
    let (freq, (days, rest)) = match day_of_each_month(text) {
        Some(found) => (Freq::Monthly, found),
        None => (Freq::Yearly, day_of_year(text)?),
    };
    let interval = 1;
    Some((
        Cadence {
            freq,
            interval,
            days,
            part,
        },
        rest,
    ))
}

/// `on the 1st of every month`.
fn month_last(text: &str) -> Option<(Cadence, &str)> {
    let (days, rest) = days_of_month(past(past(text, "on"), "the"))?;
    let (Unit { freq, interval, part }, rest) = every_unit(past(rest, "of"))?;
    (freq == Freq::Monthly).then_some((
        Cadence {
            freq,
            interval,
            days,
            part,
        },
        rest,
    ))
}

/// The days `on` can name in one such unit.
fn days_within(freq: Freq, text: &str) -> Option<(Days, &str)> {
    match freq {
        Freq::Daily => None,
        Freq::Weekly => weekdays(text),
        Freq::Monthly => {
            let (days, rest) = days_of_month(past(text, "the"))?;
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

/// What follows `every` or `each`.
fn after_every(text: &str) -> Option<&str> {
    after_word(text, "every").or_else(|| after_word(text, "each"))
}

/// How often, with no day named.
struct Unit {
    freq: Freq,
    interval: u32,
    part: Option<Part>,
}

/// `every month`, `every other month`, `every 3 months`, `every morning`.
fn every_unit(text: &str) -> Option<(Unit, &str)> {
    let (interval, rest) = interval(after_every(text)?);
    let (word, rest) = next_word(rest)?;
    let part = Part::from_word(word);
    let freq = match word.to_ascii_lowercase().as_str() {
        "day" | "days" => Freq::Daily,
        "week" | "weeks" => Freq::Weekly,
        "month" | "months" => Freq::Monthly,
        "year" | "years" => Freq::Yearly,
        // "every 3 nights" is no part of a day.
        _ if part.is_some() && interval == 1 => Freq::Daily,
        _ => return None,
    };
    Some((Unit { freq, interval, part }, rest))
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

/// `monday`, `mon, wed and fri`, `mon wed fri`, `monday to friday`, `weekday`,
/// `weekend`.
fn weekdays(text: &str) -> Option<(Days, &str)> {
    let (mut days, mut rest) = named_weekdays(text)?;
    if let [first] = days[..]
        && let Some((week, after)) = up_to_weekday(first, rest)
    {
        (days, rest) = (week, after);
    }
    while let Some((more, after)) = more_weekdays(rest) {
        days.extend(more);
        rest = after;
    }
    days.sort_unstable();
    days.dedup();
    Some((Days::OfWeek(days), rest))
}

/// Every day from `first` to the one said after `to` or a dash.
fn up_to_weekday(first: Weekday, text: &str) -> Option<(Vec<Weekday>, &str)> {
    let dash = text.trim_start().strip_prefix(['-', '–']);
    let rest = dash.or_else(|| after_word(text, "to")).or_else(|| after_word(text, "through"))?;
    let (word, rest) = next_word(rest)?;
    let last = Weekday::from_word(word).filter(|_| is_ended(rest))?;
    let from_first = Weekday::ALL.into_iter().cycle().skip_while(|day| *day != first);
    // All seven when both ends are the same day.
    let mut days: Vec<Weekday> = from_first.take(7).collect();
    let length = days.iter().position(|day| *day == last).filter(|at| *at > 0).unwrap_or(6);
    days.truncate(length + 1);
    Some((days, rest))
}

/// The next of a list, after a comma, an `and`, a `&`, or just a space.
fn more_weekdays(text: &str) -> Option<(Vec<Weekday>, &str)> {
    let (days, rest) = named_weekdays(after_joiner(text))?;
    let goes_on = rest.trim_start().starts_with(['&', '+', '/']);
    (is_ended(rest) || goes_on).then_some((days, rest))
}

/// The text without the comma, the `and` or the sign that joins a list there.
fn after_joiner(text: &str) -> &str {
    let text = text.strip_prefix(',').unwrap_or(text);
    let sign = text.trim_start().strip_prefix(['&', '+', '/']);
    after_word(text, "and").or(sign).unwrap_or(text)
}

/// The days of the week one word names. `mondays` is as good as `monday`.
fn named_weekdays(text: &str) -> Option<(Vec<Weekday>, &str)> {
    let (word, rest) = next_word(text)?;
    let days: Vec<Weekday> = match word.to_ascii_lowercase().as_str() {
        "weekday" | "weekdays" => Weekday::ALL.into_iter().take(5).collect(),
        "weekend" | "weekends" => vec![Weekday::Saturday, Weekday::Sunday],
        _ => vec![Weekday::from_word(word).or_else(|| plural_weekday(word))?],
    };
    Some((days, rest))
}

/// The day `mondays` names.
pub(crate) fn plural_weekday(word: &str) -> Option<Weekday> {
    let day = word.strip_suffix(['s', 'S'])?;
    Weekday::from_word(day).filter(|_| day.len() >= "monday".len())
}

/// After `every`: a weekday of the month says enough (`first monday`), but a
/// number needs `of the month`, because "every 3rd take" is no day.
fn day_of_each_month(text: &str) -> Option<(Days, &str)> {
    let (days, rest) = days_of_month(text)?;
    let says_enough = matches!(days, Days::NthOfMonth(..)).then_some(rest);
    Some((days, after_of_the_month(rest).or(says_enough)?))
}

/// `1st`, `1st and 15th`, `last day`, `first monday`, `last friday`.
fn days_of_month(text: &str) -> Option<(Days, &str)> {
    let (word, mut rest) = next_word(text)?;
    let mut nths = vec![ordinal(word)?];
    while let Some((nth, after)) = more_ordinals(rest) {
        nths.push(nth);
        rest = after;
    }
    // The last comes after every other.
    nths.sort_unstable_by_key(|nth| (*nth < 0, *nth));
    nths.dedup();
    let after_day = after_word(rest, "day").or_else(|| after_word(rest, "days").filter(|_| nths.len() > 1));
    if let Some(after) = after_day {
        return Some((Days::OfMonth(nths), after));
    }
    let weekday = next_word(rest).and_then(|(word, after)| Some((Weekday::from_word(word)?, after)));
    match weekday {
        Some((weekday, after)) if nths.iter().all(|nth| *nth <= 5) => Some((Days::NthOfMonth(nths, weekday), after)),
        // "the last" alone does not say of what.
        _ => nths.iter().all(|nth| *nth > 0).then_some((Days::OfMonth(nths), rest)),
    }
}

/// The next of a list of them, after a comma, an `and` or a `&`.
fn more_ordinals(text: &str) -> Option<(i8, &str)> {
    let joined = after_joiner(text);
    let (word, rest) = next_word(past(joined, "the"))?;
    let nth = ordinal(word).filter(|_| joined.len() < text.len())?;
    Some((nth, rest))
}

/// `december 24`, `dec 24th`, `24 december`, `24th of december`, every year.
fn day_of_year(text: &str) -> Option<(Days, &str)> {
    let (MonthDay { month, day, .. }, rest) = month_and_day(text)?;
    Some((
        Days::OfYear {
            month,
            day: i8::try_from(day).ok()?,
        },
        rest,
    ))
}

/// A day of a month, by the month's name.
pub(crate) struct MonthDay {
    pub(crate) month: u8,
    pub(crate) day: u8,
    /// The words can be nothing else. `may 5` and `march 3` can.
    pub(crate) is_sure: bool,
}

pub(crate) fn month_and_day(text: &str) -> Option<(MonthDay, &str)> {
    let (first, rest) = next_word(text)?;
    let (name, number, rest) = match month_named(first) {
        Some(_) => {
            let (number, rest) = next_word(rest)?;
            (first, number, rest)
        }
        None => {
            let (name, rest) = next_word(past(rest, "of"))?;
            (name, first, rest)
        }
    };
    let (month, day) = (month_named(name)?, day_number(number)?);
    let is_a_word = ["jan", "mar", "march", "april", "may", "june", "august"]
        .iter()
        .any(|word| name.eq_ignore_ascii_case(word));
    let is_sure = has_ending(number) || !is_a_word;
    // 2000 was a leap year, so it has every day a year can have.
    (day <= month_length(2000, month)).then_some((MonthDay { month, day, is_sure }, rest))
}

/// Whether a number is written as a place in a row: `15th`.
pub(crate) fn has_ending(number: &str) -> bool {
    !digits(number).1.is_empty()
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
pub(crate) fn day_number(word: &str) -> Option<u8> {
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
pub(crate) fn past<'a>(text: &'a str, word: &str) -> &'a str {
    after_word(text, word).unwrap_or(text)
}

#[cfg(test)]
mod tests;
