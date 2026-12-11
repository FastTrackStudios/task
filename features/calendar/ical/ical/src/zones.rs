//! Time zones in iCalendar: a `VTIMEZONE` read into the rules `time` keeps,
//! and a zone written out as a `VTIMEZONE` for the events that use it.
//!
//! A zone `Zones` knows (the tz database on the device) is used as it is. A
//! zone only the file knows (Outlook's `Eastern Standard Time`, a mozilla
//! `/mozilla.org/…` path) is read from the file's own `VTIMEZONE`.

use icalendar::parser::Component as Node;
use time::{Date, DateTime, Instant, Offset, Rules, TimeOfDay, Weekday, Zone, ZoneTable, Zoned, Zones, month_length};

use crate::read::{basic_date_time, utc_offset};

/// Years a `VTIMEZONE`'s rule is laid out to, when it has no end.
const LAST_YEAR: i32 = 2050;
/// A rule's first years aren't laid out before this: a zone's offset from
/// before 1970 matters to no event.
const FIRST_YEAR: i32 = 1970;

/// The device's zones first, then what the file says.
pub struct Layered<'a, Z> {
    pub known: &'a Z,
    pub document: ZoneTable,
}

impl<Z: Zones> Layered<'_, Z> {
    /// `at` as `zone` reads it: by the device's rules if it knows the zone,
    /// else by the file's.
    pub fn zoned(&self, zone: &Zone, at: Instant) -> Option<Zoned> {
        self.known.zoned(zone, at).or_else(|| self.document.zoned(zone, at))
    }

    /// What the wall clock `local` means in `zone`, by the same order.
    pub fn at_local(&self, zone: &Zone, local: DateTime) -> Option<Zoned> {
        self.known.at_local(zone, local).or_else(|| self.document.at_local(zone, local))
    }
}

/// What a calendar's `VTIMEZONE`s say, by their `TZID`.
pub fn table(timezones: &[&Node<'_>]) -> ZoneTable {
    let mut table = ZoneTable::new();
    for node in timezones {
        let Some(name) = node.find_prop("TZID").map(|tzid| tzid.val.as_str().to_string()) else {
            continue;
        };
        let mut transitions: Vec<(Instant, Offset, Offset)> = Vec::new();
        for part in node
            .components
            .iter()
            .filter(|part| matches!(part.name.as_str(), "STANDARD" | "DAYLIGHT"))
        {
            observance(part, &mut transitions);
        }
        transitions.sort_by_key(|(at, ..)| *at);
        let Some(&(_, initial, _)) = transitions.first() else { continue };
        table = table.with(
            &name,
            Rules {
                initial,
                changes: transitions.into_iter().map(|(at, _, to)| (at, to)).collect(),
            },
        );
    }
    table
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
        year += interval;
    }
    out
}

/// `2SU` is the second Sunday, `-1SU` the last, `SU` any: (n, weekday).
fn weekday_of_month(text: &str) -> Option<(i8, Weekday)> {
    let (n, code) = text.split_at(text.len().checked_sub(2)?);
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
/// was, and each change of it. A zone `zones` doesn't know is written with
/// the one offset its samples have. Ends with CRLF.
pub fn write(zones: &impl Zones, zone: &Zone, samples: &[Zoned]) -> String {
    let first = samples.iter().map(|at| at.instant).min().unwrap_or_default();
    let last = samples.iter().map(|at| at.instant).max().unwrap_or_default();
    let year = |at: Instant| at.utc().map_or(1970, |wall| wall.date.year());
    let from = year_start(year(first) - 1);
    let to = year_start(year(last) + 2);
    let fallback = samples.first().map_or(Offset::UTC, |at| at.offset);
    let initial = zones.offset_at(zone, from).unwrap_or(fallback);
    let changes = if zones.offset_at(zone, from).is_some() {
        transitions(zones, zone, from, to)
    } else {
        Vec::new()
    };

    let mut out = format!("BEGIN:VTIMEZONE\r\nTZID:{}\r\n", zone.name());
    if changes.is_empty() {
        component(
            &mut out,
            "STANDARD",
            DateTime::new(Date::new(1970, 1, 1).expect("a date"), TimeOfDay::MIDNIGHT),
            initial,
            initial,
        );
    }
    let lowest = changes.iter().map(|(_, _, to)| *to).chain([initial]).min().unwrap_or(initial);
    for (at, before, after) in changes {
        let wall = DateTime::from_wall_seconds(at.0 + i64::from(before.0)).expect("an instant inside the calendar");
        component(&mut out, if after > lowest { "DAYLIGHT" } else { "STANDARD" }, wall, before, after);
    }
    out.push_str("END:VTIMEZONE\r\n");
    out
}

fn year_start(year: i32) -> Instant {
    let first = Date::new(year, 1, 1).expect("a year inside the calendar");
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
