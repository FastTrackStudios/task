//! iCalendar to events.

use std::collections::BTreeSet;

use event::{Event, EventId, Outside, Recurrence, Replaces};
use icalendar::parser::{Component as Node, Property, read_calendar, unfold};
use time::{Date, DateTime, Duration, Instant, Offset, TimeOfDay, When, Zone, Zoned, Zones};

use crate::{
    IcalError, Origin, Reading, Resource,
    lines::{name_with_params, raw_value},
    zones::{self, Layered},
};

/// What an event is called when its file gives it no `SUMMARY`.
pub const UNTITLED: &str = "(no title)";

/// The properties an [`Event`] models. Every other one is kept in the
/// event's [`Outside::extra`].
const MODELED: [&str; 11] = [
    "UID",
    "DTSTAMP",
    "SUMMARY",
    "DTSTART",
    "DTEND",
    "DURATION",
    "RRULE",
    "EXDATE",
    "RECURRENCE-ID",
    "LOCATION",
    "DESCRIPTION",
];

pub fn parse<Z: Zones>(text: &str, reading: &Reading<'_, Z>, origin: &Origin) -> Result<Vec<Resource>, IcalError> {
    let unfolded = unfold(text.trim_start_matches('\u{feff}'));
    let calendar = read_calendar(&unfolded).map_err(IcalError::Syntax)?;
    let timezones: Vec<&Node<'_>> = calendar
        .components
        .iter()
        .filter(|node| node.name.as_str() == "VTIMEZONE")
        .collect();
    let zones = Layered {
        known: reading.zones,
        document: zones::table(&timezones),
    };

    // One resource per UID, in the order each first appears.
    let mut groups: Vec<(String, Vec<Part>)> = Vec::new();
    for node in calendar.components.iter().filter(|node| node.name.as_str() == "VEVENT") {
        let uid = find(node, "UID")
            .map(|uid| uid.val.as_str().trim().to_string())
            .filter(|uid| !uid.is_empty())
            .ok_or_else(|| IcalError::Missing {
                uid: String::new(),
                what: "UID",
            })?;
        let part = part(node, &uid, &zones, &reading.floating)?;
        match groups.iter_mut().find(|(have, _)| *have == uid) {
            Some((_, parts)) => parts.push(part),
            None => groups.push((uid, vec![part])),
        }
    }
    groups
        .into_iter()
        .map(|(uid, parts)| resource(uid, parts, &zones, origin))
        .collect()
}

/// One `VEVENT`, read, not yet placed in its series.
struct Part {
    event: Event,
    extra: Vec<(String, String)>,
    /// `RECURRENCE-ID`: the meeting of the series this one replaces, and the
    /// line as it was written.
    replaces: Option<(Moment, (String, String))>,
    cancelled: bool,
    except: Vec<Moment>,
}

/// A date, or an instant in a zone: what `DTSTART` and its kin say.
#[derive(Debug, Clone)]
enum Moment {
    Day(Date),
    At(Zoned),
}

impl Moment {
    /// The date on the wall of `zone` (the series' own), if there is one.
    fn date_in(&self, zone: Option<&Zone>, zones: &Layered<'_, impl Zones>) -> Date {
        match self {
            Moment::Day(date) => *date,
            Moment::At(at) => zone
                .and_then(|zone| zones.zoned(zone, at.instant))
                .map_or_else(|| at.date(), |at| at.date()),
        }
    }
}

fn find<'a, 'n>(node: &'a Node<'n>, name: &str) -> Option<&'a Property<'n>> {
    node.properties
        .iter()
        .find(|property| property.name.as_str().eq_ignore_ascii_case(name))
}

fn param<'a>(property: &'a Property<'_>, key: &str) -> Option<&'a str> {
    property
        .params
        .iter()
        .find(|param| param.key.as_str().eq_ignore_ascii_case(key))
        .and_then(|param| param.val.as_ref())
        .map(|value| value.as_str())
}

fn bad(property: &Property<'_>) -> IcalError {
    IcalError::Bad {
        property: property.name.as_str().to_string(),
        value: property.val.as_str().to_string(),
    }
}

