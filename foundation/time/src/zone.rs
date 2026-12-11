//! Instants and the time zones they are read in.
//!
//! **How a zone is written down.** A [`Zone`] is its IANA name
//! (`America/New_York`), or `UTC`, or a fixed offset (`+05:30`). An instant
//! read in a zone is a [`Zoned`]: the instant, the zone's name, and the UTC
//! [`Offset`] the zone had at that instant. Why both:
//!
//! - The **instant** is the truth: two devices in any zone agree on it, and
//!   it sorts and subtracts without a zone database.
//! - The **name** says what the person meant: an event at 19:00
//!   `America/New_York` stays at 19:00 on the wall after the clocks change,
//!   and the same name is what CalDAV's `TZID` carries.
//! - The **offset at that instant** lets any `no_std` code, a phone with no
//!   tz database loaded, a fake, a test, show the wall clock the person saw,
//!   without asking anyone.
//!
//! What a name alone can't say, the offset on a *different* day, is the one
//! thing needing rules: [`Zones`] answers it, and everything that moves an
//! event to another day (a recurrence, "move it to Friday") asks it. A real
//! implementation reads the tz database; [`ZoneTable`] is the one that holds
//! its transitions as plain values, and is what the fakes and tests use.

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Date, DateTime, Duration, TimeError, TimeOfDay};

/// A moment in time, to the second, the same everywhere: seconds since
/// 1970-01-01T00:00:00Z. Written in JSON as that number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Instant(pub i64);

impl Instant {
    pub fn plus(self, duration: Duration) -> Instant {
        Instant(self.0.saturating_add(duration.0))
    }

    /// From this to `later`; negative when `later` is earlier.
    pub fn until(self, later: Instant) -> Duration {
        Duration(later.0.saturating_sub(self.0))
    }

    /// Read in UTC, as a wall.
    pub fn utc(self) -> Option<DateTime> {
        DateTime::from_wall_seconds(self.0)
    }

    /// `2026-12-11T17:07:00Z` or with an offset (`2026-12-11T12:07:00-05:00`):
    /// RFC 3339, as old Task wrote its times.
    pub fn parse_rfc3339(text: &str) -> Result<Instant, TimeError> {
        let bad = || TimeError::NotAnInstant(String::from(text));
        let text = text.trim();
        let (wall, zone) = text.split_once(['T', 't', ' ']).ok_or_else(bad)?;
        let date: Date = wall.parse().map_err(|_| bad())?;
        let split = wall_end(zone).ok_or_else(bad)?;
        let (clock, tail) = zone.split_at(split);
        let clock = clock.split('.').next().unwrap_or(clock);
        let time: TimeOfDay = clock.parse().map_err(|_| bad())?;
        let offset = match tail {
            "Z" | "z" | "" => Offset::UTC,
            tail => tail.parse::<Offset>().map_err(|_| bad())?,
        };
        Ok(Instant(DateTime::new(date, time).wall_seconds() - i64::from(offset.0)))
    }
}

/// Where a clock reading ends and its offset begins.
fn wall_end(zone: &str) -> Option<usize> {
    Some(zone.find(['Z', 'z', '+', '-']).unwrap_or(zone.len()))
}

impl fmt::Display for Instant {
    /// RFC 3339 in UTC.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.utc() {
            Some(wall) => write!(
                f,
                "{}T{:02}:{:02}:{:02}Z",
                wall.date,
                wall.time.hour(),
                wall.time.minute(),
                wall.time.second()
            ),
            None => write!(f, "{}", self.0),
        }
    }
}

/// How far a zone's wall clock is ahead of UTC, in seconds (east is
/// positive). Written `+05:30`, `-05:00`, `Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Offset(pub i32);

impl Offset {
    pub const UTC: Offset = Offset(0);

    pub fn hours_minutes(hours: i32, minutes: i32) -> Offset {
        let sign = if hours < 0 || (hours == 0 && minutes < 0) { -1 } else { 1 };
        Offset(sign * (hours.abs() * 3600 + minutes.abs() * 60))
    }
}

