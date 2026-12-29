//! The extra dates of a series (`RDATE`): the meetings its rule doesn't
//! give, like the one more rehearsal before the concert.
//!
//! An event has no field for them, and needs none: each is a meeting of the
//! series that stands on its own (`Event::of`), at its own time, saying what
//! the series says. It shows, moves and is deleted like any changed meeting.
//! The line itself stays with the series as it was written, so a meeting that
//! still says just what the series does is not written again beside it.

use std::collections::{BTreeMap, BTreeSet};

use event::{Event, EventId, Outside, Recurrence, Replaces};
use time::{Date, DateTime, Instant, When, Zone, Zoned, Zones};

use crate::{
    lines::{is_property, param_in},
    read::{basic_date, basic_date_time, duration_of, in_calendar},
};

/// The most of them shown. A file that spells a whole series out this way
/// keeps the rest for the way back.
const MOST: usize = 400;

/// Whether a kept property is about the series as a whole: a meeting of it
/// can't say it too.
pub fn is_the_series_own(name: &str) -> bool {
    ["RDATE", "EXDATE", "RRULE", "EXRULE"].iter().any(|own| is_property(name, own))
}

/// Whether the series has extra dates at all.
pub fn has_dates(series: &Event) -> bool {
    lines(series).next().is_some()
}

fn lines(series: &Event) -> impl Iterator<Item = &(String, String)> {
    series
        .outside
        .iter()
        .flat_map(|outside| &outside.extra)
        .filter(|(name, _)| is_property(name, "RDATE"))
}

/// The extra dates of `series`, left out or not, and when each is: by the
/// day on the series' wall. A day its rule gives anyway is no extra one.
pub fn dates(series: &Event, zones: &impl Zones) -> BTreeMap<Date, When> {
    let first = series.when.start_date();
    let rule = series
        .recurrence
        .as_ref()
        .and_then(Recurrence::rule)
        .map(|rule| rule.read_for(&series.when, zones));
    let mut found = BTreeMap::new();
    for (name, value) in lines(series) {
        let zone = param_in(name, "TZID").map(Zone::new);
        for when in value
            .split(',')
            .filter_map(|text| placed(&series.when, text.trim(), zone.as_ref(), zones))
        {
            let date = when.start_date();
            let given = date == first || rule.as_ref().is_some_and(|rule| rule.falls_on(first, date));
            if !given && found.len() < MOST {
                found.entry(date).or_insert(when);
            }
        }
    }
    found
}

/// The extra dates of `series` as meetings of their own, without the ones
/// left out.
pub fn meetings(series: &Event, zones: &impl Zones) -> Vec<Event> {
    dates(series, zones)
        .into_iter()
        .filter(|(date, _)| !series.except.contains(date))
        .map(|(date, when)| Event {
            id: EventId::occurrence(&series.id, date),
            when,
            recurrence: None,
            except: BTreeSet::new(),
            of: Some(Replaces {
                series: series.id.clone(),
                occurrence: date,
            }),
            outside: series.outside.as_ref().map(for_one_meeting),
            history: Vec::new(),
            ..series.clone()
        })
        .collect()
}

/// What a series is known by outside, as one meeting of it has it.
fn for_one_meeting(series: &Outside) -> Outside {
    Outside {
        extra: series.extra.iter().filter(|(name, _)| !is_the_series_own(name)).cloned().collect(),
        ..series.clone()
    }
}

/// `series` (the time of one) at the moment an `RDATE` names: a date, a time
/// in `zone` (none: the series' own) or in UTC, or a `start/end` or
/// `start/length` of its own.
fn placed(series: &When, text: &str, zone: Option<&Zone>, zones: &impl Zones) -> Option<When> {
    let (text, period) = text.split_once('/').map_or((text, None), |(start, period)| (start, Some(period)));
    let (start, end) = match series {
        When::AllDay { days, .. } => {
            return Some(When::AllDay {
                first: basic_date(text.get(..8)?)?,
                days: *days,
            });
        }
        When::Timed { start, end } => (start, end),
    };
    let moment = |text: &str| {
        let wall = basic_date_time(text)?;
        Some(if text.ends_with(['Z', 'z']) {
            Instant(wall.wall_seconds())
        } else if text.contains(['T', 't']) {
            at_wall(start, zone, wall, zones)
        } else {
            at_wall(start, None, DateTime::new(wall.date, start.local().time), zones)
        })
    };
    let from = moment(text)?;
    let to = match period {
        Some(period) => match duration_of(period) {
            Some(length) => from.plus(length),
            None => moment(period)?,
        },
        None => from.plus(start.instant.until(end.instant)),
    };
    When::timed(in_zone_of(start, from, zones)?, in_zone_of(end, to, zones)?)
}

/// The moment of a wall clock in `zone`, or in the zone of `start`. One
/// nobody here knows keeps the offset `start` has.
fn at_wall(start: &Zoned, zone: Option<&Zone>, wall: DateTime, zones: &impl Zones) -> Instant {
    zones
        .at_local(zone.unwrap_or(&start.zone), wall)
        .map_or_else(|| Instant(wall.wall_seconds() - i64::from(start.offset.0)), |there| there.instant)
}

/// `at` as the zone of `like` reads it; none outside the calendar.
fn in_zone_of(like: &Zoned, at: Instant, zones: &impl Zones) -> Option<Zoned> {
    in_calendar(
        zones
            .zoned(&like.zone, at)
            .unwrap_or_else(|| Zoned::new(at, like.zone.clone(), like.offset)),
    )
}
