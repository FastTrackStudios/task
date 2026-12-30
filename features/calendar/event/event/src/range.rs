//! What shows between two instants: stored one-offs, a series laid out
//! meeting by meeting, one meeting moved. Drive's `calendar(from, to)`,
//! extended to timed events and zones.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, DateTime, Instant, Interval, Offset, When, Zone, Zoned, Zones};

use crate::{Calendar, Event, EventId, Outside};

/// What to show: the stretch of time (start in, end out), the zone the
/// person looks at it in (what an all-day event's days mean), and whether
/// events removed on the outside calendar still show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Window {
    pub from: Instant,
    pub to: Instant,
    pub zone: Zone,
    #[serde(default)]
    pub include_tombstoned: bool,
}

impl Window {
    pub fn new(from: Instant, to: Instant, zone: Zone) -> Window {
        Window {
            from,
            to,
            zone,
            include_tombstoned: false,
        }
    }

    fn interval(&self) -> Interval {
        Interval {
            start: self.from,
            end: self.to.max(self.from),
        }
    }
}

/// One thing in the range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Shown {
    /// What to open or change: the stored event's id; for a meeting laid out
    /// from a series, `series@date`.
    pub id: EventId,
    /// For a meeting of a series (laid out, or a stored override): the series…
    pub series: Option<EventId>,
    /// …and the date of the original meeting.
    pub occurrence: Option<Date>,
    /// Laid out from a rule, not stored. To change just this one, send an
    /// edit for `This` of the series; the result is then an override.
    pub generated: bool,
    /// The event as it shows: for a meeting laid out, the series' fields
    /// with this meeting's `when`, and no recurrence or exceptions.
    pub event: Event,
}

/// The start of the meeting of `series` on `date`, on the series' wall, by
/// `zones`' rules; a zone `zones` doesn't know keeps the series' own offset.
pub(crate) fn occurrence_start(series: &Event, date: Date, zones: &impl Zones) -> Option<Zoned> {
    match &series.when {
        When::AllDay { .. } => None,
        When::Timed { start, .. } => Some(named_on(start, date, zones)),
    }
}

fn start_on(start: &Zoned, date: Date, zones: &impl Zones) -> Zoned {
    zones
        .at_local(&start.zone, DateTime::new(date, start.local().time))
        .unwrap_or_else(|| {
            let moved = date.days_after(start.date());
            Zoned::new(start.instant.plus(time::Duration::days(moved)), start.zone.clone(), start.offset)
        })
}

/// [`start_on`], still saying the time of day `start` says when the clocks
/// jump over it on `date`: the same instant, at the offset from before the
/// jump. A series lays its other meetings out by what its own start says,
/// and other calendars know the meeting of that night by it too.
fn named_on(start: &Zoned, date: Date, zones: &impl Zones) -> Zoned {
    let mut on = start_on(start, date, zones);
    let wall = DateTime::new(date, start.local().time).wall_seconds();
    on.offset = i32::try_from(wall - on.instant.0).map_or(on.offset, Offset);
    on
}

/// `when` for a series that has its first meeting on `date`: [`placed_on`],
/// with a start that keeps saying the series' time of day.
pub(crate) fn series_on(when: &When, date: Date, zones: &impl Zones) -> When {
    match (when, placed_on(when, date, zones)) {
        (When::Timed { start, .. }, When::Timed { end, .. }) => When::Timed {
            start: named_on(start, date, zones),
            end,
        },
        (_, placed) => placed,
    }
}

/// `when` as it falls on `date`: the same time on the wall, the same length.
pub(crate) fn placed_on(when: &When, date: Date, zones: &impl Zones) -> When {
    match when {
        When::AllDay { days, .. } => When::AllDay { first: date, days: *days },
        When::Timed { start, end } => {
            let new_start = start_on(start, date, zones);
            let length = start.instant.until(end.instant);
            let end_instant = new_start.instant.plus(length);
            let new_end = zones
                .zoned(&end.zone, end_instant)
                .unwrap_or_else(|| Zoned::new(end_instant, end.zone.clone(), end.offset));
            When::Timed {
                start: new_start,
                end: new_end,
            }
        }
    }
}

/// A meeting of `series` as an event to show: its fields, the `when` of that
/// date, no repeat, replacing that date.
pub(crate) fn meeting(series: &Event, date: Date, zones: &impl Zones) -> Event {
    Event {
        id: EventId::occurrence(&series.id, date),
        when: placed_on(&series.when, date, zones),
        recurrence: None,
        except: BTreeSet::new(),
        of: Some(crate::Replaces {
            series: series.id.clone(),
            occurrence: date,
        }),
        outside: None,
        tombstone: None,
        history: Vec::new(),
        ..series.clone()
    }
}

