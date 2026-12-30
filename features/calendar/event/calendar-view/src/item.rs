//! What the calendar draws: one value for an event, a to-do placed in time,
//! or another app's item, in the viewer's own days and minutes.
//!
//! This is where the old calendar's bug is gone: old Task read an event's id
//! as a UUID when it came off the wire and **dropped** every event whose id
//! was not one (an app's `studio:set:cya_2026-11-19`, a CalDAV `UID`). Here
//! an id is a plain string end to end, and no conversion can refuse it.

use event::{Calendar, Color, Event, Shown};
use kit::Environment;
use time::{Date, DateTime, Duration, Instant, TimeOfDay, When, Zone, Zones};
use todo::Todo;

/// A moment on the viewer's wall: a day and a minute of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment {
    pub date: Date,
    pub minute: u16,
}

impl Moment {
    pub fn new(date: Date, minute: u16) -> Moment {
        Moment { date, minute }
    }

    /// What the person's own clock says now.
    pub fn now(environment: &Environment) -> Moment {
        let local = environment.zoned_now().local();
        Moment::new(local.date, u16::try_from(local.time.seconds_since_midnight() / 60).unwrap_or(0))
    }

    /// `minutes` later (or earlier, negative), across midnights.
    pub fn plus_minutes(self, minutes: i64) -> Moment {
        let total = i64::from(self.minute) + minutes;
        let date = self.date.plus_days(total.div_euclid(1440)).unwrap_or(self.date);
        Moment {
            date,
            minute: u16::try_from(total.rem_euclid(1440)).unwrap_or(0),
        }
    }

    /// Minutes from `earlier` to this.
    pub fn minutes_after(self, earlier: Moment) -> i64 {
        self.date.days_after(earlier.date) * 1440 + i64::from(self.minute) - i64::from(earlier.minute)
    }

    /// The instant it is in `zone`, if the zone knows it.
    pub fn instant(self, zone: &Zone, zones: &impl Zones) -> Option<time::Zoned> {
        let time = TimeOfDay::new(u8::try_from(self.minute / 60).ok()?, u8::try_from(self.minute % 60).ok()?, 0)?;
        zones.at_local(zone, DateTime::new(self.date, time))
    }
}

/// Where an item came from, and so what can be done to it.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// An event of the calendar. `series` and `occurrence` are set for a
    /// meeting of a recurring event.
    Event { series: Option<String>, occurrence: Option<Date> },
    /// A to-do placed in time.
    Todo,
    /// Another app's, shown read-only: tapping it opens `link` in `app`.
    App { app: String, link: String },
}

/// One thing on the calendar.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The event's, to-do's or app item's id, **any string**.
    pub key: String,
    pub title: String,
    pub color: Color,
    pub source: Source,
    pub all_day: bool,
    pub start: Moment,
    /// Not in it: an all-day item ends at midnight after its last day.
    pub end: Moment,
    /// When its event is, in the event's own zones, which needn't be the
    /// viewer's. A drag is written in those. None for what is no event.
    pub when: Option<When>,
}

/// The key of the event being written and not saved yet ([`draft`]).
pub const DRAFT: &str = "calendar:draft";

impl Item {
    pub fn is_read_only(&self) -> bool {
        matches!(self.source, Source::App { .. })
    }

    /// The event being written: drawn where it will be, and nothing else can
    /// be done to it until it is saved.
    pub fn is_draft(&self) -> bool {
        self.key == DRAFT
    }

    /// Whether it is drawn as a bar over whole days, not as a block in one:
    /// all day, or a day long and longer.
    pub fn is_bar(&self) -> bool {
        self.all_day || self.minutes() >= 24 * 60
    }

    pub fn is_recurring(&self) -> bool {
        matches!(&self.source, Source::Event { series: Some(_), .. })
    }

    pub fn minutes(&self) -> i64 {
        self.end.minutes_after(self.start)
    }

    /// The last day it touches.
    pub fn last_day(&self) -> Date {
        if self.end > self.start && self.end.minute == 0 {
            self.end.date.plus_days(-1).unwrap_or(self.end.date)
        } else {
            self.end.date
        }
    }

