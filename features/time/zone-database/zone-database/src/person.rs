//! The database for one person: every zone, and the one called `local`.

use time::{DateTime, Instant, Offset, Resolution, Zone, Zoned, Zones};

use super::ZoneDatabase;

/// The zone name the app gave its events before it knew the name of the zone
/// its device was in. No database has it, so it is told what it means:
/// wherever the person is ([`PersonZones`]).
pub const LOCAL: &str = "local";

/// The zone database for one person. A zone called [`LOCAL`] is the person's
/// own, by its real name in every answer that carries a name; any other is
/// what [`ZoneDatabase`] says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonZones {
    home: Option<Zone>,
}

impl PersonZones {
    /// For a person in `home` (`Europe/London`). With none, or a name the
    /// database doesn't have, nobody knows what `local` means.
    pub fn new(home: Option<Zone>) -> PersonZones {
        PersonZones {
            home: home.filter(|zone| ZoneDatabase.knows(zone)),
        }
    }

    /// The person's own zone, when it is one the database has.
    pub fn home(&self) -> Option<&Zone> {
        self.home.as_ref()
    }

    /// The zone `zone` stands for.
    fn meant<'a>(&'a self, zone: &'a Zone) -> &'a Zone {
        match &self.home {
            Some(home) if zone.name() == LOCAL => home,
            _ => zone,
        }
    }
}

impl Zones for PersonZones {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        ZoneDatabase.offset_at(self.meant(zone), at)
    }

    fn zoned(&self, zone: &Zone, at: Instant) -> Option<Zoned> {
        ZoneDatabase.zoned(self.meant(zone), at)
    }

    fn resolve(&self, zone: &Zone, local: DateTime) -> Option<Resolution> {
        ZoneDatabase.resolve(self.meant(zone), local)
    }
}
