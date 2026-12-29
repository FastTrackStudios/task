//! Time zones in iCalendar: what a `TZID` means, a `VTIMEZONE` read into the
//! rules `time` keeps, and a zone written out as a `VTIMEZONE` for the events
//! that use it.
//!
//! **An event is kept in a zone of the world whenever the file means one**
//! ([`Layered::named`]), because only such a name still means something on
//! another device and in another season. `Europe/Berlin` is one as it stands;
//! `/mozilla.org/20050126_1/Europe/Berlin` ends in one; `W. Europe Standard
//! Time` is Windows' name for one. For any other name (`Customized Time
//! Zone 1`) the file's own rules are compared with the world's, and the first
//! zone whose clocks go the same way is it.
//!
//! What is left is a zone only the file knows. Its events are read by the
//! file's rules, and those rules are kept with the event, as they were
//! written, so that they go back out and are never replaced by one offset.

use std::collections::BTreeMap;

use icalendar::parser::Component as Node;
use time::{
    Date, DateTime, Instant, Offset, Rules, TimeOfDay, Weekday, Zone, ZoneTable, Zoned, Zones, iana_name, month_length, windows_zones,
};

use crate::{
    lines::{component_lines, escape_text, folded},
    read::{basic_date_time, utc_offset},
};

/// Years a `VTIMEZONE`'s rule is laid out to, when it has no end.
const LAST_YEAR: i32 = 2050;
/// A rule's first years aren't laid out before this: a zone's offset from
/// before 1970 matters to no event.
const FIRST_YEAR: i32 = 1970;

/// Any moment: a zone that has an offset then is one the device knows.
const EPOCH: Instant = Instant(0);

/// The zones most calendars are in, one for each way clocks go: a file's own
/// rules are compared with these before every other zone, so that rules many
/// zones share get the name a person expects.
const COMMON: [&str; 25] = [
    "UTC",
    "America/New_York",
    "America/Chicago",
    "America/Denver",
    "America/Los_Angeles",
    "America/Phoenix",
    "America/Anchorage",
    "Pacific/Honolulu",
    "America/Halifax",
    "America/St_Johns",
    "America/Sao_Paulo",
    "Europe/London",
    "Europe/Berlin",
    "Europe/Athens",
    "Europe/Moscow",
    "Africa/Lagos",
    "Africa/Johannesburg",
    "Asia/Dubai",
    "Asia/Kolkata",
    "Asia/Singapore",
    "Asia/Tokyo",
    "Australia/Sydney",
    "Australia/Brisbane",
    "Australia/Adelaide",
    "Pacific/Auckland",
];

/// The device's zones first, then what the file says.
pub struct Layered<'a, Z> {
    known: &'a Z,
    /// The file's rules, for the zones the device doesn't know.
    document: ZoneTable,
    /// The zone each `VTIMEZONE` of the file stands for, by its `TZID`.
    names: BTreeMap<String, Zone>,
    /// The `VTIMEZONE`s of the zones only the file knows, as written.
    written: BTreeMap<Zone, String>,
}

impl<Z: Zones> Zones for Layered<'_, Z> {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        self.known.offset_at(zone, at).or_else(|| self.document.offset_at(zone, at))
    }
}

impl<'a, Z: Zones> Layered<'a, Z> {
    /// The zones of a file: its `VTIMEZONE`s, and `about`, the year it is
    /// about (two years from it are where its rules are compared).
    pub fn new(known: &'a Z, timezones: &[&Node<'_>], about: i32) -> Layered<'a, Z> {
        let mut zones = Layered {
            known,
            document: ZoneTable::new(),
            names: BTreeMap::new(),
            written: BTreeMap::new(),
        };
        for node in timezones {
            let Some((tzid, rules)) = rules_of(node) else { continue };
            let zone = known_as(known, &tzid)
                .or_else(|| named_by_windows(&tzid))
                .or_else(|| going_the_same_way(known, &rules, about))
                .unwrap_or_else(|| Zone::new(tzid.as_str()));
            if known.offset_at(&zone, EPOCH).is_none() {
                zones.written.insert(zone.clone(), written_as(node, &zone));
                zones.document = std::mem::take(&mut zones.document).with(zone.name(), rules);
            }
            zones.names.insert(tzid, zone);
        }
        zones
    }

    /// The zone a `TZID` stands for, under the name an event is kept with.
    /// None when neither the device nor the file knows it.
    pub fn named(&self, tzid: &str) -> Option<Zone> {
        self.names.get(tzid).cloned().or_else(|| known_as(self.known, tzid))
    }

    /// The `VTIMEZONE` of a zone only the file knows: its lines, between its
    /// `BEGIN` and `END`.
    pub fn only_here(&self, zone: &Zone) -> Option<&str> {
        self.written.get(zone).map(String::as_str)
    }
}

