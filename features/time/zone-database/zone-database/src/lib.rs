//! The IANA time zone database, as [`time::Zones`].
//!
//! Task's contracts are `no_std` and know only UTC and fixed offsets; what
//! `Europe/London` means on a given day is a database's to say. This is that
//! database (the `jiff` crate's, compiled in), so an assembly that wants named
//! zones (the always-on peer laying out a weekly event across a change of
//! clocks, the importer reading old Task's days) hands it to the services.
//! Only an assembly depends on it.
//!
//! - [`ZoneDatabase`]: the database itself.
//! - [`PersonZones`]: the database for one person, who also has a zone called
//!   `local` ([`LOCAL`]): what every front end and the peer hand their
//!   services.
//! - [`computer_zone`]: the name of the zone this computer is in.

#[cfg(not(target_arch = "wasm32"))]
mod computer;
mod person;

#[cfg(not(target_arch = "wasm32"))]
pub use computer::computer_zone;
pub use person::{LOCAL, PersonZones};

use jiff::{Timestamp, tz::TimeZone};
use time::{Instant, Offset, Zone, Zones, iana_name};

/// Every zone of the IANA database, the names Windows gives them (what an
/// Outlook event is written in), and the fixed offsets.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoneDatabase;

impl ZoneDatabase {
    /// Whether `zone` is a fixed offset or a name the database has.
    pub fn knows(&self, zone: &Zone) -> bool {
        zone.fixed_offset().is_some() || rules_of(zone).is_some()
    }
}

/// The rules of a zone by its name. `Etc/Unknown`, which a browser says when
/// it can't tell where it is, is no zone.
fn rules_of(zone: &Zone) -> Option<TimeZone> {
    TimeZone::get(zone.name())
        .ok()
        .or_else(|| TimeZone::get(iana_name(zone.name())?).ok())
        .filter(|rules| !rules.is_unknown())
}

impl Zones for ZoneDatabase {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        if let Some(fixed) = zone.fixed_offset() {
            return Some(fixed);
        }
        let zone = rules_of(zone)?;
        let at = Timestamp::from_second(at.0).ok()?;
        Some(Offset(zone.to_offset(at).seconds()))
    }
}

#[cfg(test)]
mod tests;
