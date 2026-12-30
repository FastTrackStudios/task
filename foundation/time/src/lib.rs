//! Task's time: what every other contract says "when" with.
//!
//! - [`Date`], [`TimeOfDay`], [`DateTime`]: the wall calendar and wall
//!   clock, no zone. A to-do is due on a *date*; a capture comes back on one.
//! - [`Instant`], [`Duration`], [`Interval`]: a moment, a length, and a
//!   stretch (start in, end out). Everything that happened (a time entry, a
//!   creation) is an instant.
//! - [`Zone`], [`Zoned`], [`Zones`]: an instant as a person's zone reads it
//!   (name, and the offset at that instant, see `zone.rs` for why both),
//!   and the one question that needs a tz database, answered by a
//!   [`Zones`] the caller holds ([`ZoneTable`] and [`FixedZones`] here).
//! - [`When`]: all day (a date and a number of days) or timed (a start and
//!   an end, in zones).
//! - [`Rule`]: a recurrence rule (an `RRULE`) and the dates it falls on.
//!
//! No clock is read here. Whoever calls hands in "now", so every rule over
//! these is a pure function, and a test says what day it is.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;

mod date;
mod recur;
mod span;
mod windows;
mod zone;

pub use date::{Date, DateTime, TimeOfDay, Weekday, month_length};
pub use recur::{ByDay, Freq, Moved, Rule, Until};
pub use span::{DateRange, Duration, Interval, When};
pub use windows::{iana_name, windows_zones};
pub use zone::{FixedZones, Instant, Offset, Resolution, Rules, Zone, ZoneTable, Zoned, Zones};

/// What went wrong reading a piece of time from text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("\"{0}\" is not a date (YYYY-MM-DD)")]
    NotADate(String),
    #[error("\"{0}\" is not a time of day (HH:MM)")]
    NotATime(String),
    #[error("\"{0}\" is not a time (RFC 3339, like 2026-12-11T17:07:00Z)")]
    NotAnInstant(String),
    #[error("\"{0}\" is not a UTC offset (like +05:30)")]
    NotAnOffset(String),
    #[error("recurrence rule: {0}")]
    BadRule(String),
}

#[cfg(test)]
mod tests;