    /// Whether it touches `day`.
    pub fn on(&self, day: Date) -> bool {
        self.start.date <= day && day <= self.last_day()
    }
}

/// What the clock on the wall of `zone` says at `at`, to the minute.
pub(crate) fn local(at: Instant, zone: &Zone, zones: &impl Zones) -> Option<Moment> {
    let zoned = zones.zoned(zone, at)?;
    let time = zoned.local().time;
    Some(Moment::new(zoned.date(), u16::try_from(time.seconds_since_midnight() / 60).ok()?))
}

fn when_moments(when: &When, zone: &Zone, zones: &impl Zones) -> Option<(bool, Moment, Moment)> {
    match when {
        When::AllDay { first, days } => Some((true, Moment::new(*first, 0), Moment::new(first.plus_days(i64::from(*days))?, 0))),
        When::Timed { start, end } => Some((false, local(start.instant, zone, zones)?, local(end.instant, zone, zones)?)),
    }
}

/// An event laid out by the calendar, as an item. An event stored with an
/// app link is that app's: read-only when it says so. A meeting whose series
/// is not in `calendar` (one can be invited to just the one) is an event by
/// itself: there is nothing else to ask about, or to change.
pub fn from_shown(shown: &Shown, calendar: &Calendar, zone: &Zone, zones: &impl Zones) -> Option<Item> {
    let (all_day, start, end) = when_moments(&shown.event.when, zone, zones)?;
    let series = shown
        .series
        .as_ref()
        .filter(|series| calendar.get(series).is_some_and(Event::is_recurring));
    let source = match &shown.event.app {
        Some(link) if link.read_only => Source::App {
            app: link.app.clone(),
            link: link.link.clone(),
        },
        _ => Source::Event {
            series: series.map(|series| series.0.clone()),
            occurrence: shown.occurrence.filter(|_| series.is_some()),
        },
    };
    Some(Item {
        key: shown.id.0.clone(),
        title: shown.event.title.clone(),
        color: shown.event.color,
        source,
        all_day,
        start,
        end,
        when: Some(shown.event.when.clone()),
    })
}

/// The event being written, as an item, so its place stays marked while its
/// name is typed.
pub fn draft(when: &When, zone: &Zone, zones: &impl Zones) -> Option<Item> {
    let (all_day, start, end) = when_moments(when, zone, zones)?;
    Some(Item {
        key: DRAFT.to_string(),
        title: "New event".to_string(),
        color: Color::default(),
        source: Source::Event {
            series: None,
            occurrence: None,
        },
        all_day,
        start,
        end,
        when: Some(when.clone()),
    })
}

/// A to-do given a place in time.
pub fn from_todo(todo: &Todo, zone: &Zone, zones: &impl Zones) -> Option<Item> {
    let placed = todo.placed.as_ref()?;
    let start = local(placed.start.instant, zone, zones)?;
    let end = start.plus_minutes((placed.length.as_seconds() / 60).max(15));
    Some(Item {
        key: todo.id.0.clone(),
        title: todo.title.clone(),
        color: Color::Info,
        source: Source::Todo,
        all_day: false,
        start,
        end,
        when: None,
    })
}

/// What another app puts on the calendar: shown, never edited, and opening
/// `link` in `app` when tapped. The calendar does not know what the app is.
#[derive(Debug, Clone, PartialEq)]
pub struct AppItem {
    pub id: String,
    /// `season`, `studio`.
    pub app: String,
    pub title: String,
    pub when: When,
    pub color: Color,
    /// The app's deep link, `/season/meal/2026-12-11-dinner`.
    pub link: String,
}

impl AppItem {
    pub fn item(&self, zone: &Zone, zones: &impl Zones) -> Option<Item> {
        let (all_day, start, end) = when_moments(&self.when, zone, zones)?;
        Some(Item {
            key: self.id.clone(),
            title: self.title.clone(),
            color: self.color,
            source: Source::App {
                app: self.app.clone(),
                link: self.link.clone(),
            },
            all_day,
            start,
            end,
            when: None,
        })
    }
}

/// The length an item gets when a to-do is first dropped on the grid.
pub const DEFAULT_PLACED: Duration = Duration(30 * 60);
