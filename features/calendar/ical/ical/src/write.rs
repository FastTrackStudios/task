//! Events to iCalendar.

use std::collections::BTreeMap;

use event::{Calendar, Event, EventId, Recurrence};
use time::{Date, Instant, Offset, When, Zone, Zoned, Zones};

use crate::{
    IcalError, Writing, added,
    lines::{escape_text, folded, is_property, param_in, quote_param},
    read::basic_date_time,
    zones::{basic, is_of, write as vtimezone},
};

/// The zones a calendar's moments are written in, each of which needs a
/// `VTIMEZONE`.
#[derive(Default)]
struct Used {
    /// With the moments written in it.
    zones: BTreeMap<Zone, Vec<Zoned>>,
    /// The rules kept with an event, of a zone only its file knew.
    kept: Vec<String>,
}

impl Used {
    fn see(&mut self, at: &Zoned) {
        self.zones.entry(at.zone.clone()).or_default().push(at.clone());
    }

    /// A property that goes out as it came may name a zone too
    /// (`RDATE;TZID=Europe/Berlin:20261212T100000`).
    fn see_kept(&mut self, name: &str, value: &str, zones: &impl Zones) {
        let Some(zone) = param_in(name, "TZID").map(Zone::new) else {
            return;
        };
        let moments = value
            .split([',', '/'])
            .filter_map(|text| zones.at_local(&zone, basic_date_time(text.trim())?));
        self.zones.entry(zone.clone()).or_default().extend(moments);
    }

    fn written(&self, zones: &impl Zones) -> String {
        let mut out = String::new();
        for (zone, samples) in &self.zones {
            let kept = self.kept.iter().find(|lines| is_of(lines, zone)).map(String::as_str);
            // A zone nobody can say anything of is better left without.
            if kept.is_some() || !samples.is_empty() {
                out.push_str(&vtimezone(zones, zone, samples, kept));
            }
        }
        out
    }
}

pub fn render<Z: Zones>(events: &[Event], writing: &Writing<'_, Z>) -> Result<String, IcalError> {
    let first = events.first().ok_or(IcalError::NothingToWrite)?;
    let calendar = Calendar::from_events(events.iter().cloned());
    let uid = uid_of(first, &calendar);
    if let Some(other) = events.iter().find(|event| uid_of(event, &calendar) != uid) {
        return Err(IcalError::MoreThanOneUid {
            first: uid,
            second: uid_of(other, &calendar),
        });
    }

    let given = extra_dates(&calendar, writing.zones);
    let mut used = Used::default();
    let mut body = String::new();
    // The series first, then its changed meetings, whatever order they came in.
    let mut ordered: Vec<&Event> = events.iter().collect();
    ordered.sort_by_key(|event| (event.of.is_some(), event.id.clone()));
    for event in ordered {
        if says_what_its_series_does(event, &given, &calendar) {
            continue;
        }
        for line in vevent(event, &uid, &calendar, writing, &mut used)? {
            body.push_str(&folded(&line));
        }
    }

    let mut out = String::new();
    for line in [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//FastTrackStudios//Task//EN",
        "CALSCALE:GREGORIAN",
    ] {
        out.push_str(&folded(line));
    }
    out.push_str(&used.written(writing.zones));
    out.push_str(&body);
    out.push_str("END:VCALENDAR\r\n");
    Ok(out)
}

/// The `UID` an event is written under: its own outside identity's, else
/// that of the series it is a meeting of, else its id.
fn uid_of(event: &Event, calendar: &Calendar) -> String {
    if let Some(outside) = &event.outside {
        return outside.uid.clone();
    }
    match event.of.as_ref().and_then(|of| calendar.get(&of.series)) {
        Some(series) => uid_of(series, calendar),
        None => event.id.0.clone(),
    }
}

