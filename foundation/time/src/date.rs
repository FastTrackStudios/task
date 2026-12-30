//! Calendar dates and times of day: no zone, no instant. What a wall clock
//! and a wall calendar say.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use core::{fmt, str::FromStr};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::TimeError;

/// A day of the week, Monday first (the order of RFC 5545 `WKST=MO`, and
/// the default there).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    #[default]
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    /// 0 = Monday … 6 = Sunday.
    pub fn number(self) -> u8 {
        self as u8
    }

    /// The weekday numbered 0 = Monday … 6 = Sunday.
    pub fn from_number(number: u8) -> Option<Weekday> {
        Weekday::ALL.get(usize::from(number)).copied()
    }

    /// Two letters, as RFC 5545 writes it: `MO` … `SU`.
    pub fn code(self) -> &'static str {
        ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][usize::from(self.number())]
    }

    /// The weekday an RFC 5545 code names (`MO`).
    pub fn from_code(code: &str) -> Option<Weekday> {
        Weekday::ALL.into_iter().find(|day| day.code().eq_ignore_ascii_case(code))
    }

    /// The weekday a word names, as people write it: `mon`, `Tuesday`, `thurs`.
    pub fn from_word(word: &str) -> Option<Weekday> {
        let word = word.to_ascii_lowercase();
        Some(match word.as_str() {
            "mon" | "monday" => Weekday::Monday,
            "tue" | "tues" | "tuesday" => Weekday::Tuesday,
            "wed" | "weds" | "wednesday" => Weekday::Wednesday,
            "thu" | "thur" | "thurs" | "thursday" => Weekday::Thursday,
            "fri" | "friday" => Weekday::Friday,
            "sat" | "saturday" => Weekday::Saturday,
            "sun" | "sunday" => Weekday::Sunday,
            _ => return None,
        })
    }
}

/// A day of the calendar (proleptic Gregorian), 0001 to 9999. Written
/// `YYYY-MM-DD`, ordered by the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Date {
    year: i32,
    month: u8,
    day: u8,
}

impl Date {
    /// The calendar's first day.
    pub(crate) const FIRST: Date = Date { year: 1, month: 1, day: 1 };
    /// The calendar's last day.
    pub(crate) const LAST: Date = Date {
        year: 9999,
        month: 12,
        day: 31,
    };

    /// The day, if the calendar has it.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Date> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 || day > month_length(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// Days since 1970-01-01 (negative before it).
    pub fn days_since_epoch(self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let month = i64::from(self.month);
        let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// The date `days` days after 1970-01-01, if it is inside 0001..=9999.
    pub fn from_days(days: i64) -> Option<Date> {
        let z = days.checked_add(719_468)?;
        let era = z.div_euclid(146_097);
        let day_of_era = z - era * 146_097;
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let mp = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Date::new(i32::try_from(year).ok()?, month, day)
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        Weekday::from_number((self.days_since_epoch() + 3).rem_euclid(7) as u8).expect("rem_euclid(7) is 0..=6")
    }

    /// `days` later (earlier when negative); none past the calendar's ends.
    pub fn plus_days(self, days: i64) -> Option<Date> {
        Date::from_days(self.days_since_epoch().checked_add(days)?)
    }

    /// Whole days from `earlier` to this (negative when it is before).
    pub fn days_after(self, earlier: Date) -> i64 {
        self.days_since_epoch() - earlier.days_since_epoch()
    }

    /// The first of this date's month.
    pub fn first_of_month(self) -> Date {
        Date { day: 1, ..self }
    }

    pub fn is_leap_year(self) -> bool {
        is_leap(self.year)
    }
}

pub(crate) fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// How many days `month` of `year` has.
pub fn month_length(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for Date {
    type Err = TimeError;

    /// `YYYY-MM-DD`, or the first ten characters of a longer ISO text (an
    /// old `due` kept a full timestamp), or `YYYYMMDD` as iCalendar writes it.
    fn from_str(text: &str) -> Result<Date, TimeError> {
        let bad = || TimeError::NotADate(text.to_string());
        let text = text.trim();
        let (year, month, day) = if text.len() >= 10 && text.as_bytes().get(4) == Some(&b'-') && text.as_bytes().get(7) == Some(&b'-') {
            (&text[..4], &text[5..7], text.get(8..10).ok_or_else(bad)?)
        } else if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
            (&text[..4], &text[4..6], &text[6..8])
        } else {
            return Err(bad());
        };
        let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        if !(digits(year) && digits(month) && digits(day)) {
            return Err(bad());
        }
        Date::new(
            year.parse().map_err(|_| bad())?,
            month.parse().map_err(|_| bad())?,
            day.parse().map_err(|_| bad())?,
        )
        .ok_or_else(bad)
    }
}

impl TryFrom<String> for Date {
    type Error = TimeError;

