//! The IANA time zone database, as [`time::Zones`].
//!
//! Task's contracts are `no_std` and know only UTC and fixed offsets; what
//! `Europe/London` means on a given day is a database's to say. This is that
//! database (the `jiff` crate's, compiled in), so an assembly that wants named
//! zones (the always-on peer laying out a weekly event across a change of
//! clocks, the importer reading old Task's days) hands it to the services.
//! Only an assembly depends on it.

use jiff::{Timestamp, tz::TimeZone};
use time::{Instant, Offset, Zone, Zones};

/// Every zone of the IANA database, and the fixed offsets.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoneDatabase;

impl ZoneDatabase {
    /// Whether `zone` is a fixed offset or a name the database has.
    pub fn knows(&self, zone: &Zone) -> bool {
        zone.fixed_offset().is_some() || TimeZone::get(zone.name()).is_ok()
    }
}

impl Zones for ZoneDatabase {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        if let Some(fixed) = zone.fixed_offset() {
            return Some(fixed);
        }
        let zone = TimeZone::get(zone.name()).ok()?;
        let at = Timestamp::from_second(at.0).ok()?;
        Some(Offset(zone.to_offset(at).seconds()))
    }
}

#[cfg(test)]
mod tests;
