//! Lengths of time as people type them, read from the start of a text:
//! `45min`, `1h30m`, `1.5 hours`, and after `for` also `an hour and a half`.

use time::Duration;

use crate::words::{after_word, digits, is_ended, letters};

/// A length that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Length {
    pub(crate) length: Duration,
    /// `for` stands before it, so it can only be how long. Without it `45min`
    /// can as well describe something ("watch the 45min cut").
    pub(crate) after_for: bool,
    /// Its unit was a lone `m`, which is metres as well.
    pub(crate) is_lone_m: bool,
    /// How many bytes of the text it took, `for` included.
    pub(crate) bytes: usize,
}

impl Length {
    /// Whether its `m` can be minutes: `swim 400m` and `a 1.5m cable` are not.
    pub(crate) fn could_be_minutes(&self) -> bool {
        let minutes = self.length.as_seconds() / 60;
        let longest = if self.after_for { 240 } else { 90 };
        !self.is_lone_m || (self.length.as_seconds() % 300 == 0 && (5..=longest).contains(&minutes))
    }
}

/// The length `text` starts with. `an hour or two` is none.
pub(crate) fn read(text: &str) -> Option<Length> {
    let after_for = after_word(text, "for").map(str::trim_start);
    let (length, is_lone_m, rest) = match after_for {
        Some(rest) => hour_in_words(rest).or_else(|| in_numbers(rest))?,
        None => in_numbers(text)?,
    };
    (is_ended(rest) && after_word(rest, "or").is_none()).then(|| Length {
        length,
        after_for: after_for.is_some(),
        is_lone_m,
        bytes: text.len() - rest.len(),
    })
}

/// `an hour`, `an hour and a half`, `half an hour`.
fn hour_in_words(text: &str) -> Option<(Duration, bool, &str)> {
    let after_half = after_word(text, "half");
    let rest = after_word(after_word(after_half.unwrap_or(text), "an")?, "hour")?;
    let (length, rest) = match after_half {
        Some(_) => (Duration::minutes(30), rest),
        None => with_minutes(Duration::hours(1), rest),
    };
    Some((length, false, rest))
}

/// Hours, minutes, or hours and then minutes (`1h30m`, `1 hour 30 minutes`).
/// With them, whether all that said the unit was an `m`.
fn in_numbers(text: &str) -> Option<(Duration, bool, &str)> {
    let first = amount(text)?;
    let (length, rest) = match first.unit {
        Unit::Hour => with_minutes(first.length, first.rest),
        Unit::Minute => (first.length, first.rest),
    };
    (length > Duration::ZERO).then_some((length, first.is_lone_m, rest))
}

/// `hours` with the minutes said after them, and what follows.
fn with_minutes(hours: Duration, rest: &str) -> (Duration, &str) {
    minutes_after_hours(rest).map_or((hours, rest), |(minutes, rest)| (hours.plus(minutes), rest))
}

/// `30` right after the `h`, `and a half`, `30 minutes`, `and 30 minutes`.
fn minutes_after_hours(text: &str) -> Option<(Duration, &str)> {
    let (number, after) = digits(text);
    if number.len() == 2 && is_ended(after) {
        let minutes: i64 = number.parse().ok()?;
        return (minutes < 60).then_some((Duration::minutes(minutes), after));
    }
    let after_and = after_word(text, "and");
    let a_half = after_and.and_then(|rest| after_word(after_word(rest, "a")?, "half"));
    if let Some(rest) = a_half {
        return Some((Duration::minutes(30), rest));
    }
    let minutes = amount(after_and.unwrap_or(text).trim_start())?;
    (minutes.unit == Unit::Minute).then_some((minutes.length, minutes.rest))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Hour,
    Minute,
}

impl Unit {
    fn from_word(word: &str) -> Option<Unit> {
        match word.to_ascii_lowercase().as_str() {
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(Unit::Hour),
            "m" | "min" | "mins" | "minute" | "minutes" => Some(Unit::Minute),
            _ => None,
        }
    }

    fn seconds(self) -> i64 {
        match self {
            Unit::Hour => 3600,
            Unit::Minute => 60,
        }
    }
}

/// One number with its unit, `45 min` or `1.5h`.
struct Amount<'a> {
    length: Duration,
    unit: Unit,
    is_lone_m: bool,
    /// What follows it.
    rest: &'a str,
}

fn amount(text: &str) -> Option<Amount<'_>> {
    let (whole, rest) = digits(text);
    let (fraction, rest) = match rest.strip_prefix('.').map(digits) {
        Some((fraction, rest)) if !fraction.is_empty() => (fraction, rest),
        _ => ("", rest),
    };
    let spaced = rest.trim_start();
    let (word, after) = letters(spaced);
    let is_lone_m = word.eq_ignore_ascii_case("m");
    // `400 m` is a distance; as minutes people write `40m`.
    if is_lone_m && spaced.len() < rest.len() {
        return None;
    }
    let unit = Unit::from_word(word)?;
    // Four digits hold every length a person plans, and never overflow.
    let whole: i64 = whole.parse().ok().filter(|_| whole.len() <= 4)?;
    let seconds = whole * unit.seconds() + share(fraction, unit)?;
    Some(Amount {
        length: Duration::seconds(seconds),
        unit,
        is_lone_m,
        rest: after,
    })
}

/// The seconds a decimal fraction of a unit stands for: `5` is half of it,
/// `25` a quarter.
fn share(fraction: &str, unit: Unit) -> Option<i64> {
    let parts = match fraction.len() {
        0 => return Some(0),
        1 => 10,
        2 => 100,
        _ => return None,
    };
    Some(fraction.parse::<i64>().ok()? * unit.seconds() / parts)
}