/// The meetings the `RDATE`s of each series give, by the series and the day.
fn extra_dates(calendar: &Calendar, zones: &impl Zones) -> BTreeMap<(EventId, Date), Event> {
    calendar
        .iter()
        .filter(|event| event.of.is_none())
        .flat_map(|series| added::meetings(series, zones))
        .filter_map(|meeting| {
            let of = meeting.of.clone()?;
            Some(((of.series, of.occurrence), meeting))
        })
        .collect()
}

/// Whether an event is an extra date of its series and nothing more: the
/// series' own `RDATE` says it already.
fn says_what_its_series_does(event: &Event, given: &BTreeMap<(EventId, Date), Event>, calendar: &Calendar) -> bool {
    event
        .of
        .as_ref()
        .and_then(|of| given.get(&(of.series.clone(), of.occurrence)))
        .is_some_and(|given| {
            event.title == given.title
                && event.when == given.when
                && event.place == given.place
                && event.notes == given.notes
                && extra(event, calendar) == extra(given, calendar)
        })
}

/// The lines of one event.
fn vevent<Z: Zones>(
    event: &Event,
    uid: &str,
    calendar: &Calendar,
    writing: &Writing<'_, Z>,
    used: &mut Used,
) -> Result<Vec<String>, IcalError> {
    let mut lines = vec![
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", escape_text(uid)),
        format!("DTSTAMP:{}", basic_utc(writing.stamp)),
        format!("SUMMARY:{}", escape_text(&event.title)),
    ];
    lines.extend(start_and_end(&event.when, used));
    if let Some(recurrence) = &event.recurrence {
        lines.push(format!("RRULE:{}", rule(recurrence, &event.when, writing.zones)));
    }
    lines.extend(left_out(event, calendar, writing.zones, used));
    lines.extend(recurrence_id(event, calendar, writing.zones, used)?);
    if !event.place.is_empty() {
        lines.push(format!("LOCATION:{}", escape_text(&event.place)));
    }
    if !event.notes.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape_text(&event.notes)));
    }
    for (name, value) in extra(event, calendar) {
        match name.strip_prefix("BEGIN:") {
            Some("VTIMEZONE") => used.kept.push(value.clone()),
            Some(component) => {
                lines.push(format!("BEGIN:{component}"));
                lines.extend(value.split('\n').filter(|inner| !inner.is_empty()).map(str::to_string));
                lines.push(format!("END:{component}"));
            }
            None => {
                used.see_kept(name, value, writing.zones);
                lines.push(format!("{name}:{value}"));
            }
        }
    }
    lines.push("END:VEVENT".to_string());
    Ok(lines)
}

fn start_and_end(when: &When, used: &mut Used) -> [String; 2] {
    match when {
        When::AllDay { first, .. } => [
            format!("DTSTART;VALUE=DATE:{}", day(*first)),
            format!("DTEND;VALUE=DATE:{}", day(when.end_date())),
        ],
        When::Timed { start, end } => [line(moment("DTSTART", start, used)), line(moment("DTEND", end, used))],
    }
}

/// The rule as it was written, but for an end that another calendar would
/// read a day early: a series with a time ends at a moment, not on a date.
fn rule(recurrence: &Recurrence, when: &When, zones: &impl Zones) -> String {
    match recurrence.rule().map(|rule| (rule, rule.written_for(when, zones))) {
        Some((rule, written)) if written != *rule => written.to_string(),
        _ => recurrence.raw().to_string(),
    }
}

/// `EXDATE`: each meeting left out, at the time it would have been.
fn left_out(series: &Event, calendar: &Calendar, zones: &impl Zones, used: &mut Used) -> Option<String> {
    if series.except.is_empty() || !(series.is_recurring() || added::has_dates(series)) {
        return None;
    }
    if series.when.is_all_day() {
        let days: Vec<String> = series.except.iter().map(|date| day(*date)).collect();
        return Some(format!("EXDATE;VALUE=DATE:{}", days.join(",")));
    }
    let extra = added::dates(series, zones);
    let (names, values): (Vec<String>, Vec<String>) = series
        .except
        .iter()
        .zip(calendar.exdates(zones, &series.id))
        .map(|(date, at)| moment("EXDATE", extra.get(date).and_then(start_of).unwrap_or(&at), used))
        .unzip();
    Some(line((names.into_iter().next()?, values.join(","))))
}

