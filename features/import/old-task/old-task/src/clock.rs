//! Reading old Task's four shapes of date and time (PARITY section 5,
//! "Pitfalls"), in the owner's zone.
//!
//! - a bare day (`2026-12-11`): the owner's local day, kept as written;
//! - a full timestamp used as a day (`due: 2026-12-11T17:00:00Z`): the day
//!   it falls on in the owner's zone (midnight UTC is a day, not a time);
//! - a moment (`dateCreated`, `startTime`, an event's `start`): RFC 3339,
//!   with any `+hh:mm` offset;
//! - the lenient SQLite spellings `sqlx` wrote and read (a space instead of
//!   the `T`, no offset meaning UTC).

use time::{Date, DateTime, Instant, Offset, TimeOfDay, Zone, Zoned, Zones};

/// The owner's zone, and what it means on a day.
pub(crate) struct Clock<'a, Z> {
    pub zone: &'a Zone,
    pub zones: &'a Z,
}

/// A day that was read, and whether a time of day was thrown away to get it.
pub(crate) struct Day {
    pub date: Date,
    pub dropped_time: bool,
}

impl<Z: Zones> Clock<'_, Z> {
    /// A moment: RFC 3339, or a bare day (midnight in the owner's zone).
    pub fn instant(&self, text: &str) -> Option<Instant> {
        let text = text.trim();
        if let Ok(instant) = Instant::parse_rfc3339(text) {
            return Some(instant);
        }
        let date: Date = text.parse().ok().filter(|_| text.len() == 10)?;
        let midnight = DateTime::new(date, TimeOfDay::MIDNIGHT);
        Some(
            self.zones
                .at_local(self.zone, midnight)
                .map_or_else(|| Instant(midnight.wall_seconds()), |at| at.instant),
        )
    }

    /// A day: a bare date, or a timestamp read as the day it falls on.
    pub fn day(&self, text: &str) -> Option<Day> {
        let text = text.trim();
        let written: Date = text.parse().ok()?;
        if text.len() <= 10 || !has_offset(text) {
            return Some(Day {
                date: written,
                dropped_time: text.len() > 10 && !is_midnight(text),
            });
        }
        let instant = Instant::parse_rfc3339(text).ok()?;
        if is_midnight(text) {
            return Some(Day {
                date: written,
                dropped_time: false,
            });
        }
        let date = self.zones.zoned(self.zone, instant).map_or(written, |at| at.date());
        Some(Day { date, dropped_time: true })
    }

    /// `instant` as the owner's zone reads it. When the zone is not one the
    /// tables know, the offset the text was written with, and false.
    pub fn zoned(&self, instant: Instant, written: Offset) -> (Zoned, bool) {
        match self.zones.zoned(self.zone, instant) {
            Some(at) => (at, true),
            None => (Zoned::new(instant, Zone::fixed(written), written), false),
        }
    }
}

/// The text after the date: `T17:00:00Z` is `17:00:00Z`.
fn clock_part(text: &str) -> Option<&str> {
    text.get(10..)?.strip_prefix(['T', 't', ' '])
}

/// Whether the clock reading ends in `Z` or a `+hh:mm`/`-hh:mm` offset.
fn has_offset(text: &str) -> bool {
    clock_part(text).is_some_and(|clock| clock.contains(['Z', 'z', '+', '-']))
}

/// Whether the time of day is exactly midnight (`T00:00`, `T00:00:00.000Z`).
fn is_midnight(text: &str) -> bool {
    clock_part(text).is_some_and(|clock| {
        let reading = clock.split(['Z', 'z', '+', '-']).next().unwrap_or(clock);
        reading.chars().all(|c| matches!(c, '0' | ':' | '.'))
    })
}

/// The offset a timestamp was written with (UTC when it has none).
pub(crate) fn written_offset(text: &str) -> Offset {
    let Some(clock) = clock_part(text.trim()) else {
        return Offset::UTC;
    };
    match clock.find(['Z', 'z', '+', '-']) {
        Some(at) => clock[at..].parse().unwrap_or(Offset::UTC),
        None => Offset::UTC,
    }
}

/// The date a moment falls on, on the UTC calendar.
pub(crate) fn utc_date(instant: Instant) -> Option<Date> {
    instant.utc().map(|wall| wall.date)
}

/// Whether a moment is exactly midnight UTC.
pub(crate) fn is_utc_midnight(instant: Instant) -> bool {
    instant.0.rem_euclid(86_400) == 0
}
