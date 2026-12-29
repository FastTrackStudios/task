//! Clock times and from-to ranges as people type them, read from the start of
//! a text: `3pm`, `3.30 p.m.`, `15:00`, `noon`, `3-4pm`, `10pm to 1am`.
//!
//! A number is a clock only with a **clock sign**, a colon or am/pm, on it or,
//! in a range, on either end: `3-4 lamps` is a number of lamps. The one
//! exception is `at 3`, which the caller asks for ([`bare_hour`]) because only
//! it knows the word before.
//!
//! An hour typed without am or pm can be either half of the day. What settles
//! it, the first that applies:
//!
//! 1. **The other end of a range**: the reading that makes the range shortest.
//!    `3-4pm` starts in the afternoon and `11-1pm` in the morning.
//! 2. **A part of the day beside it**: `tonight at 8` is 20:00.
//! 3. **How it is said.** As a bare hour, or after a word that introduces it
//!    (`at 3`, `by 3:30`), 1 to 6 is the afternoon. With minutes and no such
//!    word (`9:05`, `5:45`) it is what a 24-hour clock shows.
//!
//! `03:30`, with its zero, is always the 24-hour clock.

use time::{Duration, TimeOfDay};

use crate::words::{after_word, digits, is_ended, letters};

/// One turn of a 12-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Half {
    Morning,
    Afternoon,
}

impl Half {
    pub(crate) fn of(time: TimeOfDay) -> Half {
        if time.hour() < 12 { Half::Morning } else { Half::Afternoon }
    }
}

/// What stands around a clock, for an hour typed without am or pm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    /// Nothing that says more.
    Alone,
    /// A word introduces it: `at`, `by`, `from`.
    Introduced,
    /// The words name a part of the day in this half: `tonight`.
    Beside(Half),
}

/// A clock time that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Clock {
    pub(crate) time: TimeOfDay,
    /// `midnight`: 00:00 at the end of the day it is named with.
    pub(crate) ends_day: bool,
    /// How long it lasts, when a from-to range was typed.
    pub(crate) length: Option<Duration>,
    /// How many bytes of the text it took.
    pub(crate) bytes: usize,
}

/// The time or range `text` starts with.
pub(crate) fn read(text: &str, setting: Setting) -> Option<Clock> {
    range(text, setting).or_else(|| single(text, setting))
}

/// An hour with nothing that says it is one, `3` or `15`: a time only after
/// `at`.
pub(crate) fn bare_hour(text: &str, setting: Setting) -> Option<Clock> {
    let (typed, rest) = typed_clock(text)?;
    if typed.has_sign || typed.minute.is_some() || !is_ended(rest) {
        return None;
    }
    Some(Clock {
        time: typed.settled(setting)?,
        ends_day: false,
        length: None,
        bytes: text.len() - rest.len(),
    })
}

/// When a part of a day starts, by its name.
pub(crate) fn part_of_day(word: &str) -> Option<TimeOfDay> {
    let hour = match word.to_ascii_lowercase().as_str() {
        "morning" => 9,
        "afternoon" => 14,
        "evening" => 19,
        "night" => 20,
        _ => return None,
    };
    TimeOfDay::new(hour, 0, 0)
}

fn single(text: &str, setting: Setting) -> Option<Clock> {
    let (typed, rest) = typed_clock(text)?;
    if !typed.has_sign || !is_ended(rest) {
        return None;
    }
    Some(Clock {
        time: typed.settled(setting)?,
        ends_day: typed.ends_day,
        length: None,
        bytes: text.len() - rest.len(),
    })
}

fn range(text: &str, setting: Setting) -> Option<Clock> {
    let (start, rest) = typed_clock(text)?;
    let (end, rest) = typed_clock(after_separator(rest)?)?;
    if !(start.has_sign || end.has_sign) || !is_ended(rest) {
        return None;
    }
    let (time, length) = span(start, end, setting)?;
    Some(Clock {
        time,
        ends_day: start.ends_day,
        length: Some(length),
        bytes: text.len() - rest.len(),
    })
}

/// What follows the dash or the `to` between the two ends of a range.
fn after_separator(text: &str) -> Option<&str> {
    let next = text.trim_start();
    next.strip_prefix(['-', '–'])
        .or_else(|| ["to", "until", "till"].iter().find_map(|word| after_word(next, word)))
        .map(str::trim_start)
}

/// When a range starts and how long it is, counting forward over midnight.
fn span(start: Typed, end: Typed, setting: Setting) -> Option<(TimeOfDay, Duration)> {
    if start.is_open() && end.half.is_some() {
        let end = end.settled(setting)?;
        return shortest(start.readings().map(|start| (start, forward(start, end))));
    }
    let start = start.settled(setting)?;
    shortest(end.readings().map(|end| (start, forward(start, end))))
}

fn shortest(spans: impl Iterator<Item = (TimeOfDay, Duration)>) -> Option<(TimeOfDay, Duration)> {
    spans
        .filter(|(_, length)| *length > Duration::ZERO)
        .min_by_key(|(_, length)| *length)
}