/// `RECURRENCE-ID`: which meeting of its series an event stands for.
fn recurrence_id(event: &Event, calendar: &Calendar, zones: &impl Zones, used: &mut Used) -> Result<Option<String>, IcalError> {
    let Some(of) = &event.of else { return Ok(None) };
    let kept = kept_recurrence_id(event);
    let series = calendar.get(&of.series).filter(|series| kept_recurrence_id(series).is_none());
    let missing = || IcalError::SeriesMissing {
        id: event.id.0.clone(),
        series: of.series.0.clone(),
    };
    let Some(series) = series else {
        // One of several meetings of somebody else's series: as it came.
        let (name, value) = kept.ok_or_else(missing)?;
        used.see_kept(name, value, zones);
        return Ok(Some(format!("{name}:{value}")));
    };
    let name = if kept.is_some_and(|(name, _)| param_in(name, "RANGE").is_some()) {
        "RECURRENCE-ID;RANGE=THISANDFUTURE"
    } else {
        "RECURRENCE-ID"
    };
    // A meeting of an all-day series has no time to name.
    if series.when.is_all_day() {
        return Ok(Some(format!("{name};VALUE=DATE:{}", day(of.occurrence))));
    }
    let extra = added::dates(series, zones);
    let at = match extra.get(&of.occurrence).and_then(start_of) {
        Some(at) => at.clone(),
        None => calendar.recurrence_id(zones, &event.id).ok_or_else(missing)?,
    };
    Ok(Some(line(moment(name, &at, used))))
}

/// The `RECURRENCE-ID` an event keeps as it came: its series isn't here, or
/// it stands for every later meeting too.
fn kept_recurrence_id(event: &Event) -> Option<&(String, String)> {
    let outside = event.outside.as_ref()?;
    outside.extra.iter().find(|(name, _)| is_property(name, "RECURRENCE-ID"))
}

/// What came with an event that Task has no place for. A meeting changed
/// here has nothing of its own yet: the guests, the organizer and the alarms
/// are its series'.
fn extra<'a>(event: &'a Event, calendar: &'a Calendar) -> Vec<&'a (String, String)> {
    let series = event.of.as_ref().and_then(|of| calendar.get(&of.series));
    let outside = event.outside.as_ref().or_else(|| series?.outside.as_ref());
    outside
        .into_iter()
        .flat_map(|outside| &outside.extra)
        .filter(|(name, _)| event.of.is_none() || !(added::is_the_series_own(name) || is_property(name, "RECURRENCE-ID")))
        .collect()
}

fn start_of(when: &When) -> Option<&Zoned> {
    match when {
        When::Timed { start, .. } => Some(start),
        When::AllDay { .. } => None,
    }
}

/// `DTSTART;TZID=America/New_York` and `20261211T120000`, or in UTC `DTSTART`
/// and `20261211T170000Z`. A zone that is only an offset has no name a file
/// could use, so it is written in UTC.
fn moment(name: &str, at: &Zoned, used: &mut Used) -> (String, String) {
    if at.zone.fixed_offset().is_some() {
        return (name.to_string(), basic_utc(at.instant));
    }
    used.see(at);
    (format!("{name};TZID={}", quote_param(at.zone.name())), basic(at.local()))
}

fn line((name, value): (String, String)) -> String {
    format!("{name}:{value}")
}

fn day(date: Date) -> String {
    format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
}

pub fn basic_utc(at: Instant) -> String {
    format!("{}Z", basic(Zoned::new(at, Zone::utc(), Offset::UTC).local()))
}
