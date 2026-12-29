//! Which zone this computer is in. A page has no computer to ask: it asks the
//! browser (`Intl.DateTimeFormat`).

use time::Zone;

use super::ZoneDatabase;

/// The name of the zone this computer is in (`Europe/London`): the one `$TZ`
/// names, else the one the system is set to. None when neither says.
pub fn computer_zone() -> Option<String> {
    std::env::var("TZ")
        .ok()
        .and_then(|text| named_by(&text))
        .or_else(|| iana_time_zone::get_timezone().ok())
}

/// The zone a `$TZ` names (`Europe/London`, `:Europe/London`), if it is one
/// by name: it may also be a file (`:/etc/localtime`) or a rule written out.
pub(crate) fn named_by(tz: &str) -> Option<String> {
    let name = tz.strip_prefix(':').unwrap_or(tz);
    ZoneDatabase.knows(&Zone::new(name)).then(|| name.to_string())
}
