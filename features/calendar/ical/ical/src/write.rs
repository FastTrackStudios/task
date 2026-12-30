//! Events to iCalendar.

use std::collections::BTreeMap;

use event::{Calendar, Event};
use time::{Date, Instant, Offset, When, Zone, Zoned, Zones};

use crate::{
    IcalError, Writing,
    lines::{escape_text, folded, quote_param},
    zones::{basic, write as vtimezone},
};

/// The zones a calendar's moments are written in, with those moments: each
/// needs a `VTIMEZONE`.
#[derive(Default)]
struct Used(BTreeMap<Zone, Vec<Zoned>>);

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

    let mut used = Used::default();
    let mut body = String::new();
    // The series first, then its changed meetings, whatever order they came in.
    let mut ordered: Vec<&Event> = events.iter().collect();
    ordered.sort_by_key(|event| (event.of.is_some(), event.id.clone()));
    for event in ordered {
        vevent(&mut body, event, &uid, &calendar, writing, &mut used)?;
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
    for (zone, samples) in &used.0 {
        out.push_str(&vtimezone(writing.zones, zone, samples));
    }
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

fn vevent<Z: Zones>(
    out: &mut String,
    event: &Event,
    uid: &str,
    calendar: &Calendar,
    writing: &Writing<'_, Z>,
    used: &mut Used,
) -> Result<(), IcalError> {
    let mut line = |text: String| out.push_str(&folded(&text));
    line("BEGIN:VEVENT".into());
    line(format!("UID:{}", escape_text(uid)));
    line(format!("DTSTAMP:{}", basic_utc(writing.stamp)));
    line(format!("SUMMARY:{}", escape_text(&event.title)));
    match &event.when {
        When::AllDay { first, .. } => {
            line(format!("DTSTART;VALUE=DATE:{}", day(*first)));
            line(format!("DTEND;VALUE=DATE:{}", day(event.when.end_date())));
        }
        When::Timed { start, end } => {
            line(moment("DTSTART", start, used));
            line(moment("DTEND", end, used));
        }
    }
    if let Some(recurrence) = &event.recurrence {
        // As it was written, unless its end isn't one other calendars can
        // read: a phone takes a bare date for that day's midnight, and leaves
        // out the last meeting.
        let ended = recurrence
            .rule()
            .map(|rule| (rule, rule.written_for(&event.when, writing.zones)))
            .filter(|(rule, written)| written != *rule);
        let rule = ended.map_or_else(|| recurrence.raw().to_string(), |(_, written)| written.to_string());
        line(format!("RRULE:{rule}"));
    }
    if event.is_recurring() && !event.except.is_empty() {
        match &event.when {
            When::AllDay { .. } => {
                let dates: Vec<String> = event.except.iter().map(|date| day(*date)).collect();
                line(format!("EXDATE;VALUE=DATE:{}", dates.join(",")));
            }
            When::Timed { .. } => {
                // Each left-out meeting, at the series' time on its day.
                let at = calendar.exdates(writing.zones, &event.id);
                if let Some(first) = at.first() {
                    let (name, _) = split(moment("EXDATE", first, used));
                    let values: Vec<String> = at.iter().map(|at| split(moment("EXDATE", at, used)).1).collect();
                    line(format!("{name}:{}", values.join(",")));
                }
            }
        }
    }
    if let Some(of) = &event.of {
        // A meeting of an all-day series has no time to name.
        if calendar.get(&of.series).is_some_and(|series| series.when.is_all_day()) {
            line(format!("RECURRENCE-ID;VALUE=DATE:{}", day(of.occurrence)));
        } else {
            let at = calendar
                .recurrence_id(writing.zones, &event.id)
                .ok_or_else(|| IcalError::SeriesMissing {
                    id: event.id.0.clone(),
                    series: of.series.0.clone(),
                })?;
            line(moment("RECURRENCE-ID", &at, used));
        }
    }
    if !event.place.is_empty() {
        line(format!("LOCATION:{}", escape_text(&event.place)));
    }
    if !event.notes.is_empty() {
        line(format!("DESCRIPTION:{}", escape_text(&event.notes)));
    }
    if let Some(outside) = &event.outside {
        for (name, value) in &outside.extra {
            match name.strip_prefix("BEGIN:") {
                Some(component) => {
                    line(format!("BEGIN:{component}"));
                    for inner in value.split('\n').filter(|inner| !inner.is_empty()) {
                        line(inner.to_string());
                    }
                    line(format!("END:{component}"));
                }
                None => line(format!("{name}:{value}")),
            }
        }
    }
    line("END:VEVENT".into());
    Ok(())
}

/// `DTSTART;TZID=America/New_York:20261211T120000`, or in UTC
/// `DTSTART:20261211T170000Z`. A zone that is only an offset has no name a
/// file could use, so it is written in UTC.
fn moment(name: &str, at: &Zoned, used: &mut Used) -> String {
    if at.zone.fixed_offset().is_some() {
        let utc = Zoned::utc(at.instant);
        return format!("{name}:{}Z", basic(utc.local()));
    }
    used.0.entry(at.zone.clone()).or_default().push(at.clone());
    format!("{name};TZID={}:{}", quote_param(at.zone.name()), basic(at.local()))
}

/// A `name;params:value` line as its name and its value.
fn split(line: String) -> (String, String) {
    let (name, value) = line.split_once(':').expect("a content line has a colon");
    (name.to_string(), value.to_string())
}

fn day(date: Date) -> String {
    format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
}

pub fn basic_utc(at: Instant) -> String {
    format!("{}Z", basic(Zoned::new(at, Zone::utc(), Offset::UTC).local()))
}