/// The same meeting as an event to keep, changed on its own: the outside
/// calendar still knows it as a meeting of the series, with the alarms and
/// guests written there.
pub(crate) fn kept(series: &Event, date: Date, zones: &impl Zones) -> Event {
    Event {
        outside: series.outside.as_ref().map(Outside::of_one_meeting),
        ..meeting(series, date, zones)
    }
}

impl Calendar {
    /// What shows in `window`, sorted by when it starts (an instant, not
    /// text: `10:30` is before `19:30`, noon after eleven), then title, then id.
    ///
    /// - A one-off shows when it overlaps the window (start in, end out).
    /// - A series lays out each meeting its rule gives, without the dates it
    ///   leaves out and without those an override replaces, each as the
    ///   series' fields at that date's wall time (so 19:00 stays 19:00
    ///   across the clocks changing).
    /// - An override shows where it is now, whatever the date it replaces: a
    ///   meeting moved out of the window is gone from it, one moved in shows.
    ///   One whose series is gone (deleted on another device while this
    ///   meeting was being changed) is an event of its own.
    /// - A rule Task can't expand, or a zone `zones` doesn't know, shows the
    ///   event once as stored: a typo never hides an event.
    /// - `extra` are events another app owns and Task only shows (Season's
    ///   meals), laid out the same way and never stored.
    pub fn range(&self, zones: &impl Zones, window: &Window, extra: &[Event]) -> Vec<Shown> {
        let wanted = window.interval();
        // Two devices can each have given one meeting a change of its own:
        // the one with the first id stands for it, on every device.
        let mut stands_for: BTreeMap<(&EventId, Date), &EventId> = BTreeMap::new();
        for event in self.events.values().chain(extra) {
            if let Some(of) = &event.of {
                stands_for.entry((&of.series, of.occurrence)).or_insert(&event.id);
            }
        }
        let repeats: BTreeSet<&EventId> = self
            .events
            .values()
            .chain(extra)
            .filter(|event| event.is_recurring())
            .map(|event| &event.id)
            .collect();
        let mut out: Vec<Shown> = Vec::new();
        for event in self.events.values().chain(extra) {
            if event.tombstone.is_some() && !window.include_tombstoned {
                continue;
            }
            let beaten =
                |of: &crate::Replaces| repeats.contains(&of.series) && stands_for.get(&(&of.series, of.occurrence)) != Some(&&event.id);
            if event.of.as_ref().is_some_and(beaten) {
                continue;
            }
            let Some(rule) = event.rule(zones) else {
                // A one-off, an override, or a rule it can't read: once, as stored.
                if event.interval(zones, &window.zone).overlaps(&wanted) {
                    let (series, occurrence) = match &event.of {
                        Some(of) if repeats.contains(&of.series) => (Some(of.series.clone()), Some(of.occurrence)),
                        _ => (None, None),
                    };
                    out.push(Shown {
                        id: event.id.clone(),
                        series,
                        occurrence,
                        generated: false,
                        event: event.clone(),
                    });
                }
                continue;
            };
            // Wide enough that any zone's idea of the day is covered, and a
            // meeting that started before the window but runs into it.
            let span_days = event.length().as_seconds().max(0) / 86_400 + 2;
            let (Some(from), Some(to)) = (
                utc_date(window.from).and_then(|date| date.plus_days(-span_days)),
                utc_date(window.to).and_then(|date| date.plus_days(2)),
            ) else {
                continue;
            };
            for date in rule.dates(event.when.start_date(), from, to) {
                if event.except.contains(&date) || stands_for.contains_key(&(&event.id, date)) {
                    continue;
                }
                let shown = meeting(event, date, zones);
                if shown.interval(zones, &window.zone).overlaps(&wanted) {
                    out.push(Shown {
                        id: shown.id.clone(),
                        series: Some(event.id.clone()),
                        occurrence: Some(date),
                        generated: true,
                        event: shown,
                    });
                }
            }
        }
        let key = |shown: &Shown| {
            (
                shown.event.interval(zones, &window.zone).start,
                shown.event.title.clone(),
                shown.id.clone(),
            )
        };
        out.sort_by_key(key);
        out
    }
}

fn utc_date(at: Instant) -> Option<Date> {
    Date::from_days(at.0.div_euclid(86_400))
}
