//! Repeats as people say them, read from the start of a text: `daily`,
//! `every 2 weeks`, `every other friday`, `every weekday`.
//!
//! ## Which anchor, and why it matters
//!
//! - **A phrase naming its days is `Scheduled`.** `every monday` means the
//!   calendar decides: a standup happens Monday whether or not you made last
//!   Monday's.
//! - **A bare interval is `Completion`.** `every 2 weeks` means two weeks
//!   after you did it. Anchoring a habit to the calendar generates a pile of
//!   overdue copies the first week you miss.

use alloc::{format, string::String, vec, vec::Vec};

use time::{Date, Rule, Weekday};
use todo::Anchor;

use crate::{
    Phrase, next_weekday,
    words::{after_word, is_ended, next_word},
};

/// The repeat `text` starts with, and how many bytes of it that took.
pub(crate) fn read(text: &str, today: Date) -> Option<(Phrase, usize)> {
    let (cadence, rest) = cadence(text)?;
    if !is_ended(rest) {
        return None;
    }
    let phrase = Phrase {
        rule: cadence.rule(),
        anchor: cadence.anchor(),
        first: cadence.first(today)?,
    };
    Some((phrase, text.len() - rest.len()))
}

/// How often, and on which days.
struct Cadence {
    /// As a rule writes it, `WEEKLY`.
    freq: &'static str,
    interval: u32,
    days: Days,
}

/// The days a repeat names.
enum Days {
    /// None: it counts from when it was done.
    Unnamed,
    /// `monday`, `weekday`.
    OfWeek(Vec<Weekday>),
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
        let freq = self.freq;
        match &self.days {
            Days::Unnamed => format!("FREQ={freq}"),
            Days::OfWeek(days) => {
                let codes: Vec<&str> = days.iter().map(|day| day.code()).collect();
                format!("FREQ={freq};BYDAY={}", codes.join(","))
            }
        }
    }

    fn anchor(&self) -> Anchor {
        match self.days {
            Days::Unnamed => Anchor::Completion,
            Days::OfWeek(_) => Anchor::Scheduled,
        }
    }

    /// The first day it lands on. `every other friday` starts on the next
    /// Friday, not in two weeks: the interval counts from the first one.
    fn first(&self, today: Date) -> Option<Date> {
        match &self.days {
            Days::Unnamed => Some(today),
            Days::OfWeek(days) if days.len() == 1 => days.first().map(|day| next_weekday(today, *day)),
            Days::OfWeek(_) => Rule::parse(&self.rule_without_interval())
                .ok()?
                .next_after(today, today.plus_days(-1)?),
        }
    }
}

/// `daily`, or `every` with a unit or the days of the week.
fn cadence(text: &str) -> Option<(Cadence, &str)> {
    if let Some((freq, rest)) = adverb(text) {
        let cadence = Cadence {
            freq,
            interval: 1,
            days: Days::Unnamed,
        };
        return Some((cadence, rest));
    }
    let (interval, rest) = interval(after_word(text, "every")?);
    let (word, rest) = next_word(rest)?;
    let (freq, days) = match weekdays(word) {
        Some(days) => ("WEEKLY", Days::OfWeek(days)),
        None => (unit(word)?, Days::Unnamed),
    };
    Some((Cadence { freq, interval, days }, rest))
}

fn adverb(text: &str) -> Option<(&'static str, &str)> {
    let (word, rest) = next_word(text)?;
    let freq = match word.to_ascii_lowercase().as_str() {
        "daily" => "DAILY",
        "weekly" => "WEEKLY",
        "monthly" => "MONTHLY",
        "yearly" | "annually" => "YEARLY",
        _ => return None,
    };
    Some((freq, rest))
}

/// `other` or a number; 1, and nothing taken, when there is neither.
fn interval(text: &str) -> (u32, &str) {
    let typed = next_word(text).and_then(|(word, rest)| {
        let interval = if word.eq_ignore_ascii_case("other") {
            2
        } else {
            word.parse().ok()?
        };
        (interval > 0).then_some((interval, rest))
    });
    typed.unwrap_or((1, text))
}

fn unit(word: &str) -> Option<&'static str> {
    match word.to_ascii_lowercase().as_str() {
        "day" | "days" => Some("DAILY"),
        "week" | "weeks" => Some("WEEKLY"),
        "month" | "months" => Some("MONTHLY"),
        "year" | "years" => Some("YEARLY"),
        _ => None,
    }
}

/// The days of the week one word names.
fn weekdays(word: &str) -> Option<Vec<Weekday>> {
    if word.eq_ignore_ascii_case("weekday") || word.eq_ignore_ascii_case("weekdays") {
        return Some(Weekday::ALL.into_iter().take(5).collect());
    }
    Weekday::from_word(word).map(|day| vec![day])
}