impl fmt::Display for Offset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { '-' } else { '+' };
        let seconds = self.0.unsigned_abs();
        write!(f, "{sign}{:02}:{:02}", seconds / 3600, seconds / 60 % 60)
    }
}

impl core::str::FromStr for Offset {
    type Err = TimeError;

    /// `+05:30`, `-0500`, `+05`, `Z`.
    fn from_str(text: &str) -> Result<Offset, TimeError> {
        let bad = || TimeError::NotAnOffset(String::from(text));
        let text = text.trim();
        if text.eq_ignore_ascii_case("z") {
            return Ok(Offset::UTC);
        }
        let (sign, rest) = match text.as_bytes().first() {
            Some(b'+') => (1, &text[1..]),
            Some(b'-') => (-1, &text[1..]),
            _ => return Err(bad()),
        };
        let digits: String = rest.chars().filter(|c| *c != ':').collect();
        if !digits.bytes().all(|b| b.is_ascii_digit()) || !(digits.len() == 2 || digits.len() == 4) {
            return Err(bad());
        }
        let hours: i32 = digits[..2].parse().map_err(|_| bad())?;
        let minutes: i32 = if digits.len() == 4 {
            digits[2..].parse().map_err(|_| bad())?
        } else {
            0
        };
        if hours > 18 || minutes > 59 {
            return Err(bad());
        }
        Ok(Offset(sign * (hours * 3600 + minutes * 60)))
    }
}

/// A time zone, by name: `America/New_York`, `UTC`, or a fixed offset such
/// as `+05:30`. What it means on a given day is [`Zones`]' to say.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Zone(String);

impl Zone {
    pub fn new(name: impl Into<String>) -> Zone {
        Zone(name.into())
    }

    pub fn utc() -> Zone {
        Zone(String::from("UTC"))
    }

    /// A zone that is always `offset` from UTC.
    pub fn fixed(offset: Offset) -> Zone {
        if offset == Offset::UTC {
            Zone::utc()
        } else {
            Zone(alloc::format!("{offset}"))
        }
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// The offset this name fixes for good (`UTC`, `Z`, `+05:30`), if it is
    /// one of those and not a place.
    pub fn fixed_offset(&self) -> Option<Offset> {
        match self.0.as_str() {
            "UTC" | "Z" | "Etc/UTC" | "GMT" => Some(Offset::UTC),
            name if name.starts_with(['+', '-']) => name.parse().ok(),
            _ => None,
        }
    }
}

impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An instant as one zone reads it: the instant, the zone, and the
/// zone's offset at that instant (see the module's docs for why all three).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Zoned {
    pub instant: Instant,
    pub zone: Zone,
    pub offset: Offset,
}

impl Zoned {
    pub fn new(instant: Instant, zone: Zone, offset: Offset) -> Zoned {
        Zoned { instant, zone, offset }
    }

    /// In UTC.
    pub fn utc(instant: Instant) -> Zoned {
        Zoned {
            instant,
            zone: Zone::utc(),
            offset: Offset::UTC,
        }
    }

    /// The wall clock the person saw at this instant.
    pub fn local(&self) -> DateTime {
        DateTime::from_wall_seconds(self.instant.0 + i64::from(self.offset.0)).expect("an instant inside the calendar")
    }

    pub fn date(&self) -> Date {
        self.local().date
    }

    /// This instant `duration` later, read in the same zone *by the same
    /// offset*: for a length of time, not "the same time tomorrow" (that is
    /// [`Zones::at_local`] on the next day).
    pub fn plus(&self, duration: Duration) -> Zoned {
        Zoned {
            instant: self.instant.plus(duration),
            ..self.clone()
        }
    }
}

