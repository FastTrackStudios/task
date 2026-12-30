//! Reading the words of a command's arguments: a day, a moment, a length, a
//! repeat. One place, so a terminal command and an assistant's tool read
//! `next friday` the same way, and the way quick-add does.
//!
//! An argument that can take something away says `none` (or nothing at all).

use capture_parser::{Draft, Phrase};
use time::{Date, DateTime, Duration, Instant, Rule, TimeOfDay, Weekday, When, Zone, Zoned, Zones};
use todo::Anchor;

use crate::{Env, Failure};

/// Whether an argument asks for nothing: `none`, or no words.
pub(crate) fn is_none(text: &str) -> bool {
    let text = text.trim();
    text.is_empty() || text.eq_ignore_ascii_case("none")
}

/// What `text` says, by `read`; nothing when it says `none`.
pub(crate) fn or_none<T>(text: &str, read: impl FnOnce(&str) -> Result<T, Failure>) -> Result<Option<T>, Failure> {
    if is_none(text) { Ok(None) } else { read(text.trim()).map(Some) }
}

/// The day `text` names on `today`: `2026-12-14`, a word quick-add reads
/// (`today`, `tomorrow`, `friday`, `next friday`), or a day gone by
/// (`yesterday`, `last friday`).
///
/// # Errors
///
/// [`Failure::Input`] when it is not a day, or says more than a day.
pub fn day(text: &str, today: Date) -> Result<Date, Failure> {
    let text = text.trim();
    if let Some(day) = day_gone_by(text, today).or_else(|| compact(text)) {
        return Ok(day);
    }
    let mut read = capture_parser::parse(text, today);
    match read.due.take() {
        // Nothing but a day was said: what is left is what no words leave.
        Some(day) if says_nothing_else(&read, today) => Ok(day),
        _ => Err(Failure::Input(format!(
            "{text:?} is not a date like 2026-12-14, nor a day like tomorrow, friday, next friday, yesterday or last friday"
        ))),
    }
}

/// Whether nothing is left in `read` but the pieces that say where in the
/// words it was.
fn says_nothing_else(read: &Draft, today: Date) -> bool {
    let nothing = capture_parser::parse("", today);
    *read
        == Draft {
            pieces: read.pieces.clone(),
            ..nothing
        }
}

/// A day looked back on, as [`day`] reads it, except that a weekday alone is
/// the last one: today, or in the week gone by.
///
/// # Errors
///
/// As [`day`].
pub fn day_back(text: &str, today: Date) -> Result<Date, Failure> {
    let Some(named) = Weekday::from_word(text.trim()) else {
        return day(text, today);
    };
    let back = days_back_to(named, today);
    today
        .plus_days(-back)
        .ok_or_else(|| Failure::Input("that is before the first date".into()))
}

/// How many days before `today` the last such weekday was; none when it is
/// one.
fn days_back_to(named: Weekday, today: Date) -> i64 {
    (i64::from(today.weekday().number()) - i64::from(named.number())).rem_euclid(7)
}

/// `yesterday` and `last friday`: a week back at most, never today.
fn day_gone_by(text: &str, today: Date) -> Option<Date> {
    let text = text.to_ascii_lowercase();
    if text == "yesterday" {
        return today.plus_days(-1);
    }
    let named = Weekday::from_word(text.strip_prefix("last ")?.trim())?;
    let back = days_back_to(named, today);
    today.plus_days(if back == 0 { -7 } else { -back })
}

/// `20261214`, as iCalendar writes a day.
fn compact(text: &str) -> Option<Date> {
    let digits = text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit());
    if digits { text.parse::<Date>().ok() } else { None }
}

/// When something starts or ends, as an argument says it: a whole day, or a
/// moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    Day(Date),
    At(Instant),
}

/// `friday` or `2026-12-14` is a day; anything with a clock is a [`moment`].
pub(crate) fn point(env: &Env, text: &str, meant: Date) -> Result<Point, Failure> {
    match day(text, env.today()) {
        Ok(day) => Ok(Point::Day(day)),
        Err(_) => moment(env, text, meant).map(Point::At),
    }
}