/// From `start` to the next time the clock shows `end`.
fn forward(start: TimeOfDay, end: TimeOfDay) -> Duration {
    let seconds = i64::from(end.seconds_since_midnight()) - i64::from(start.seconds_since_midnight());
    Duration::seconds(seconds.rem_euclid(86_400))
}

/// A clock as it was typed, before its half of the day is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Typed {
    hour: u8,
    minute: Option<u8>,
    /// From am or pm.
    half: Option<Half>,
    /// A colon, am/pm, or a word for the time: more than a number.
    has_sign: bool,
    /// `03`, as only a 24-hour clock is written.
    has_zero: bool,
    /// `midnight`.
    ends_day: bool,
}

impl Typed {
    /// Whether the hour can be either half of the day.
    fn is_open(self) -> bool {
        self.half.is_none() && !self.has_zero && (1..=12).contains(&self.hour)
    }

    /// The hour on a 24-hour clock, reading one without am or pm as it stands.
    fn written_hour(self) -> u8 {
        match self.half {
            Some(Half::Morning) => self.hour % 12,
            Some(Half::Afternoon) => self.hour % 12 + 12,
            None => self.hour,
        }
    }

    /// The one time it means, by rules 2 and 3 of the module's docs.
    fn settled(self, setting: Setting) -> Option<TimeOfDay> {
        let written = self.written_hour();
        let is_later = self.is_open()
            && match setting {
                Setting::Alone => self.minute.is_none() && written <= 6,
                Setting::Introduced => written <= 6,
                Setting::Beside(half) => half == Half::Afternoon && written < 12,
            };
        self.at_hour(if is_later { written + 12 } else { written })
    }

    /// Every time it could mean: one, or two when the hour is open.
    fn readings(self) -> impl Iterator<Item = TimeOfDay> {
        let written = self.written_hour();
        let other = self.is_open().then_some((written + 12) % 24);
        [Some(written), other]
            .into_iter()
            .flatten()
            .filter_map(move |hour| self.at_hour(hour))
    }

    fn at_hour(self, hour: u8) -> Option<TimeOfDay> {
        TimeOfDay::new(hour, self.minute.unwrap_or(0), 0)
    }
}

/// The clock `text` starts with, and what follows. None for one no clock
/// shows (`25:00`, `13pm`).
fn typed_clock(text: &str) -> Option<(Typed, &str)> {
    if let Some(found) = named_clock(text) {
        return Some(found);
    }
    let (number, rest) = digits(text);
    let hour: u8 = number.parse().ok().filter(|_| number.len() <= 2)?;
    let (minute, has_colon, rest) = match typed_minutes(rest) {
        Some((minute, has_colon, rest)) => (Some(minute), has_colon, rest),
        None => (None, false, rest),
    };
    let (half, rest) = match typed_half(rest) {
        Some((half, rest)) => (Some(half), rest),
        None => (None, rest),
    };
    let hours = if half.is_some() { 1..=12 } else { 0..=23 };
    let typed = Typed {
        hour,
        minute,
        half,
        has_sign: has_colon || half.is_some(),
        has_zero: number.len() == 2 && number.starts_with('0'),
        ends_day: false,
    };
    hours.contains(&hour).then_some((typed, rest))
}

/// `noon`, `midday`, `midnight`.
fn named_clock(text: &str) -> Option<(Typed, &str)> {
    let (word, rest) = letters(text);
    let (half, ends_day) = match word.to_ascii_lowercase().as_str() {
        "noon" | "midday" => (Half::Afternoon, false),
        "midnight" => (Half::Morning, true),
        _ => return None,
    };
    let typed = Typed {
        hour: 12,
        minute: None,
        half: Some(half),
        has_sign: true,
        has_zero: false,
        ends_day,
    };
    Some((typed, rest))
}

/// `:30` or `.30`, whether it was a colon, and what follows. Always two
/// digits: `16:9` is a ratio.
fn typed_minutes(text: &str) -> Option<(u8, bool, &str)> {
    let (has_colon, rest) = match text.strip_prefix(':') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('.')?),
    };
    let (number, rest) = digits(rest);
    let minute: u8 = number.parse().ok().filter(|minute: &u8| *minute < 60)?;
    (number.len() == 2).then_some((minute, has_colon, rest))
}

/// `am`, `PM`, `p.m.`, with or without a space before it, and what follows. A
/// last dot belongs to it only when it is written with dots.
fn typed_half(text: &str) -> Option<(Half, &str)> {
    let mut characters = text.trim_start().chars();
    let half = match characters.next()? {
        'a' | 'A' => Half::Morning,
        'p' | 'P' => Half::Afternoon,
        _ => return None,
    };
    let rest = characters.as_str();
    let dotted = rest.strip_prefix('.');
    let rest = dotted.unwrap_or(rest).strip_prefix(['m', 'M'])?;
    let rest = match dotted {
        Some(_) => rest.strip_prefix('.').unwrap_or(rest),
        None => rest,
    };
    // `3 amps` is no time.
    (!rest.starts_with(char::is_alphanumeric)).then_some((half, rest))
}

#[cfg(test)]
mod tests;
