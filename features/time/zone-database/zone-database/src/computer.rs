//! Which zone this computer is in. A page has no computer to ask: it asks the
//! browser (`Intl.DateTimeFormat`).

use jiff::{Timestamp, tz::TimeZone};
use time::{Offset, Zone};

use super::ZoneDatabase;

/// The name of the zone this computer is in (`Europe/London`): the one `$TZ`
/// says, else the one the system is set to. None when that zone has no name.
pub fn computer_zone() -> Option<String> {
    said(std::env::var("TZ").ok().as_deref(), || iana_time_zone::get_timezone().ok())
}

/// `$TZ` wins whenever it is set, as it does for every other program here:
/// one that can't be given a name is not the system's zone instead. Set to
/// nothing it is UTC, and set to the system's own file it is no choice.
pub(crate) fn said(tz: Option<&str>, system: impl FnOnce() -> Option<String>) -> Option<String> {
    match tz.map(|tz| tz.strip_prefix(':').unwrap_or(tz)) {
        None | Some("localtime" | "/etc/localtime") => system(),
        Some("") => Some("UTC".to_string()),
        Some(tz) => named(tz).or_else(|| written_out(tz)).map(|zone| zone.name().to_string()),
    }
}

/// The zone called `tz`, or the one whose file in a zone database it is
/// (`/usr/share/zoneinfo/Asia/Tokyo`).
fn named(tz: &str) -> Option<Zone> {
    let zone = Zone::new(tz.split_once("/zoneinfo/").map_or(tz, |(_, name)| name));
    ZoneDatabase.knows(&zone).then_some(zone)
}

/// The zone of a rule with one offset all year (`JST-9` is nine hours *ahead*
/// of UTC). A rule with a summer time has no name an event could be kept by.
fn written_out(rule: &str) -> Option<Zone> {
    let rules = TimeZone::posix(rule).ok()?;
    if rules.following(Timestamp::UNIX_EPOCH).next().is_some() {
        return None;
    }
    let offset = Offset(rules.to_offset(Timestamp::UNIX_EPOCH).seconds());
    // Written to the minute: one that has seconds would be another offset.
    Some(Zone::fixed(offset)).filter(|zone| zone.fixed_offset() == Some(offset))
}
