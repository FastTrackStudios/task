//! Clock times and from-to ranges as people type them, read from the start of
//! a text: `3pm`, `3.30 p.m.`, `15:00`, `noon`, `3-4pm`, `10pm to 1am`.
//!
//! A number is a clock only with a **clock sign**, a colon, am/pm or
//! `o'clock`, on it or, in a range, on either end: `3-4 lamps` is a number of
//! lamps. The exceptions are `at 3`, `at 9 to 5` and `tonight 7-9`, which the
//! caller asks for ([`bare`]) because only it knows the words around.
//!
//! An hour typed without am or pm can be either half of the day. What settles
//! it, the first that applies:
//!
//! 1. **The other end of a range**: the reading that makes the range shortest.
//!    `3-4pm` starts in the afternoon and `11-1pm` in the morning. An end only
//!    a 24-hour clock shows (`6-14:00`) says the start is on one too.
//! 2. **A part of the day beside it**: `tonight at 8` is 20:00, and `tonight
//!    at 1` the night's one o'clock, on the day after.
//! 3. **How it is said.** As a bare hour, or after a word that introduces it
//!    (`at 3`, `by 3:30`), 1 to 6 is the afternoon. With minutes and no such
//!    word (`9:05`, `5:45`) it is what a 24-hour clock shows.
//!
//! `03:30`, with its zero, is always the 24-hour clock.

use time::{Duration, TimeOfDay};

use crate::words::{after_word, digits, is_ended, letters};

/// One turn of a 12-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Half {
    Morning,
    Afternoon,
}

/// A part of a day people name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Morning,
    Afternoon,
    Evening,
    Night,
}

/// Until when a clock beside `night` is the night's: `tonight at 1`.
const NIGHT_ENDS: u8 = 5;

impl Part {
    pub(crate) fn from_word(word: &str) -> Option<Part> {
        match word.to_ascii_lowercase().as_str() {
            "morning" => Some(Part::Morning),
            "afternoon" => Some(Part::Afternoon),
            "evening" => Some(Part::Evening),
            "night" => Some(Part::Night),
            _ => None,
        }
    }

    /// When it is, if no clock says so.
    pub(crate) fn start(self) -> TimeOfDay {
        let hour = match self {
            Part::Morning => 9,
            Part::Afternoon => 14,
            Part::Evening => 19,
            Part::Night => 20,
        };
        TimeOfDay::new(hour, 0, 0).unwrap_or(TimeOfDay::MIDNIGHT)
    }

    /// The first hour an hour typed beside it can mean.
    fn earliest(self) -> u8 {
        match self {
            Part::Morning => 1,
            Part::Afternoon => 12,
            Part::Evening => 13,
            Part::Night => 17,
        }
    }

    /// Whether it goes on past midnight.
    fn is_late(self) -> bool {
        matches!(self, Part::Evening | Part::Night)
    }
}

/// What stands around a clock, for an hour typed without am or pm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    /// Nothing that says more.
    Alone,
    /// A word introduces it: `at`, `by`, `from`.
    Introduced,
    /// The words name a part of the day: `tonight`.
    Beside(Part),
}

impl Setting {
    /// Whether `time` said here is after the midnight that ends the day.
    fn is_past_midnight(self, time: TimeOfDay) -> bool {
        matches!(self, Setting::Beside(part) if part.is_late()) && time.hour() < NIGHT_ENDS
    }
}

/// A clock time that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Clock {
    pub(crate) time: TimeOfDay,
    /// `midnight`, `tonight at 1`: after the end of the day it is named with.
    pub(crate) ends_day: bool,
    /// How it was typed.
    pub(crate) form: Form,
    /// The words leave open which half of the day it is in.
    pub(crate) is_open: bool,
    /// How long it lasts, when a from-to range was typed.
    pub(crate) length: Option<Duration>,
    /// How many bytes of the text it took.
    pub(crate) bytes: usize,
}

/// How a clock was typed, where that says whether it is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// `noon`, `midnight`: a word that can be part of a name.
    Named,
    /// `3:16`: two numbers that can be a verse, a length or a place in a song.
    Pair,
    /// Anything else.
    Plain,
}

/// The time or range `text` starts with.
pub(crate) fn read(text: &str, setting: Setting) -> Option<Clock> {
    range(text, setting, Needs::Sign).or_else(|| single(text, setting, Needs::Sign))
}

/// A range said with `and`, which only `between` introduces.
pub(crate) fn between(text: &str, setting: Setting) -> Option<Clock> {
    range(text, setting, Needs::SignAndAnd)
}

/// An hour or a range with nothing that says it is one, `3`, `15` or `7-9`: a
/// time only after `at` or a part of the day.
pub(crate) fn bare(text: &str, setting: Setting) -> Option<Clock> {
    range(text, setting, Needs::Nothing).or_else(|| single(text, setting, Needs::Nothing))
}