fn part(node: &Node<'_>, uid: &str, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Result<Part, IcalError> {
    let start = find(node, "DTSTART").ok_or_else(|| IcalError::Missing {
        uid: uid.to_string(),
        what: "DTSTART",
    })?;
    let when = when(node, start, zones, floating)?;
    let title = find(node, "SUMMARY")
        .map(|summary| summary.val.as_str().trim())
        .filter(|title| !title.is_empty());
    let mut event = Event::new(uid, title.unwrap_or(UNTITLED), when);
    event.place = find(node, "LOCATION")
        .map(|place| place.val.as_str().to_string())
        .unwrap_or_default();
    event.notes = find(node, "DESCRIPTION")
        .map(|notes| notes.val.as_str().to_string())
        .unwrap_or_default();

    let mut rules = node
        .properties
        .iter()
        .filter(|property| property.name.as_str().eq_ignore_ascii_case("RRULE"));
    event.recurrence = rules.next().map(|rule| Recurrence::new(rule.val.as_str()));

    let mut except = Vec::new();
    for property in node
        .properties
        .iter()
        .filter(|property| property.name.as_str().eq_ignore_ascii_case("EXDATE"))
    {
        except.extend(moments(property, zones, floating)?);
    }
    let replaces = match find(node, "RECURRENCE-ID") {
        Some(property) => {
            let moment = moments(property, zones, floating)?
                .into_iter()
                .next()
                .ok_or_else(|| bad(property))?;
            let line = (name_with_params(property.name.as_str(), &property.params), raw_value(property));
            Some((moment, line))
        }
        None => None,
    };

    let mut extra = Vec::new();
    let mut seen_rule = false;
    for property in &node.properties {
        let name = property.name.as_str().to_ascii_uppercase();
        // Only the first of two rules is the event's.
        let modeled = MODELED.contains(&name.as_str()) && !(name == "RRULE" && std::mem::replace(&mut seen_rule, true));
        if !modeled {
            extra.push((name_with_params(property.name.as_str(), &property.params), raw_value(property)));
        }
    }
    for component in &node.components {
        extra.push((format!("BEGIN:{}", component.name.as_str()), component_lines(component).join("\n")));
    }
    let cancelled = find(node, "STATUS").is_some_and(|status| status.val.as_str().trim().eq_ignore_ascii_case("CANCELLED"));
    Ok(Part {
        event,
        extra,
        replaces,
        cancelled,
        except,
    })
}

/// A component's lines, between its `BEGIN` and `END` (not written).
fn component_lines(node: &Node<'_>) -> Vec<String> {
    let mut lines: Vec<String> = node
        .properties
        .iter()
        .map(|property| {
            format!(
                "{}:{}",
                name_with_params(property.name.as_str(), &property.params),
                raw_value(property)
            )
        })
        .collect();
    for inner in &node.components {
        lines.push(format!("BEGIN:{}", inner.name.as_str()));
        lines.extend(component_lines(inner));
        lines.push(format!("END:{}", inner.name.as_str()));
    }
    lines
}

fn when(node: &Node<'_>, start: &Property<'_>, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Result<When, IcalError> {
    let start_at = moments(start, zones, floating)?.into_iter().next().ok_or_else(|| bad(start))?;
    let end = find(node, "DTEND");
    let length = match find(node, "DURATION") {
        Some(duration) => Some(duration_of(duration.val.as_str()).ok_or_else(|| bad(duration))?),
        None => None,
    };
    Ok(match start_at {
        Moment::Day(first) => {
            let days = match (end, length) {
                (Some(end), _) => match moments(end, zones, floating)?.into_iter().next() {
                    Some(Moment::Day(last)) => last.days_after(first),
                    // A date start with a time end: the days it touches.
                    Some(Moment::At(at)) => at.date().days_after(first) + 1,
                    None => return Err(bad(end)),
                },
                (None, Some(length)) => (length.as_seconds() + 86_399) / 86_400,
                (None, None) => 1,
            };
            When::AllDay {
                first,
                days: u32::try_from(days.max(1)).unwrap_or(1),
            }
        }
        Moment::At(start) => {
            let end_at = match (end, length) {
                (Some(end), _) => match moments(end, zones, floating)?.into_iter().next() {
                    Some(Moment::At(at)) => at,
                    Some(Moment::Day(day)) => {
                        let wall = DateTime::new(day, TimeOfDay::MIDNIGHT);
                        zones.at_local(&start.zone, wall).ok_or_else(|| bad(end))?
                    }
                    None => return Err(bad(end)),
                },
                (None, Some(length)) => zones
                    .zoned(&start.zone, start.instant.plus(length))
                    .unwrap_or_else(|| start.plus(length)),
                (None, None) => start.clone(),
            };
            // An end before its start is a mistake in the file: no length.
            let end_at = if end_at.instant < start.instant { start.clone() } else { end_at };
            When::Timed { start, end: end_at }
        }
    })
}

/// Each value of a date or date-time property (`EXDATE` lists several), as
/// its `VALUE` and `TZID` say.
fn moments(property: &Property<'_>, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Result<Vec<Moment>, IcalError> {
    let tzid = param(property, "TZID");
    let dates_only = param(property, "VALUE").is_some_and(|kind| kind.eq_ignore_ascii_case("DATE"));
    property
        .val
        .as_str()
        .split(',')
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| {
            if dates_only || (text.len() == 8 && !text.contains('T')) {
                return basic_date(text).map(Moment::Day).ok_or_else(|| bad(property));
            }
            let wall = basic_date_time(text).ok_or_else(|| bad(property))?;
            Ok(Moment::At(match tzid {
                _ if text.ends_with(['Z', 'z']) => utc(wall),
                Some(tzid) => resolve(tzid, wall, zones, floating),
                None => resolve(floating.name(), wall, zones, floating),
            }))
        })
        .collect()
}

fn utc(wall: DateTime) -> Zoned {
    Zoned::utc(Instant(wall.wall_seconds()))
}

