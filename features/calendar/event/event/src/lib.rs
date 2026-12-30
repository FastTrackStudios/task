//! Events: where I need to be, and when.
//!
//! - [`Event`]: a title, [`When`] (all day, or a start and end that are real
//!   instants with a zone; Drive's spine had free text like `7:30 PM` and no
//!   zone, which could never round-trip through CalDAV), a place, notes,
//!   [`Link`]s, an [`AppLink`] for an app's own event (Studio's service on
//!   the 29th, Season's dinner), its [`Recurrence`], its [`Outside`] identity.
//! - **Recurrence is kept as its raw rule**, beside the parsed form. A rule
//!   Task can't expand (`FREQ=HOURLY`) shows its event once and goes back out
//!   to the outside calendar untouched.
//! - **A series, its exceptions and its overrides.** `except` is a set of
//!   dates left out (a set, so two devices skipping different dates merge).
//!   One meeting moved or changed is an event with `of` (the series and the
//!   original date), which replaces that meeting wherever it is now.
//! - [`EventAction`] and [`Calendar::apply`]: add, replace, delete, skip,
//!   and **edit this one, this and following, or all** of a recurring event
//!   ([`Scope`]). Moving a whole series moves the days of its rule, the
//!   meetings left out and the ones changed on their own along with it.
//! - [`Calendar::range`]: what shows between two instants, one-offs and
//!   expanded series laid out together, sorted by instant. Ported from
//!   Drive's `drive-spine` `calendar(from, to)` with its tests, then
//!   extended to timed events and zones.
//! - [`Events`]: the service over a store of them, with a feed of changes.
//!
//! The recurrence arithmetic is `time::Rule` (Drive's `recur.rs`); what the
//! wall clock means on a given day is `time::Zones`, handed to `apply` and
//! `range` so a repeating 19:00 stays 19:00 across the clocks changing.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};

use link::Link;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Instant, Interval, Rule, When, Zone, Zones};

mod calendar;
mod range;
mod series;

pub use calendar::{Change, EventAction, EventError, Scope, app_event};
pub use range::{Shown, Window};

/// An event's id: any string (an app's `studio:set:cya_2026-11-19`, a CalDAV
/// `UID`, a generated `series@2026-11-29`). Never assumed to be a UUID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EventId(pub String);

impl EventId {
    /// The id a meeting of a recurring event gets when it is laid out, or
    /// when it is changed on its own.
    pub fn occurrence(series: &EventId, date: Date) -> EventId {
        EventId(format!("{}@{date}", series.0))
    }
}

impl core::fmt::Display for EventId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// How an event is coloured on screen (old Task's `ColorTag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Neutral,
    #[default]
    Primary,
    Success,
    Warning,
    Danger,
    Info,
}

/// An app's own event: the app that made it and where it leads (an app's
/// deep link, or a path on the node), so tapping it opens that app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppLink {
    /// `studio`, `season`.
    pub app: String,
    /// `/studio/set/main_2026-11-29`.
    pub link: String,
    /// Task never edits it: it is shown, and the app owns it (Season's
    /// meals).
    #[serde(default)]
    pub read_only: bool,
}

/// A recurrence: the rule as written, kept exactly, and as far as Task
/// understands it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Recurrence {
    raw: String,
    rule: Option<Rule>,
}

impl Recurrence {
    /// Keep `raw` (with or without `RRULE:`), and parse it. A rule that
    /// doesn't parse is still kept: it shows the event once and goes back
    /// out unchanged.
    pub fn new(raw: &str) -> Recurrence {
        let raw = raw.trim().strip_prefix("RRULE:").unwrap_or(raw.trim()).to_string();
        let rule = Rule::parse(&raw).ok();
        Recurrence { raw, rule }
    }

    pub fn from_rule(rule: &Rule) -> Recurrence {
        Recurrence {
            raw: rule.to_string(),
            rule: Some(rule.clone()),
        }
    }

    /// The rule exactly as written.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The rule, when Task can expand it.
    pub fn rule(&self) -> Option<&Rule> {
        self.rule.as_ref()
    }
}

impl From<String> for Recurrence {
    fn from(raw: String) -> Recurrence {
        Recurrence::new(&raw)
    }
}

impl From<Recurrence> for String {
    fn from(recurrence: Recurrence) -> String {
        recurrence.raw
    }
}

