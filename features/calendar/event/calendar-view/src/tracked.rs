//! The time that was tracked, beside the time that was planned: a thin strip
//! down the edge of each day for every session of the timer.

use dioxus::prelude::*;
use kit::signals::{same_handle, set_if_changed, use_feed};
use time::{Date, Instant, Zone, Zones};
use timer::{TimerLog, Timers as _, TimersRef};

use crate::item::{Moment, local};

/// The timer, handed in by an app that has one. The calendar only reads it.
#[derive(Clone)]
pub struct Tracked(pub TimersRef);

impl PartialEq for Tracked {
    fn eq(&self, other: &Tracked) -> bool {
        same_handle(&self.0, &other.0)
    }
}

/// The part of a session that is on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub day: Date,
    pub start: u16,
    /// Not in it; 1440 when it goes on into the next day.
    pub end: u16,
    pub label: String,
    /// It is still running, so its end is now.
    pub running: bool,
}

/// The sessions of `log` from `first` to `last`, cut at each midnight, in
/// the order they began. One that is running ends at `now`.
pub fn spans(log: &TimerLog, first: Date, last: Date, now: Instant, zone: &Zone, zones: &impl Zones) -> Vec<Span> {
    let edge = |day: Option<Date>| Some(Moment::new(day?, 0).instant(zone, zones)?.instant);
    let (Some(from), Some(until)) = (edge(Some(first)), edge(last.plus_days(1))) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in log.iter() {
        let end = entry.end.unwrap_or(now);
        // Years of sessions are in the log: only the ones in view are read.
        if entry.start >= until || end <= from {
            continue;
        }
        let (Some(began), Some(ended)) = (local(entry.start, zone, zones), local(end, zone, zones)) else {
            continue;
        };
        let label = match entry.description.trim() {
            "" => "Tracked time",
            words => words,
        };
        let mut day = began.date.max(first);
        while day <= ended.date.min(last) {
            let start = if day == began.date { began.minute } else { 0 };
            let end = if day == ended.date { ended.minute } else { 24 * 60 };
            if start < end {
                out.push(Span {
                    day,
                    start,
                    end,
                    label: label.to_string(),
                    running: entry.is_running(),
                });
            }
            let Some(next) = day.plus_days(1) else { break };
            day = next;
        }
    }
    out.sort_by_key(|span| (span.day, span.start));
    out
}

/// Keeps `log` what the timer's own is, for as long as it is on screen. A
/// component of its own, because an app without a timer has none to follow.
#[component]
pub fn FollowTimers(timers: Tracked, log: Signal<TimerLog>) -> Element {
    let mut log = log;
    use_feed(move || timers.0.changes(), move |now: TimerLog| set_if_changed(&mut log, now));
    rsx! {}
}

#[cfg(test)]
mod tests {
    use time::FixedZones;
    use timer::{Entry, EntryId, For};

    use super::*;

    fn at(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("a time")
    }

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn session(id: &str, start: &str, end: Option<&str>, description: &str) -> Entry {
        Entry {
            id: EntryId(id.into()),
            start: at(start),
            end: end.map(at),
            description: description.into(),
            on: For::None,
            clocked: None,
            project: None,
        }
    }

    fn read(entries: Vec<Entry>) -> Vec<Span> {
        spans(
            &TimerLog::from_entries(entries),
            day("2026-12-07"),
            day("2026-12-13"),
            at("2026-12-11T10:15:00Z"),
            &Zone::utc(),
            &FixedZones,
        )
    }

    #[test]
    fn a_session_past_midnight_is_on_both_days() {
        let out = read(vec![session("a", "2026-12-10T23:00:00Z", Some("2026-12-11T01:30:00Z"), "Mixing")]);
        let parts: Vec<_> = out.iter().map(|span| (span.day, span.start, span.end)).collect();
        assert_eq!(parts, [(day("2026-12-10"), 23 * 60, 1440), (day("2026-12-11"), 0, 90)]);
    }

    #[test]
    fn the_one_that_is_running_goes_on_to_now() {
        let out = read(vec![session("a", "2026-12-11T09:45:00Z", None, " ")]);
        assert_eq!(
            out,
            [Span {
                day: day("2026-12-11"),
                start: 585,
                end: 615,
                label: "Tracked time".into(),
                running: true
            }]
        );
    }

    #[test]
    fn a_session_out_of_view_is_left_out() {
        let before = session("a", "2026-12-06T09:00:00Z", Some("2026-12-06T10:00:00Z"), "Before");
        let after = session("b", "2026-12-14T09:00:00Z", Some("2026-12-14T10:00:00Z"), "After");
        assert!(read(vec![before, after]).is_empty());
    }
}