/// The zone `tzid` names, if it is one `known` has.
fn known_as(known: &impl Zones, tzid: &str) -> Option<Zone> {
    spellings(tzid)
        .iter()
        .map(|name| named_by_windows(name).unwrap_or_else(|| Zone::new(name.as_str())))
        .find(|zone| known.offset_at(zone, EPOCH).is_some())
}

/// `Europe/Berlin` for `W. Europe Standard Time`.
fn named_by_windows(name: &str) -> Option<Zone> {
    // `UTC` is a name Windows has too, and needs no other.
    if Zone::new(name).fixed_offset().is_some() {
        return None;
    }
    iana_name(name).map(Zone::new)
}

/// The names a `TZID` may hold: itself, or the end of a path
/// (`/mozilla.org/20050126_1/America/Argentina/Salta`), longest first.
fn spellings(tzid: &str) -> Vec<String> {
    let mut names = vec![tzid.trim().to_string()];
    if tzid.starts_with('/') {
        let segments: Vec<&str> = tzid.trim_matches('/').split('/').collect();
        let longest = segments.len().min(3);
        names.extend((1..=longest).rev().map(|length| segments[segments.len() - length..].join("/")));
    }
    names
}

/// The first zone of the world that has the offsets of `rules` in every week
/// of the two years from `about`.
fn going_the_same_way(known: &impl Zones, rules: &Rules, about: i32) -> Option<Zone> {
    const WEEK: i64 = 7 * 86_400;
    let own = Zone::new("the file's");
    let table = ZoneTable::new().with(own.name(), rules.clone());
    let from = year_start(about.clamp(FIRST_YEAR, LAST_YEAR - 2));
    let weeks: Vec<(Instant, Option<Offset>)> = (0..105)
        .map(|week| Instant(from.0 + week * WEEK))
        .map(|at| (at, table.offset_at(&own, at)))
        .collect();
    COMMON
        .into_iter()
        .chain(windows_zones())
        .map(Zone::new)
        .find(|zone| weeks.iter().all(|(at, offset)| known.offset_at(zone, *at) == *offset))
}

/// A `VTIMEZONE`'s lines, named as the events that use it are.
fn written_as(node: &Node<'_>, zone: &Zone) -> String {
    component_lines(node)
        .into_iter()
        .map(|line| if line.starts_with("TZID:") { tzid_line(zone) } else { line })
        .collect::<Vec<_>>()
        .join("\n")
}

fn tzid_line(zone: &Zone) -> String {
    format!("TZID:{}", escape_text(zone.name()))
}

/// Whether `lines` (what [`Layered::only_here`] gave) are those of `zone`.
pub fn is_of(lines: &str, zone: &Zone) -> bool {
    let wanted = tzid_line(zone);
    lines.split('\n').any(|line| line == wanted)
}

/// What a `VTIMEZONE` says, and the `TZID` it says it of.
fn rules_of(node: &Node<'_>) -> Option<(String, Rules)> {
    let name = node.find_prop("TZID")?.val.as_str().to_string();
    let mut transitions: Vec<(Instant, Offset, Offset)> = Vec::new();
    for part in node
        .components
        .iter()
        .filter(|part| matches!(part.name.as_str(), "STANDARD" | "DAYLIGHT"))
    {
        observance(part, &mut transitions);
    }
    transitions.sort_by_key(|(at, ..)| *at);
    let &(_, initial, _) = transitions.first()?;
    let changes = transitions.into_iter().map(|(at, _, to)| (at, to)).collect();
    Some((name, Rules { initial, changes }))
}