/// What an outside calendar (CalDAV) knows an event by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Outside {
    /// The integration (`caldav`, `google`, `pco`): lower case, no `:`.
    pub integration: String,
    /// Which calendar of it.
    pub calendar: String,
    /// Where its copy lives on that server.
    pub href: String,
    /// The server's version of it, to refuse a stale write; none for a copy
    /// the server hasn't seen.
    #[serde(default)]
    pub etag: Option<String>,
    /// The iCalendar `UID`: one per series, shared by its overrides.
    pub uid: String,
    /// Properties the event doesn't model (`ORGANIZER`, `ATTENDEE`,
    /// `X-…`), as name and value, kept so a round trip never drops them.
    #[serde(default)]
    pub extra: Vec<(String, String)>,
}

impl Outside {
    /// Whether two are the same event on the same server calendar.
    pub fn is_same_event(&self, other: &Outside) -> bool {
        self.integration == other.integration && self.calendar == other.calendar && self.uid == other.uid
    }

    /// Another event of the same outside calendar, which that calendar hasn't
    /// got yet: no path, no version, `uid` as its own, and what is kept for
    /// the way back (alarms, guests). A sync makes it there. What says on
    /// which dates this one is stays with this one.
    pub fn beside(&self, uid: &str) -> Outside {
        Outside {
            href: String::new(),
            etag: None,
            uid: uid.to_string(),
            ..self.of_one_meeting()
        }
    }

    /// The same without the lines that say which dates a whole series has:
    /// written with one meeting, they would make that meeting repeat.
    pub(crate) fn of_one_meeting(&self) -> Outside {
        Outside {
            extra: self.extra.iter().filter(|(name, _)| !says_dates(name)).cloned().collect(),
            ..self.clone()
        }
    }
}

/// Whether a property kept from an outside calendar (with or without its
/// parameters: `RDATE;VALUE=DATE`) says when a series is.
fn says_dates(property: &str) -> bool {
    let name = property.split(';').next().unwrap_or(property);
    ["RRULE", "RDATE", "EXDATE", "EXRULE", "RECURRENCE-ID"]
        .iter()
        .any(|dates| name.eq_ignore_ascii_case(dates))
}

/// A line of an event's history: something that happened to it that a person
/// should be able to see later (an outside change taken over a local one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub at: Instant,
    pub text: String,
}

/// One meeting of a series that this event stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Replaces {
    pub series: EventId,
    /// The date of the meeting it replaces (on the series' own wall), not
    /// where it is now. iCalendar's `RECURRENCE-ID`, on its date.
    pub occurrence: Date,
}

/// An event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub id: EventId,
    pub title: String,
    pub when: When,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub color: Color,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub app: Option<AppLink>,
    #[serde(default)]
    pub recurrence: Option<Recurrence>,
    /// Dates of a recurring event left out: no meeting then.
    #[serde(default)]
    pub except: BTreeSet<Date>,
    /// This event stands for one meeting of a series.
    #[serde(default)]
    pub of: Option<Replaces>,
    #[serde(default)]
    pub outside: Option<Outside>,
    /// When it was found removed on the outside calendar. It stays, hidden.
    #[serde(default)]
    pub tombstone: Option<Instant>,
    #[serde(default)]
    pub history: Vec<Note>,
}

impl Event {
    pub fn new(id: &str, title: &str, when: When) -> Event {
        Event {
            id: EventId(id.to_string()),
            title: title.to_string(),
            when,
            place: String::new(),
            notes: String::new(),
            color: Color::default(),
            links: Vec::new(),
            app: None,
            recurrence: None,
            except: BTreeSet::new(),
            of: None,
            outside: None,
            tombstone: None,
            history: Vec::new(),
        }
    }

    pub fn is_recurring(&self) -> bool {
        self.recurrence.is_some()
    }

    /// An app owns it and Task doesn't edit it.
    pub fn is_read_only(&self) -> bool {
        self.app.as_ref().is_some_and(|app| app.read_only)
    }

