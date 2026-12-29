//! Where the time went.
//!
//! A [`Report`] is a **projection** of the timer's entries: computed where it
//! is shown, from the entries, a window and a zone, and never stored or
//! sent (it can't disagree with the entries because it is nothing else).
//!
//! - **By day**: an entry that crosses midnight is split at the viewer's
//!   midnight, so each day shows the time spent in it
//!   (`time.report.today`). A running entry counts up to `now`.
//! - **By project**: through the entry's own project, or the project of the
//!   to-do or event it is for. Time on nothing in particular is `None`.
//! - **By person** (or client): each person a project is for or with is
//!   counted the whole time spent on it, not a share: it answers "how much
//!   did I spend on Sam's things", so people's totals can add up to more
//!   than the total.
//! - Negative spans (clock skew, a hand edit) count as nothing.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use time::{Date, DateTime, Duration, Instant, Interval, TimeOfDay, Zone, Zones};
use timer::{Entry, For, TimerLog};

/// What the entries point at, resolved: which project a to-do or event is in,
/// and who a project is for. Built by the caller from the other stores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Directory {
    pub todo_project: BTreeMap<String, String>,
    pub event_project: BTreeMap<String, String>,
    pub project_people: BTreeMap<String, BTreeSet<String>>,
}

impl Directory {
    /// The project time `on` belongs to.
    pub fn project_of(&self, on: &For) -> Option<String> {
        match on {
            For::None => None,
            For::Project(id) => Some(id.clone()),
            For::Todo(id) => self.todo_project.get(id).cloned(),
            For::Event(id) => self.event_project.get(id).cloned(),
        }
    }

    /// The people the time `on` was for.
    pub fn people_of(&self, on: &For) -> BTreeSet<String> {
        self.project_of(on)
            .and_then(|project| self.project_people.get(&project).cloned())
            .unwrap_or_default()
    }
}

/// The totals in a window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Time in each local day, days with none left out.
    pub by_day: BTreeMap<Date, Duration>,
    /// Time on each project; `None` is time not in any project.
    pub by_project: BTreeMap<Option<String>, Duration>,
    /// Time for each person: see the crate docs.
    pub by_person: BTreeMap<String, Duration>,
    /// All of it inside the window.
    pub total: Duration,
}

impl Report {
    /// Time in `day`.
    pub fn on(&self, day: Date) -> Duration {
        self.by_day.get(&day).copied().unwrap_or(Duration::seconds(0))
    }

    /// Projects, the most time first, ties by name.
    pub fn projects_ranked(&self) -> Vec<(Option<&str>, Duration)> {
        ranked(self.by_project.iter().map(|(project, time)| (project.as_deref(), *time)))
    }

    /// People, the most time first, ties by name.
    pub fn people_ranked(&self) -> Vec<(&str, Duration)> {
        ranked(self.by_person.iter().map(|(person, time)| (person.as_str(), *time)))
    }
}

fn ranked<K: Ord>(items: impl Iterator<Item = (K, Duration)>) -> Vec<(K, Duration)> {
    let mut out: Vec<(K, Duration)> = items.collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The instant a local day starts in `zone`. A zone `zones` doesn't know
/// reads as UTC.
fn midnight(day: Date, zone: &Zone, zones: &impl Zones) -> Instant {
    zones
        .at_local(zone, DateTime::new(day, TimeOfDay::MIDNIGHT))
        .map_or_else(|| Instant(day.days_since_epoch() * 86_400), |at| at.instant)
}

fn local_day(at: Instant, zone: &Zone, zones: &impl Zones) -> Option<Date> {
    zones
        .zoned(zone, at)
        .map(|zoned| zoned.date())
        .or_else(|| Date::from_days(at.0.div_euclid(86_400)))
}

/// `interval` cut at each local midnight of `zone`: one piece per day it
/// touches, with the day.
pub fn split_by_day(interval: Interval, zone: &Zone, zones: &impl Zones) -> Vec<(Date, Interval)> {
    let mut out = Vec::new();
    let Some(mut day) = local_day(interval.start, zone, zones) else {
        return out;
    };
    let mut from = interval.start;
    while from < interval.end {
        let next_day = day.plus_days(1);
        let to = next_day.map_or(interval.end, |next| midnight(next, zone, zones)).min(interval.end);
        // A midnight at or before `from` (a zone that skips one) gives no
        // piece; the day still moves on.
        if to > from {
            out.push((day, Interval { start: from, end: to }));
            from = to;
        }
        let Some(next) = next_day else { break };
        day = next;
    }
    out
}

/// The report for entries inside `window` (a running one up to `now`), as the
/// person in `zone` sees their days.
pub fn report(log: &TimerLog, window: Interval, now: Instant, zone: &Zone, zones: &impl Zones, directory: &Directory) -> Report {
    let mut report = Report::default();
    for entry in log.iter() {
        add(&mut report, entry, window, now, zone, zones, directory);
    }
    report
}

fn add(report: &mut Report, entry: &Entry, window: Interval, now: Instant, zone: &Zone, zones: &impl Zones, directory: &Directory) {
    let end = entry.end.unwrap_or(now);
    if end <= entry.start {
        return;
    }
    let Some(inside) = Interval { start: entry.start, end }.clipped_to(&window) else {
        return;
    };
    // What it was for says which project; once that is gone, the entry does.
    let project = directory.project_of(&entry.on).or_else(|| entry.project.clone());
    let people = project
        .as_ref()
        .and_then(|project| directory.project_people.get(project).cloned())
        .unwrap_or_default();
    for (day, piece) in split_by_day(inside, zone, zones) {
        let time = piece.length();
        *report.by_day.entry(day).or_insert(Duration::seconds(0)) = report.on(day).plus(time);
        let by_project = report.by_project.entry(project.clone()).or_insert(Duration::seconds(0));
        *by_project = by_project.plus(time);
        for person in &people {
            let by_person = report.by_person.entry(person.clone()).or_insert(Duration::seconds(0));
            *by_person = by_person.plus(time);
        }
        report.total = report.total.plus(time);
    }
}

#[cfg(test)]
mod tests;