/// One `STANDARD` or `DAYLIGHT`: each time it starts, as (instant, offset
/// before, offset after).
fn observance(part: &Node<'_>, out: &mut Vec<(Instant, Offset, Offset)>) {
    let value = |name: &str| part.find_prop(name).map(|property| property.val.as_str());
    let (Some(start), Some(from), Some(to)) = (
        value("DTSTART").and_then(basic_date_time),
        value("TZOFFSETFROM").and_then(utc_offset),
        value("TZOFFSETTO").and_then(utc_offset),
    ) else {
        return;
    };
    let at = |wall: DateTime| Instant(wall.wall_seconds() - i64::from(from.0));
    out.push((at(start), from, to));
    for property in part.properties.iter().filter(|property| property.name.as_str() == "RDATE") {
        for text in property.val.as_str().split(',') {
            if let Some(wall) = basic_date_time(text.trim()) {
                out.push((at(wall), from, to));
            }
        }
    }
    if let Some(rule) = value("RRULE") {
        for wall in yearly(rule, start, from) {
            out.push((at(wall), from, to));
        }
    }
}

/// The later starts of a yearly rule (`FREQ=YEARLY;BYMONTH=3;BYDAY=2SU`).
/// Rules that aren't of that shape lay out nothing: the start itself and
/// any `RDATE`s still count.
fn yearly(rule: &str, start: DateTime, from: Offset) -> Vec<DateTime> {
    let part = |key: &str| rule.split(';').find_map(|piece| piece.strip_prefix(key)?.strip_prefix('='));
    if part("FREQ") != Some("YEARLY") {
        return Vec::new();
    }
    let interval: i32 = part("INTERVAL").and_then(|n| n.parse().ok()).unwrap_or(1).max(1);
    let month: Option<u8> = part("BYMONTH").and_then(|m| m.parse().ok());
    let day_of_month: Option<i8> = part("BYMONTHDAY").and_then(|d| d.parse().ok());
    let weekday = part("BYDAY").and_then(weekday_of_month);
    let until = part("UNTIL").and_then(|text| basic_date_time(text).map(|wall| Instant(wall.wall_seconds())));
    let count: Option<usize> = part("COUNT").and_then(|n| n.parse().ok());
    let start_year = start.date.year();
    let mut out = Vec::new();
    let mut year = start_year;
    while year <= LAST_YEAR {
        let month = month.unwrap_or(start.date.month());
        let date = match (weekday, day_of_month) {
            (Some((n, day)), _) => nth_weekday(year, month, n, day),
            (None, Some(day)) => day_in_month(year, month, day),
            (None, None) => Date::new(year, month, start.date.day()),
        };
        if let Some(date) = date {
            let wall = DateTime::new(date, start.time);
            // UNTIL is in UTC.
            let instant = Instant(wall.wall_seconds() - i64::from(from.0));
            if until.is_some_and(|until| instant > until) {
                break;
            }
            if date > start.date && year >= FIRST_YEAR {
                out.push(wall);
            }
        }
        if count.is_some_and(|count| out.len() + 1 >= count) {
            break;
        }
        year = year.saturating_add(interval);
    }
    out
}

/// `2SU` is the second Sunday, `-1SU` the last, `SU` any: (n, weekday).
fn weekday_of_month(text: &str) -> Option<(i8, Weekday)> {
    let (n, code) = text.split_at_checked(text.len().checked_sub(2)?)?;
    let n = if n.is_empty() { 1 } else { n.parse().ok()? };
    Some((n, Weekday::from_code(code)?))
}

fn nth_weekday(year: i32, month: u8, n: i8, weekday: Weekday) -> Option<Date> {
    let length = month_length(year, month);
    let first = Date::new(year, month, 1)?;
    let ahead = (i64::from(weekday.number()) - i64::from(first.weekday().number())).rem_euclid(7);
    let day = if n > 0 {
        1 + ahead + 7 * i64::from(n - 1)
    } else {
        let last = Date::new(year, month, length)?;
        let back = (i64::from(last.weekday().number()) - i64::from(weekday.number())).rem_euclid(7);
        i64::from(length) - back + 7 * i64::from(n + 1)
    };
    u8::try_from(day)
        .ok()
        .filter(|day| (1..=length).contains(day))
        .and_then(|day| Date::new(year, month, day))
}

fn day_in_month(year: i32, month: u8, day: i8) -> Option<Date> {
    let length = i16::from(month_length(year, month));
    let day = if day < 0 { length + 1 + i16::from(day) } else { i16::from(day) };
    u8::try_from(day).ok().and_then(|day| Date::new(year, month, day))
}