    /// The stretch of time it covers. An all-day event covers whole days of
    /// `view`, the zone it is looked at in. Unknown zones read as UTC.
    pub fn interval(&self, zones: &impl Zones, view: &Zone) -> Interval {
        match &self.when {
            When::Timed { start, end } => Interval {
                start: start.instant,
                end: end.instant.max(start.instant),
            },
            When::AllDay { first, days } => {
                let midnight = |date: Date| {
                    zones
                        .at_local(view, time::DateTime::new(date, time::TimeOfDay::MIDNIGHT))
                        .map_or_else(|| Instant(date.days_since_epoch() * 86_400), |at| at.instant)
                };
                let last = first.plus_days(i64::from(*days)).unwrap_or(*first);
                Interval {
                    start: midnight(*first),
                    end: midnight(last),
                }
            }
        }
    }

    pub fn length(&self) -> Duration {
        self.when.length()
    }
}

/// Every stored event, by id. An expanded meeting of a series is not stored:
/// [`Calendar::range`] lays it out.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Calendar {
    events: BTreeMap<EventId, Event>,
}

impl Calendar {
    pub fn new() -> Calendar {
        Calendar::default()
    }

    pub fn get(&self, id: &EventId) -> Option<&Event> {
        self.events.get(id)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Every stored event, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Event> {
        self.events.values()
    }

    /// The stored events that replace a meeting of `series`.
    pub fn overrides_of(&self, series: &EventId) -> Vec<&Event> {
        self.events
            .values()
            .filter(|event| event.of.as_ref().is_some_and(|of| &of.series == series))
            .collect()
    }

    /// The meeting of `series` on `date` as the series itself gives it, under
    /// the id it has once it is changed on its own: what such a change begins
    /// from, the same on every device. None when the series gives none that
    /// day.
    pub fn meeting(&self, zones: &impl Zones, series: &EventId, date: Date) -> Option<Event> {
        let series = self.events.get(series)?;
        let rule = series.rule(zones)?;
        let given = !series.except.contains(&date) && rule.falls_on(series.when.start_date(), date);
        given.then(|| range::kept(series, date, zones))
    }

    /// The event the outside calendar knows as `outside`, tombstoned or not
    /// (a re-sync finds what it made before): the series (`occurrence` none),
    /// or its override for that original date, which shares the series' `UID`.
    pub fn find_outside(&self, outside: &Outside, occurrence: Option<Date>) -> Option<&Event> {
        self.events.values().find(|event| {
            event.outside.as_ref().is_some_and(|have| have.is_same_event(outside))
                && event.of.as_ref().map(|of| of.occurrence) == occurrence
        })
    }

    /// iCalendar's `RECURRENCE-ID` for the override `id`: the instant of the
    /// meeting it replaces, on the series' wall.
    pub fn recurrence_id(&self, zones: &impl Zones, id: &EventId) -> Option<time::Zoned> {
        let of = self.events.get(id)?.of.as_ref()?;
        let series = self.events.get(&of.series)?;
        range::occurrence_start(series, of.occurrence, zones)
    }

    /// iCalendar's `EXDATE`s for the series `id`: the instants of the
    /// meetings left out.
    pub fn exdates(&self, zones: &impl Zones, id: &EventId) -> Vec<time::Zoned> {
        let Some(series) = self.events.get(id) else { return Vec::new() };
        series
            .except
            .iter()
            .filter_map(|date| range::occurrence_start(series, *date, zones))
            .collect()
    }

    /// Build from events that are already as they should be (a document
    /// loading).
    pub fn from_events(events: impl IntoIterator<Item = Event>) -> Calendar {
        Calendar {
            events: events.into_iter().map(|event| (event.id.clone(), event)).collect(),
        }
    }
}

/// The events, kept somewhere (a Loro document carried by Drive; or a
/// fake). Every answer is as of now.
#[architect::service(fake)]
pub trait Events {
    /// Do an action, by [`Calendar::apply`]'s rule. **Every** front end comes
    /// through here.
    #[traced(name = "event action", record(action))]
    fn execute(&self, action: EventAction) -> Result<(), EventError>;

    /// One stored event, as of now.
    fn get(&self, id: EventId) -> Option<Event>;

    /// Every stored event.
    #[traced(skip)]
    fn calendar(&self) -> Calendar;

    /// What shows in `window`, one-offs and series laid out, as of now.
    #[traced(skip)]
    fn range(&self, window: Window) -> Vec<Shown>;

    /// The calendar now, then again each time it changes, here or on
    /// another device.
    fn changes(&self) -> architect::Subscription<Calendar>;
}

/// The JSON Schema of [`EventAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EventAction)
}

#[cfg(test)]
mod tests;