/// The moment `text` names: a day and a clock on the wall where the person
/// is (`friday 19:30`, `2026-12-14 19:30`), a clock alone on the day `meant`
/// (`19:30`), or a time that says its own zone (`2026-12-14T19:30:00Z`).
pub(crate) fn moment(env: &Env, text: &str, meant: Date) -> Result<Instant, Failure> {
    let text = text.trim();
    let not_a_time = || {
        Failure::Input(format!(
            "{text:?} is not a time like 19:30, friday 19:30, 2026-12-14 19:30 or 2026-12-14T19:30:00Z"
        ))
    };
    let (day_said, clock_said) = text.rsplit_once([' ', 'T', 't']).unwrap_or(("", text));
    if let Some(clock) = clock(clock_said) {
        let on = if day_said.trim().is_empty() {
            meant
        } else {
            day(day_said, env.today())?
        };
        return at_wall(env, DateTime::new(on, clock));
    }
    // Only plain letters are a time; anything else would be cut mid-letter.
    if !text.is_ascii() {
        return Err(not_a_time());
    }
    Instant::parse_rfc3339(text).map_err(|_| not_a_time())
}

/// `19:30`, `9:30`, or `19:30:00.250` (times here are to the second).
fn clock(text: &str) -> Option<TimeOfDay> {
    let whole = match text.split_once('.') {
        Some((whole, fraction)) if fraction.bytes().all(|b| b.is_ascii_digit()) => whole,
        _ => text,
    };
    whole
        .parse::<TimeOfDay>()
        .or_else(|_| format!("0{whole}").parse::<TimeOfDay>())
        .ok()
}

fn hours_unknown(env: &Env) -> Failure {
    Failure::Input(format!("the hours of {} aren't known here: say a time with its zone", env.zone))
}

/// The instant a wall clock shows `wall` where the person is.
fn at_wall(env: &Env, wall: DateTime) -> Result<Instant, Failure> {
    let at = env.at_local(&env.zone, wall).ok_or_else(|| hours_unknown(env))?;
    Ok(at.instant)
}

/// The moment on `day` when the clock where the person is shows what it
/// shows at `at`.
pub(crate) fn same_clock(env: &Env, at: Instant, day: Date) -> Result<Instant, Failure> {
    let shown = env.zoned(&env.zone, at).ok_or_else(|| hours_unknown(env))?;
    at_wall(env, DateTime::new(day, shown.local().time))
}

/// From `start` to `end` on the wall of `zone`, or where the person is when
/// that zone's hours aren't known here.
pub(crate) fn timed(env: &Env, start: Instant, end: Instant, zone: &Zone) -> Result<When, Failure> {
    let on_the_wall = |at: Instant| {
        let zoned = env.zoned(zone, at).or_else(|| env.zoned(&env.zone, at));
        zoned.unwrap_or_else(|| Zoned::utc(at))
    };
    When::timed(on_the_wall(start), on_the_wall(end)).ok_or_else(|| Failure::Input("the event ends before it starts".into()))
}

/// The day `at` falls on where the person is.
pub(crate) fn day_of(env: &Env, at: Instant) -> Date {
    Env { now: at, ..env.clone() }.today()
}

/// A length: `30m`, `1h 30m`, `2d`.
pub(crate) fn length(text: &str, today: Date) -> Result<Duration, Failure> {
    let together: String = text.split_whitespace().collect();
    capture_parser::parse(&format!("~{together}"), today)
        .estimate
        .ok_or_else(|| Failure::Input(format!("{text:?} is not a length like 30m, 1h30m or 2d")))
}

/// A repeat: the words quick-add reads (`every monday`, `every 2 weeks`,
/// `daily`), or an `RRULE`.
pub(crate) fn repeat(text: &str, today: Date) -> Result<Phrase, Failure> {
    let text = text.trim();
    if text.contains('=') {
        return written_rule(text, today);
    }
    let mut read = capture_parser::parse(text, today);
    read.due = None; // the repeat's own first day
    match read.repeat.take() {
        Some(phrase) if says_nothing_else(&read, today) => Ok(phrase),
        _ => Err(Failure::Input(format!(
            "{text:?} is not a repeat like every monday, every 2 weeks, daily or FREQ=MONTHLY;BYDAY=1SU"
        ))),
    }
}

/// An `RRULE` as a repeat: the calendar decides, from its first day on or
/// after `today`.
fn written_rule(text: &str, today: Date) -> Result<Phrase, Failure> {
    let written = text.strip_prefix("RRULE:").unwrap_or(text);
    let rule = Rule::parse(written).map_err(|why| Failure::Input(why.to_string()))?;
    Ok(Phrase {
        rule: written.to_string(),
        anchor: Anchor::Scheduled,
        first: rule.first_named(today).unwrap_or(today),
    })
}