/// The instant of a wall clock in a zone the file names, which may be a
/// path (`/mozilla.org/20050126_1/Europe/Berlin`) or one nobody knows: the
/// file's floating zone then, and UTC if that isn't known either.
fn resolve(tzid: &str, wall: DateTime, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Zoned {
    let segments: Vec<&str> = tzid.trim_matches('/').split('/').collect();
    let mut names = vec![tzid.to_string()];
    if tzid.starts_with('/') && segments.len() >= 2 {
        names.push(segments[segments.len() - 2..].join("/"));
        names.push(segments[segments.len() - 1].to_string());
    }
    names
        .iter()
        .find_map(|name| zones.at_local(&Zone::new(name.as_str()), wall))
        .or_else(|| zones.at_local(floating, wall))
        .unwrap_or_else(|| utc(wall))
}

/// `20261211`.
pub fn basic_date(text: &str) -> Option<Date> {
    if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Date::new(text[..4].parse().ok()?, text[4..6].parse().ok()?, text[6..8].parse().ok()?)
}

/// `20261211T120000`, with or without a `Z`; a date alone is its midnight.
pub fn basic_date_time(text: &str) -> Option<DateTime> {
    let text = text.trim_end_matches(['Z', 'z']);
    let (date, clock) = match text.split_once(['T', 't']) {
        Some((date, clock)) => (date, Some(clock)),
        None => (text, None),
    };
    let date = basic_date(date)?;
    let time = match clock {
        Some(clock) if clock.len() == 6 && clock.bytes().all(|b| b.is_ascii_digit()) => {
            TimeOfDay::new(clock[..2].parse().ok()?, clock[2..4].parse().ok()?, clock[4..6].parse().ok()?)?
        }
        Some(_) => return None,
        None => TimeOfDay::MIDNIGHT,
    };
    Some(DateTime::new(date, time))
}

/// `+0100`, `-0500`, `+013000`.
pub fn utc_offset(text: &str) -> Option<Offset> {
    let text = text.trim();
    let digits = text.get(1..)?;
    let hhmm = match digits.len() {
        4 => digits,
        6 => &digits[..4],
        _ => return None,
    };
    format!("{}{hhmm}", &text[..1]).parse().ok()
}

/// `PT1H30M`, `P1D`, `P2W`, `-PT15M`.
pub fn duration_of(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let rest = rest.strip_prefix('P')?;
    let (mut seconds, mut number, mut in_time) = (0_i64, String::new(), false);
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => number.push(c),
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                seconds += n * match (unit, in_time) {
                    ('W', false) => 7 * 86_400,
                    ('D', false) => 86_400,
                    ('H', true) => 3_600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    number.is_empty().then_some(Duration(sign * seconds))
}

/// Put a UID's `VEVENT`s together: the series, and the meetings of it that
/// are changed or cancelled.
fn resource(uid: String, parts: Vec<Part>, zones: &Layered<'_, impl Zones>, origin: &Origin) -> Result<Resource, IcalError> {
    let (changed, series): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|part| part.replaces.is_some());
    if series.len() > 1 {
        return Err(IcalError::TwoSeries { uid });
    }
    let outside = |extra: Vec<(String, String)>| Outside {
        integration: origin.integration.clone(),
        calendar: origin.calendar.clone(),
        href: origin.href.clone(),
        etag: origin.etag.clone(),
        uid: uid.clone(),
        extra,
    };
    let series_id = EventId(uid.clone());
    let series_zone = series.first().and_then(|part| match &part.event.when {
        When::Timed { start, .. } => Some(start.zone.clone()),
        When::AllDay { .. } => None,
    });

    let mut master = series.into_iter().next().map(|part| {
        let mut event = part.event;
        event.id = series_id.clone();
        event.outside = Some(outside(part.extra));
        let except: Vec<Date> = part
            .except
            .iter()
            .map(|moment| moment.date_in(series_zone.as_ref(), zones))
            .collect();
        event.except = except.into_iter().collect::<BTreeSet<_>>();
        event
    });

    let mut overrides: Vec<Event> = Vec::new();
    for part in changed {
        let (moment, line) = part.replaces.expect("partitioned by it");
        let date = moment.date_in(series_zone.as_ref(), zones);
        match master.as_mut() {
            Some(master) if part.cancelled => {
                master.except.insert(date);
            }
            Some(_) => {
                let mut event = part.event;
                event.id = EventId::occurrence(&series_id, date);
                event.of = Some(Replaces {
                    series: series_id.clone(),
                    occurrence: date,
                });
                event.outside = Some(outside(part.extra));
                overrides.push(event);
            }
            // The series isn't in this file (an invitation to one meeting):
            // a one-off event that remembers what it replaces, for the way back.
            None => {
                let mut event = part.event;
                event.id = EventId::occurrence(&series_id, date);
                let mut extra = vec![line];
                extra.extend(part.extra);
                event.outside = Some(outside(extra));
                overrides.push(event);
            }
        }
    }
    overrides.sort_by_key(|event| event.id.clone());
    let mut events: Vec<Event> = master.into_iter().collect();
    events.extend(overrides);
    Ok(Resource { uid, events })
}