/// Whether `word` is the last of a clock: `4`, `9:30`, `7-9`, `pm`, `o'clock`.
pub(crate) fn is_last_word(word: &str) -> bool {
    let word = word.rsplit(['-', '–']).next().unwrap_or(word);
    typed_half(word).is_some_and(|(_, rest)| rest.is_empty())
        || o_clock(word).is_some_and(str::is_empty)
        || typed_clock(word).is_some_and(|(_, rest)| rest.is_empty())
}

/// What has to be there for numbers to be a clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    Sign,
    /// A sign, and `and` is as good as `to`.
    SignAndAnd,
    Nothing,
}

fn single(text: &str, setting: Setting, needs: Needs) -> Option<Clock> {
    let (typed, rest) = typed_clock(text)?;
    let is_bare = !typed.has_sign && typed.minute.is_none();
    if !(typed.has_sign || (needs == Needs::Nothing && is_bare)) || !is_ended(rest) {
        return None;
    }
    let time = typed.settled(setting)?;
    Some(Clock {
        time,
        ends_day: typed.ends_day || setting.is_past_midnight(time),
        form: typed.form(),
        is_open: typed.is_open(),
        length: None,
        bytes: text.len() - rest.len(),
    })
}

fn range(text: &str, setting: Setting, needs: Needs) -> Option<Clock> {
    let (start, rest) = typed_clock(text)?;
    let (end, rest) = typed_clock(after_separator(rest, needs == Needs::SignAndAnd)?)?;
    let has_sign = start.has_sign || end.has_sign;
    // `3.30-4`: a number with a fraction is no hour.
    let is_bare = start.minute.is_none() && end.minute.is_none();
    if !(has_sign || (needs == Needs::Nothing && is_bare)) || !is_ended(rest) {
        return None;
    }
    let (time, length) = span(start, end, setting)?;
    Some(Clock {
        time,
        ends_day: start.ends_day || setting.is_past_midnight(time),
        form: if start.form() == Form::Pair { Form::Pair } else { Form::Plain },
        is_open: false,
        length: Some(length),
        bytes: text.len() - rest.len(),
    })
}

/// What follows the dash or the `to` between the two ends of a range.
fn after_separator(text: &str, takes_and: bool) -> Option<&str> {
    let next = text.trim_start();
    next.strip_prefix(['-', '–'])
        .or_else(|| ["to", "until", "till"].iter().find_map(|word| after_word(next, word)))
        .or_else(|| after_word(next, "and").filter(|_| takes_and))
        .map(str::trim_start)
}

/// When a range starts and how long it is, counting forward over midnight.
fn span(start: Typed, end: Typed, setting: Setting) -> Option<(TimeOfDay, Duration)> {
    if start.is_open() && !end.is_open() {
        let is_on_24_hours = end.half.is_none() && end.hour > 12 && !matches!(setting, Setting::Beside(_));
        let end = end.settled(setting)?;
        if is_on_24_hours {
            let start = start.at_hour(start.hour)?;
            return Some((start, forward(start, end)));
        }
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
    /// `noon`, `midnight`.
    is_named: bool,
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

    fn form(self) -> Form {
        if self.is_named {
            Form::Named
        } else if self.minute.is_some() && self.half.is_none() {
            Form::Pair
        } else {
            Form::Plain
        }
    }

    /// The one time it means, by rules 2 and 3 of the module's docs.
    fn settled(self, setting: Setting) -> Option<TimeOfDay> {
        let written = self.written_hour();
        if !self.is_open() {
            return self.at_hour(written);
        }
        let hour = match setting {
            Setting::Alone if self.minute.is_some() => written,
            Setting::Alone | Setting::Introduced if written <= 6 => written + 12,
            Setting::Alone | Setting::Introduced => written,
            Setting::Beside(part) => [written, written + 12, written + 24]
                .into_iter()
                .find(|hour| *hour >= part.earliest())?,
        };
        self.at_hour(hour % 24)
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
    let after_o_clock = o_clock(rest).filter(|_| minute.is_none() && half.is_none());
    let has_o_clock = after_o_clock.is_some();
    let rest = after_o_clock.unwrap_or(rest);
    let hours = if half.is_some() { 1..=12 } else { 0..=23 };
    let typed = Typed {
        hour,
        minute,
        half,
        has_sign: has_colon || has_o_clock || half.is_some(),
        has_zero: number.len() == 2 && number.starts_with('0'),
        is_named: false,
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
        is_named: true,
        ends_day,
    };
    Some((typed, rest))
}

/// What follows `o'clock`, with either apostrophe or none.
fn o_clock(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix(['o', 'O'])?;
    let (word, rest) = letters(rest.strip_prefix(['\'', '’']).unwrap_or(rest));
    word.eq_ignore_ascii_case("clock").then_some(rest)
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