    fn try_from(text: String) -> Result<Date, TimeError> {
        text.parse()
    }
}

impl From<Date> for String {
    fn from(date: Date) -> String {
        date.to_string()
    }
}

/// A time of day on a 24-hour wall clock, to the second. Written `HH:MM` (or
/// `HH:MM:SS` when it has seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct TimeOfDay {
    seconds: u32,
}

impl TimeOfDay {
    pub const MIDNIGHT: TimeOfDay = TimeOfDay { seconds: 0 };

    pub fn new(hour: u8, minute: u8, second: u8) -> Option<TimeOfDay> {
        (hour < 24 && minute < 60 && second < 60).then(|| TimeOfDay {
            seconds: u32::from(hour) * 3600 + u32::from(minute) * 60 + u32::from(second),
        })
    }

    /// From seconds since midnight, if it is inside one day.
    pub fn from_seconds(seconds: u32) -> Option<TimeOfDay> {
        (seconds < 86_400).then_some(TimeOfDay { seconds })
    }

    pub fn seconds_since_midnight(self) -> u32 {
        self.seconds
    }

    pub fn hour(self) -> u8 {
        (self.seconds / 3600) as u8
    }

    pub fn minute(self) -> u8 {
        (self.seconds / 60 % 60) as u8
    }

    pub fn second(self) -> u8 {
        (self.seconds % 60) as u8
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour(), self.minute())?;
        if self.second() != 0 {
            write!(f, ":{:02}", self.second())?;
        }
        Ok(())
    }
}

impl FromStr for TimeOfDay {
    type Err = TimeError;

    /// `HH:MM` or `HH:MM:SS`.
    fn from_str(text: &str) -> Result<TimeOfDay, TimeError> {
        let bad = || TimeError::NotATime(text.to_string());
        let pieces: Vec<&str> = text.trim().split(':').collect();
        if !(2..=3).contains(&pieces.len()) {
            return Err(bad());
        }
        let number = |part: &str, below: u8| -> Result<u8, TimeError> {
            if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            part.parse::<u8>().ok().filter(|n| *n < below).ok_or_else(bad)
        };
        let second = match pieces.get(2) {
            Some(part) => number(part, 60)?,
            None => 0,
        };
        TimeOfDay::new(number(pieces[0], 24)?, number(pieces[1], 60)?, second).ok_or_else(bad)
    }
}

impl TryFrom<String> for TimeOfDay {
    type Error = TimeError;

    fn try_from(text: String) -> Result<TimeOfDay, TimeError> {
        text.parse()
    }
}

impl From<TimeOfDay> for String {
    fn from(time: TimeOfDay) -> String {
        time.to_string()
    }
}

/// A date with a time of day, on a wall: no zone, so no instant yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct DateTime {
    pub date: Date,
    pub time: TimeOfDay,
}

impl DateTime {
    pub fn new(date: Date, time: TimeOfDay) -> DateTime {
        DateTime { date, time }
    }

    /// Seconds since 1970-01-01 00:00 on this wall, as if the wall were UTC.
    pub fn wall_seconds(self) -> i64 {
        self.date.days_since_epoch() * 86_400 + i64::from(self.time.seconds_since_midnight())
    }

    /// The wall `seconds` after 1970-01-01 00:00 on it.
    pub fn from_wall_seconds(seconds: i64) -> Option<DateTime> {
        Some(DateTime {
            date: Date::from_days(seconds.div_euclid(86_400))?,
            time: TimeOfDay::from_seconds(seconds.rem_euclid(86_400) as u32)?,
        })
    }
}

impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}T{}", self.date, self.time)
    }
}