/// What a wall-clock time means in a zone, which is not always one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// The ordinary case: exactly one instant.
    Single(Zoned),
    /// The clocks went back and the wall time happened twice (an autumn
    /// hour): the first and the second.
    Twice { first: Zoned, second: Zoned },
    /// The clocks went forward and the wall time never happened (a spring
    /// hour): the instant it would have been by the offset before the jump.
    Skipped(Zoned),
}

impl Resolution {
    /// The instant a calendar uses: the first of two, the shifted one of a
    /// skipped time (RFC 5545 section 3.3.5).
    pub fn chosen(self) -> Zoned {
        match self {
            Resolution::Single(at) | Resolution::Skipped(at) => at,
            Resolution::Twice { first, .. } => first,
        }
    }
}

/// What the time zone database knows. Everything that crosses a day asks
/// here, so a `no_std` contract needs no database of its own.
// conformance:none. An implementor adapts a time zone database and the time crate's own tests hold its rules; a screen's clock hands the same answers on.
pub trait Zones {
    /// The offset `zone` has at `at`; none when the zone is not known.
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset>;

    /// `at` as `zone` reads it.
    fn zoned(&self, zone: &Zone, at: Instant) -> Option<Zoned> {
        Some(Zoned::new(at, zone.clone(), self.offset_at(zone, at)?))
    }

    /// What the wall clock `local` means in `zone`.
    fn resolve(&self, zone: &Zone, local: DateTime) -> Option<Resolution> {
        let wall = local.wall_seconds();
        // A zone changes offset at most once in a stretch this short, so the
        // offsets a day either side are the only ones the wall time can have.
        let before = self.offset_at(zone, Instant(wall - 86_400))?;
        let after = self.offset_at(zone, Instant(wall + 86_400))?;
        let mut fits: Vec<Zoned> = Vec::new();
        for offset in [before, after] {
            let instant = Instant(wall - i64::from(offset.0));
            if self.offset_at(zone, instant) == Some(offset) && !fits.iter().any(|at| at.instant == instant) {
                fits.push(Zoned::new(instant, zone.clone(), offset));
            }
        }
        fits.sort_by_key(|at| at.instant);
        let mut fits = fits.into_iter();
        Some(match (fits.next(), fits.next()) {
            (Some(only), None) => Resolution::Single(only),
            (Some(first), Some(second)) => Resolution::Twice { first, second },
            (None, _) => Resolution::Skipped(Zoned::new(Instant(wall - i64::from(before.0)), zone.clone(), after)),
        })
    }

    /// The instant of the wall clock `local` in `zone`, by RFC 5545's choices.
    fn at_local(&self, zone: &Zone, local: DateTime) -> Option<Zoned> {
        self.resolve(zone, local).map(Resolution::chosen)
    }
}

/// A zone's history as plain values: the offset before its first change,
/// and each change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rules {
    pub initial: Offset,
    /// From this instant on, this offset. In any order.
    pub changes: Vec<(Instant, Offset)>,
}

/// [`Zones`] from tables: fixed zones need none, any other name needs its
/// [`Rules`], loaded from the tz database by whoever builds the table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ZoneTable {
    zones: BTreeMap<String, Rules>,
}

impl ZoneTable {
    pub fn new() -> ZoneTable {
        ZoneTable::default()
    }

    pub fn with(mut self, name: &str, rules: Rules) -> ZoneTable {
        self.zones.insert(String::from(name), rules);
        self
    }
}

impl Zones for ZoneTable {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        if let Some(fixed) = zone.fixed_offset() {
            return Some(fixed);
        }
        let rules = self.zones.get(zone.name())?;
        Some(
            rules
                .changes
                .iter()
                .filter(|(from, _)| *from <= at)
                .max_by_key(|(from, _)| *from)
                .map_or(rules.initial, |(_, offset)| *offset),
        )
    }
}

/// Zones that are each a fixed offset, and none other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedZones;

impl Zones for FixedZones {
    fn offset_at(&self, zone: &Zone, _at: Instant) -> Option<Offset> {
        zone.fixed_offset()
    }
}