/// A zone as a `VTIMEZONE` covering the years of `samples` (the moments of
/// the events that use it) and one either side: what the zone's offset
/// was, and each change of it. A zone `zones` doesn't know is written as the
/// file it came in had it (`kept`, the lines of [`Layered::only_here`]), and
/// with the one offset its samples have when nobody ever said more of it.
/// Ends with CRLF.
pub fn write(zones: &impl Zones, zone: &Zone, samples: &[Zoned], kept: Option<&str>) -> String {
    let known = zones.offset_at(zone, EPOCH).is_some();
    let mut out = String::from("BEGIN:VTIMEZONE\r\n");
    match kept {
        Some(lines) if !known => lines.split('\n').for_each(|line| out.push_str(&folded(line))),
        _ => {
            out.push_str(&folded(&tzid_line(zone)));
            if known {
                write_changes(&mut out, zones, zone, samples);
            } else {
                write_one_offset(&mut out, samples.first().map_or(Offset::UTC, |at| at.offset));
            }
        }
    }
    out.push_str("END:VTIMEZONE\r\n");
    out
}

fn write_changes(out: &mut String, zones: &impl Zones, zone: &Zone, samples: &[Zoned]) {
    let year = |at: Instant| at.utc().map_or(FIRST_YEAR, |wall| wall.date.year());
    let first = samples.iter().map(|at| at.instant).min().unwrap_or_default();
    let last = samples.iter().map(|at| at.instant).max().unwrap_or_default();
    let from = year_start(year(first) - 1);
    let initial = zones.offset_at(zone, from).unwrap_or_default();
    let changes = transitions(zones, zone, from, year_start(year(last) + 2));
    if changes.is_empty() {
        write_one_offset(out, initial);
    }
    let lowest = changes.iter().map(|(_, _, to)| *to).chain([initial]).min().unwrap_or(initial);
    for (at, before, after) in changes {
        if let Some(wall) = DateTime::from_wall_seconds(at.0 + i64::from(before.0)) {
            component(out, if after > lowest { "DAYLIGHT" } else { "STANDARD" }, wall, before, after);
        }
    }
}

fn write_one_offset(out: &mut String, offset: Offset) {
    let start = DateTime::new(Date::new(FIRST_YEAR, 1, 1).expect("a date"), TimeOfDay::MIDNIGHT);
    component(out, "STANDARD", start, offset, offset);
}

/// The first moment of a year, or of the nearest one the calendar has: a
/// mistyped `99990101` is a year too, with none after it.
fn year_start(year: i32) -> Instant {
    let first = Date::new(year.clamp(1, 9999), 1, 1).expect("a year inside the calendar");
    Instant(DateTime::new(first, TimeOfDay::MIDNIGHT).wall_seconds())
}

fn component(out: &mut String, kind: &str, start: DateTime, before: Offset, after: Offset) {
    out.push_str(&format!(
        "BEGIN:{kind}\r\nDTSTART:{}\r\nTZOFFSETFROM:{}\r\nTZOFFSETTO:{}\r\nEND:{kind}\r\n",
        basic(start),
        offset(before),
        offset(after)
    ));
}

/// Each change of `zone`'s offset between `from` and `to`: the first second
/// of the new offset, the offset before it, the offset after.
fn transitions(zones: &impl Zones, zone: &Zone, from: Instant, to: Instant) -> Vec<(Instant, Offset, Offset)> {
    const DAY: i64 = 86_400;
    let mut found = Vec::new();
    let mut day = from.0;
    while day < to.0 {
        let (before, after) = (zones.offset_at(zone, Instant(day)), zones.offset_at(zone, Instant(day + DAY)));
        if let (Some(before), Some(after)) = (before, after)
            && before != after
        {
            // The change is in this day: the first second that reads `after`.
            let (mut low, mut high) = (day, day + DAY);
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                if zones.offset_at(zone, Instant(middle)) == Some(after) {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            found.push((Instant(high), before, after));
        }
        day += DAY;
    }
    found
}

/// `20261211T120000`.
pub fn basic(wall: DateTime) -> String {
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        wall.date.year(),
        wall.date.month(),
        wall.date.day(),
        wall.time.hour(),
        wall.time.minute(),
        wall.time.second()
    )
}

/// `-0500`.
fn offset(offset: Offset) -> String {
    let seconds = offset.0.unsigned_abs();
    let sign = if offset.0 < 0 { '-' } else { '+' };
    format!("{sign}{:02}{:02}", seconds / 3600, seconds / 60 % 60)
}
