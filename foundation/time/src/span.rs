//! Lengths of time, stretches of time, and what an occasion covers: a day
//! (all day) or a stretch of instants (timed).

use alloc::string::String;
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Date, Instant, Zoned};

/// A length of time, in seconds (negative reads backwards).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Duration(pub i64);

impl Duration {
    pub const ZERO: Duration = Duration(0);

    pub fn seconds(seconds: i64) -> Duration {
        Duration(seconds)
    }

    pub fn minutes(minutes: i64) -> Duration {
        Duration(minutes * 60)
    }

    pub fn hours(hours: i64) -> Duration {
        Duration(hours * 3600)
    }

    pub fn days(days: i64) -> Duration {
        Duration(days * 86_400)
    }

    pub fn as_seconds(self) -> i64 {
        self.0
    }

    /// Zero when it is negative: a span read backwards counts for nothing.
    pub fn clamped(self) -> Duration {
        Duration(self.0.max(0))
    }

    pub fn plus(self, other: Duration) -> Duration {
        Duration(self.0.saturating_add(other.0))
    }
}

impl fmt::Display for Duration {
    /// `1h30m`, `45m`, `20s`, `0s`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let seconds = self.0.unsigned_abs();
        let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        f.write_str(sign)?;
        match (hours, minutes, seconds) {
            (0, 0, seconds) => write!(f, "{seconds}s"),
            (0, minutes, 0) => write!(f, "{minutes}m"),
            (hours, 0, 0) => write!(f, "{hours}h"),
            (hours, minutes, 0) => write!(f, "{hours}h{minutes}m"),
            (0, minutes, seconds) => write!(f, "{minutes}m{seconds}s"),
            (hours, minutes, seconds) => write!(f, "{hours}h{minutes}m{seconds}s"),
        }
    }
}

/// A stretch of instants: `start` is in it, `end` is not. Back-to-back
/// intervals share an edge and overlap nowhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Interval {
    pub start: Instant,
    pub end: Instant,
}

impl Interval {
    /// The stretch from `start` to `end`, if it doesn't run backwards.
    pub fn new(start: Instant, end: Instant) -> Option<Interval> {
        (start <= end).then_some(Interval { start, end })
    }

    pub fn length(&self) -> Duration {
        self.start.until(self.end)
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Whether `at` is in it (start yes, end no).
    pub fn contains(&self, at: Instant) -> bool {
        self.start <= at && at < self.end
    }

    /// Whether they share any time. An empty interval shares a moment only
    /// when it is strictly inside the other: an instant event at 10:00
    /// shows in a window starting at 10:00, not one ending at 10:00.
    pub fn overlaps(&self, other: &Interval) -> bool {
        if self.is_empty() {
            return other.contains(self.start);
        }
        if other.is_empty() {
            return self.contains(other.start);
        }
        self.start < other.end && other.start < self.end
    }

    /// The part of this inside `other`, none when they share no time.
    pub fn clipped_to(&self, other: &Interval) -> Option<Interval> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(Interval { start, end })
    }
}

/// Days from `first` to `last`, both in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct DateRange {
    pub first: Date,
    pub last: Date,
}

impl DateRange {
    pub fn new(first: Date, last: Date) -> Option<DateRange> {
        (first <= last).then_some(DateRange { first, last })
    }

    pub fn contains(&self, date: Date) -> bool {
        self.first <= date && date <= self.last
    }

    /// How many days it covers.
    pub fn days(&self) -> i64 {
        self.last.days_after(self.first) + 1
    }
}

/// When an occasion is: a day or days with no clock (an all-day event, a
/// birthday), or a stretch of instants in a zone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    /// From `first` for `days` days (at least one). No zone: an all-day
    /// event is the same day wherever its viewer is. iCalendar writes its
    /// end the day after the last (`DTEND;VALUE=DATE`), see [`When::end_date`].
    AllDay { first: Date, days: u32 },
    /// From `start` to `end` (not in it).
    Timed { start: Zoned, end: Zoned },
}

impl When {
    pub fn all_day(first: Date) -> When {
        When::AllDay { first, days: 1 }
    }

    /// A timed occasion, if it doesn't run backwards.
    pub fn timed(start: Zoned, end: Zoned) -> Option<When> {
        (start.instant <= end.instant).then_some(When::Timed { start, end })
    }

    pub fn is_all_day(&self) -> bool {
        matches!(self, When::AllDay { .. })
    }

    /// The day it starts, on its own wall.
    pub fn start_date(&self) -> Date {
        match self {
            When::AllDay { first, .. } => *first,
            When::Timed { start, .. } => start.date(),
        }
    }

    /// The day after an all-day occasion's last day (iCalendar's `DTEND`);
    /// for a timed one, the day it ends on.
    pub fn end_date(&self) -> Date {
        match self {
            When::AllDay { first, days } => first.plus_days(i64::from(*days)).unwrap_or(*first),
            When::Timed { end, .. } => end.date(),
        }
    }

    /// How long it lasts: a whole number of days for an all-day one.
    pub fn length(&self) -> crate::Duration {
        match self {
            When::AllDay { days, .. } => Duration::days(i64::from(*days)),
            When::Timed { start, end } => start.instant.until(end.instant),
        }
    }

    /// A short word for what kind it is, for messages.
    pub fn kind(&self) -> String {
        String::from(if self.is_all_day() { "all day" } else { "timed" })
    }
}
