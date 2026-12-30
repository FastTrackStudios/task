//! iCalendar to events.

use std::collections::BTreeSet;

use event::{Event, EventId, Outside, Recurrence, Replaces};
use icalendar::parser::{Component as Node, Property, read_calendar, unfold};
use time::{Date, DateTime, Duration, Instant, Offset, TimeOfDay, When, Zone, Zoned, Zones};

use crate::{
    IcalError, Origin, Reading, Resource, added,
    lines::{component_lines, name_with_zone, raw_value},
    zones::Layered,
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
    let events: Vec<&Node<'_>> = calendar.components.iter().filter(|node| node.name.as_str() == "VEVENT").collect();
    let zones = Layered::new(reading.zones, &timezones, year_of(&events));

    // One resource per UID, in the order each first appears.
    let mut groups: Vec<(String, Vec<Part>)> = Vec::new();
    for node in events {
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

/// The year a file is about: the latest one its events start in or were
/// written in. The rules it gives a zone are that year's.
fn year_of(events: &[&Node<'_>]) -> i32 {
    events
        .iter()
        .flat_map(|node| [find(node, "DTSTART"), find(node, "DTSTAMP")])
        .flatten()
        .filter_map(|property| property.val.as_str().get(..4)?.parse().ok())
        .max()
        .unwrap_or_default()
}

/// One `VEVENT`, read, not yet placed in its series.
struct Part {
    event: Event,
    extra: Vec<(String, String)>,
    replaces: Option<Replaced>,
    cancelled: bool,
    except: Vec<Moment>,
}

/// `RECURRENCE-ID`: the meeting of a series that a `VEVENT` stands for.
struct Replaced {
    at: Moment,
    /// Whether it stands for every later one too (`RANGE=THISANDFUTURE`).
    ranged: bool,
    /// The line as it was written.
    line: (String, String),
}

/// A date, or an instant in a zone: what `DTSTART` and its kin say.
#[derive(Debug, Clone)]
enum Moment {
    Day(Date),
    At(Zoned),
}

impl Moment {
    /// The date on the wall of `zone` (the series' own), if there is one.
    fn date_in(&self, zone: Option<&Zone>, zones: &impl Zones) -> Date {
        match self {
            Moment::Day(date) => *date,
            Moment::At(at) => zone
                .and_then(|zone| zones.zoned(zone, at.instant))
                .map_or_else(|| at.date(), |at| at.date()),
        }
    }

    /// What tells two meetings of one day apart: `T1900`.
    fn time_of_day(&self) -> String {
        match self {
            Moment::Day(_) => String::new(),
            Moment::At(at) => {
                let time = at.local().time;
                format!("T{:02}{:02}", time.hour(), time.minute())
            }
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
        Some(property) => Some(Replaced {
            at: moments(property, zones, floating)?
                .into_iter()
                .next()
                .ok_or_else(|| bad(property))?,
            ranged: param(property, "RANGE").is_some(),
            line: kept(property, zones),
        }),
        None => None,
    };
    let cancelled = find(node, "STATUS").is_some_and(|status| status.val.as_str().trim().eq_ignore_ascii_case("CANCELLED"));
    Ok(Part {
        event,
        extra: extra(node, zones),
        replaces,
        cancelled,
        except,
    })
}

/// What a `VEVENT` says that an [`Event`] has no place for: properties,
/// nested components, and the rules of a zone only the file knows.
fn extra(node: &Node<'_>, zones: &Layered<'_, impl Zones>) -> Vec<(String, String)> {
    let mut extra = Vec::new();
    let mut seen_rule = false;
    for property in &node.properties {
        let name = property.name.as_str().to_ascii_uppercase();
        // Only the first of two rules is the event's.
        let modeled = MODELED.contains(&name.as_str()) && !(name == "RRULE" && std::mem::replace(&mut seen_rule, true));
        if !modeled {
            extra.push(kept(property, zones));
        }
    }
    for component in &node.components {
        extra.push((format!("BEGIN:{}", component.name.as_str()), component_lines(component).join("\n")));
    }
    let used: BTreeSet<Zone> = node
        .properties
        .iter()
        .filter_map(|property| zones.named(param(property, "TZID")?))
        .collect();
    for rules in used.iter().filter_map(|zone| zones.only_here(zone)) {
        extra.push(("BEGIN:VTIMEZONE".to_string(), rules.to_string()));
    }
    extra
}

/// A property as it was written, its zone under the name the event's own
/// times have.
fn kept(property: &Property<'_>, zones: &Layered<'_, impl Zones>) -> (String, String) {
    let zone = |tzid: &str| zones.named(tzid).map(|zone| zone.name().to_string());
    (name_with_zone(property.name.as_str(), &property.params, zone), raw_value(property))
}

fn when(node: &Node<'_>, start_property: &Property<'_>, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Result<When, IcalError> {
    let start_at = moments(start_property, zones, floating)?
        .into_iter()
        .next()
        .ok_or_else(|| bad(start_property))?;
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
                    .or_else(|| Some(start.plus(length)))
                    .and_then(in_calendar)
                    .ok_or_else(|| bad(start_property))?,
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
            let at = match tzid {
                _ if text.ends_with(['Z', 'z']) => utc(wall),
                Some(tzid) => resolve(tzid, wall, zones, floating),
                None => resolve(floating.name(), wall, zones, floating),
            };
            in_calendar(at).map(Moment::At).ok_or_else(|| bad(property))
        })
        .collect()
}

fn utc(wall: DateTime) -> Zoned {
    Zoned::utc(Instant(wall.wall_seconds()))
}

/// The instant of a wall clock in a zone the file names, or in the file's
/// floating zone when nobody knows it, and in UTC if that isn't known either.
fn resolve(tzid: &str, wall: DateTime, zones: &Layered<'_, impl Zones>, floating: &Zone) -> Zoned {
    zones
        .named(tzid)
        .and_then(|zone| zones.at_local(&zone, wall))
        .or_else(|| zones.at_local(floating, wall))
        .unwrap_or_else(|| utc(wall))
}

/// `at`, if both UTC and its own zone have a date for it: an hour before the
/// year 1 or after the year 9999 has none, and couldn't be shown or written.
pub fn in_calendar(at: Zoned) -> Option<Zoned> {
    at.instant.utc()?;
    DateTime::from_wall_seconds(at.instant.0 + i64::from(at.offset.0))?;
    Some(at)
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

/// `PT1H30M`, `P1D`, `P2W`, `-PT15M`. None for one longer than the calendar.
pub fn duration_of(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let rest = rest.strip_prefix('P')?;
    const LONGEST: i64 = 10_000 * 366 * 86_400;
    let (mut seconds, mut number, mut in_time) = (0_i64, String::new(), false);
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => number.push(c),
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                let unit = match (unit, in_time) {
                    ('W', false) => 7 * 86_400,
                    ('D', false) => 86_400,
                    ('H', true) => 3_600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                seconds = seconds.checked_add(n.checked_mul(unit)?).filter(|seconds| *seconds <= LONGEST)?;
            }
        }
    }
    number.is_empty().then_some(Duration(sign * seconds))
}

/// Put a UID's `VEVENT`s together: the series, and the meetings of it that
/// are changed or cancelled.
fn resource(uid: String, parts: Vec<Part>, zones: &Layered<'_, impl Zones>, origin: &Origin) -> Result<Resource, IcalError> {
    let (changed, mut series): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|part| part.replaces.is_some());
    if series.len() > 1 {
        return Err(IcalError::TwoSeries { uid });
    }
    let outside = Outside {
        integration: origin.integration.clone(),
        calendar: origin.calendar.clone(),
        href: origin.href.clone(),
        etag: origin.etag.clone(),
        uid: uid.clone(),
        extra: Vec::new(),
    };
    let events = match series.pop() {
        Some(series) => with_its_meetings(series, changed, zones, &outside),
        None => without_a_series(changed, zones, &outside),
    };
    Ok(Resource { uid, events })
}

/// The series (or the one-off) of a file, then its changed meetings and its
/// extra dates. A cancelled meeting is a date left out.
fn with_its_meetings(part: Part, changed: Vec<Part>, zones: &impl Zones, outside: &Outside) -> Vec<Event> {
    let mut series = part.event;
    series.id = EventId(outside.uid.clone());
    let zone = match &series.when {
        When::Timed { start, .. } => Some(start.zone.clone()),
        When::AllDay { .. } => None,
    };
    let date_of = |moment: &Moment| moment.date_in(zone.as_ref(), zones);
    series.except = part.except.iter().map(date_of).collect();
    series.tombstone = part.cancelled.then(|| cancelled_at(&series, &part.extra));
    series.outside = Some(with_extra(outside, part.extra));

    let mut meetings: Vec<Event> = Vec::new();
    for part in changed {
        let replaced = part.replaces.expect("partitioned by it");
        let date = date_of(&replaced.at);
        if part.cancelled {
            series.except.insert(date);
            continue;
        }
        let mut extra = part.extra;
        if replaced.ranged {
            extra.push(replaced.line);
        }
        meetings.push(Event {
            id: EventId::occurrence(&series.id, date),
            of: Some(Replaces {
                series: series.id.clone(),
                occurrence: date,
            }),
            outside: Some(with_extra(outside, extra)),
            tombstone: series.tombstone,
            ..part.event
        });
    }
    for meeting in added::meetings(&series, zones) {
        if !meetings.iter().any(|event| event.of == meeting.of) {
            meetings.push(meeting);
        }
    }
    meetings.sort_by_key(|event| event.id.clone());
    meetings.insert(0, series);
    meetings
}

/// Meetings of a series that isn't in the file (invitations to some of
/// somebody else's): each an event of its own, with an id of its own, that
/// remembers which meeting it is for the way back. The first stands where the
/// series would, and the others are told apart from it by their date.
fn without_a_series(parts: Vec<Part>, zones: &impl Zones, outside: &Outside) -> Vec<Event> {
    let series = EventId(outside.uid.clone());
    let mut events: Vec<Event> = Vec::new();
    for part in parts {
        let replaced = part.replaces.expect("partitioned by it");
        let date = replaced.at.date_in(None, zones);
        let mut id = EventId::occurrence(&series, date);
        if events.iter().any(|event| event.id == id) {
            id = EventId(format!("{id}{}", replaced.at.time_of_day()));
        }
        let tombstone = part.cancelled.then(|| cancelled_at(&part.event, &part.extra));
        let mut extra = vec![replaced.line];
        extra.extend(part.extra);
        events.push(Event {
            id,
            of: Some(Replaces {
                series: series.clone(),
                occurrence: date,
            }),
            outside: Some(with_extra(outside, extra)),
            tombstone,
            ..part.event
        });
    }
    // One that still takes place leads, if any does.
    events.sort_by_key(|event| (event.tombstone.is_some(), event.id.clone()));
    if let Some(first) = events.first_mut() {
        first.of = None;
    }
    events
}

fn with_extra(outside: &Outside, extra: Vec<(String, String)>) -> Outside {
    Outside { extra, ..outside.clone() }
}

/// When a cancelled event was cancelled, as far as its file says: when it was
/// last changed, else when it was to start.
fn cancelled_at(event: &Event, extra: &[(String, String)]) -> Instant {
    extra
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("LAST-MODIFIED"))
        .and_then(|(_, value)| crate::parse_utc(value))
        .unwrap_or_else(|| match &event.when {
            When::Timed { start, .. } => start.instant,
            When::AllDay { first, .. } => Instant(first.days_since_epoch() * 86_400),
        })
}
