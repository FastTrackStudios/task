//! Lengths of time as people type them, read from the start of a text:
//! `45min`, `1h30m`, `1.5 hours`, and after `for` also `an hour`.

use time::Duration;

use crate::words::{after_word, digits, is_ended, letters};

/// A length that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Length {
    pub(crate) length: Duration,
    /// `for` stands before it, so it can only be how long. Without it `45min`
    /// can as well describe something ("watch the 45min cut").
    pub(crate) after_for: bool,
    /// How many bytes of the text it took, `for` included.
    pub(crate) bytes: usize,
}

/// The length `text` starts with.
pub(crate) fn read(text: &str) -> Option<Length> {
    let after_for = after_word(text, "for").map(str::trim_start);
    let (length, rest) = match after_for {
        Some(rest) => hour_in_words(rest).or_else(|| in_numbers(rest))?,
        None => in_numbers(text)?,
    };
    is_ended(rest).then(|| Length {
        length,
        after_for: after_for.is_some(),
        bytes: text.len() - rest.len(),
    })
}

/// `an hour`, `half an hour`.
fn hour_in_words(text: &str) -> Option<(Duration, &str)> {
    let (length, text) = match after_word(text, "half") {
        Some(rest) => (Duration::minutes(30), rest),
        None => (Duration::hours(1), text),
    };
    Some((length, after_word(after_word(text, "an")?, "hour")?))
}

/// Hours, minutes, or hours and then minutes (`1h30m`, `1 hour 30 minutes`).
fn in_numbers(text: &str) -> Option<(Duration, &str)> {
    let (first, unit, rest) = amount(text)?;
    let minutes = amount(rest.trim_start()).filter(|(_, next, _)| unit == Unit::Hour && *next == Unit::Minute);
    let (length, rest) = match minutes {
        Some((minutes, _, rest)) => (first.plus(minutes), rest),
        None => (first, rest),
    };
    (length > Duration::ZERO).then_some((length, rest))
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

/// One number with its unit, `45 min` or `1.5h`, and what follows.
fn amount(text: &str) -> Option<(Duration, Unit, &str)> {
    let (whole, rest) = digits(text);
    let (fraction, rest) = match rest.strip_prefix('.').map(digits) {
        Some((fraction, rest)) if !fraction.is_empty() => (fraction, rest),
        _ => ("", rest),
    };
    let spaced = rest.trim_start();
    let (word, after) = letters(spaced);
    // `400 m` is a distance; as minutes people write `400m`.
    if word.eq_ignore_ascii_case("m") && spaced.len() < rest.len() {
        return None;
    }
    let unit = Unit::from_word(word)?;
    // Four digits hold every length a person plans, and never overflow.
    let whole: i64 = whole.parse().ok().filter(|_| whole.len() <= 4)?;
    let seconds = whole * unit.seconds() + share(fraction, unit)?;
    Some((Duration::seconds(seconds), unit, after))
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
