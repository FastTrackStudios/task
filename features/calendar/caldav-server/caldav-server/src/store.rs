//! Task's events as one CalDAV calendar, kept where they are: this holds
//! no copy of an event, only a log of what changed, so a device can ask.
//!
//! **What is shown.** Every event that is Task's own (made here, or by an
//! app such as Studio) or that a device wrote through this server. Events
//! that came from another CalDAV account are not: they live on that server,
//! and showing them here would send them round in a circle. A series and its
//! changed meetings are one resource, named `<id>.ics`, or the name the
//! device gave it when it made it.
//!
//! **Where a device's extras go.** What a phone keeps that Task has no field
//! for (an alarm, `X-APPLE-*`) is kept in the event's `Outside::extra`, under
//! the integration [`DEVICE`], so the next `GET` gives it back and the alarm
//! doesn't vanish from the phone. An event with nothing of the kind stays as
//! it was, with no outside identity at all.
//!
//! **ETags and tokens.** An ETag is the fingerprint of what the resource
//! says (`caldav::sync::fingerprint`), so it changes when, and only when, a
//! device would see a difference. The log is made by comparing the events
//! with what was seen at the last request (nothing here has to hear of each
//! change), and a sync token names this run and a generation in it: after a
//! restart every old token is refused and the device starts over, which is
//! always safe.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, MutexGuard},
};

use caldav::sync::fingerprint;
use caldav_wire::{
    dav::Range,
    serve::{CalendarInfo, Changes, ChangesError, Item, Meta, Precondition, Store, WriteError, matches},
};
use event::{Calendar, Event, EventAction, EventId, Events, Scope};
use time::{Instant, Zone, Zones};

/// The path segment of the one calendar.
pub const SLUG: &str = "task";

/// `Outside::integration` of an event a device wrote here.
pub const DEVICE: &str = "device";

/// What a device's event is called when it left the title empty (Task's
/// events need one).
const UNTITLED: &str = "(untitled)";

/// The calendar a server shows, and what it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    /// `#RRGGBBAA`.
    pub color: Option<String>,
}

impl Default for Shown {
    fn default() -> Self {
        Shown {
            name: "Task".into(),
            color: None,
        }
    }
}

/// A calendar object: a series or an event, and its changed meetings.
struct Group {
    name: String,
    /// The series (or the event) first.
    events: Vec<Event>,
}

impl Group {
    fn etag(&self) -> String {
        format!("\"{}\"", fingerprint(self.events.iter()))
    }

    fn lead(&self) -> &Event {
        &self.events[0]
    }

    fn read_only(&self) -> Option<&Event> {
        self.events.iter().find(|event| event.is_read_only())
    }
}

fn ours(event: &Event) -> bool {
    event.tombstone.is_none() && event.outside.as_ref().is_none_or(|outside| outside.integration == DEVICE)
}

fn groups(calendar: &Calendar) -> Vec<Group> {
    calendar
        .iter()
        .filter(|event| event.of.is_none() && ours(event))
        .map(|lead| {
            let name = match &lead.outside {
                Some(outside) if !outside.href.is_empty() => outside.href.clone(),
                _ => format!("{}.ics", lead.id.0),
            };
            let mut events = vec![lead.clone()];
            events.extend(calendar.overrides_of(&lead.id).into_iter().filter(|event| ours(event)).cloned());
            Group { name, events }
        })
        .collect()
}

/// What was seen of a resource at the last look.
struct Row {
    etag: String,
    /// When it was first seen at this version: its `DTSTAMP`, so the same
    /// version is the same bytes every time.
    modified: Instant,
    changed: u64,
}

#[derive(Default)]
struct Log {
    generation: u64,
    rows: BTreeMap<String, Row>,
    removed: BTreeMap<String, u64>,
}

/// More removals than this are forgotten, oldest first: a device that far
/// behind starts over.
const REMOVED_KEPT: usize = 10_000;

/// Task's events, over CalDAV.
pub struct TaskStore<E, Z> {
    events: E,
    zones: Z,
    floating: Zone,
    clock: fn() -> Instant,
    boot: i64,
    shown: Shown,
    log: Mutex<Log>,
}

impl<E: Events, Z: Zones> TaskStore<E, Z> {
    /// `clock` says when a change was first seen (for `DTSTAMP`) and which
    /// run of the server this is (for sync tokens).
    pub fn new(events: E, zones: Z, clock: fn() -> Instant) -> TaskStore<E, Z> {
        TaskStore {
            events,
            zones,
            floating: Zone::utc(),
            boot: clock().0,
            clock,
            shown: Shown::default(),
            log: Mutex::new(Log::default()),
        }
    }

    /// The calendar's name and colour as a device shows them.
    #[must_use]
    pub fn shown(mut self, shown: Shown) -> TaskStore<E, Z> {
        self.shown = shown;
        self
    }

    /// The zone a device's time with no zone means (the owner's own).
    #[must_use]
    pub fn floating(mut self, zone: Zone) -> TaskStore<E, Z> {
        self.floating = zone;
        self
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        // Held across a write so check and change are one step; nothing
        // panics holding it.
        self.log.lock().expect("nothing panics holding the log")
    }

    fn token(&self, generation: u64) -> String {
        format!("task-{}-{generation}", self.boot)
    }

    /// The generation a token names, if it is of this run and not ahead of it.
    fn generation_of(&self, token: &str, log: &Log) -> Option<u64> {
        let (boot, generation) = token.strip_prefix("task-")?.split_once('-')?;
        let generation: u64 = generation.parse().ok()?;
        (boot.parse::<i64>().ok()? == self.boot && generation <= log.generation).then_some(generation)
    }

    /// Bring the log up to the events as they are, and give their resources.
    fn refresh(&self, log: &mut Log, calendar: &Calendar) -> Vec<Group> {
        let now = (self.clock)();
        let found = groups(calendar);
        let next = log.generation + 1;
        let mut moved = false;
        for group in &found {
            let etag = group.etag();
            if log.rows.get(&group.name).is_none_or(|row| row.etag != etag) {
                log.rows.insert(
                    group.name.clone(),
                    Row {
                        etag,
                        modified: now,
                        changed: next,
                    },
                );
                log.removed.remove(&group.name);
                moved = true;
            }
        }
        let present: BTreeSet<&str> = found.iter().map(|group| group.name.as_str()).collect();
        let gone: Vec<String> = log.rows.keys().filter(|name| !present.contains(name.as_str())).cloned().collect();
        for name in gone {
            log.rows.remove(&name);
            log.removed.insert(name, next);
            moved = true;
        }
        while log.removed.len() > REMOVED_KEPT {
            let oldest = log.removed.iter().min_by_key(|(_, at)| **at).map(|(name, _)| name.clone());
            match oldest {
                Some(name) => log.removed.remove(&name),
                None => break,
            };
        }
        if moved {
            log.generation = next;
        }
        found
    }

    fn look(&self) -> (MutexGuard<'_, Log>, Vec<Group>) {
        let mut log = self.log();
        let groups = self.refresh(&mut log, &self.events.calendar());
        (log, groups)
    }

    fn render(&self, group: &Group, log: &Log) -> Option<Item> {
        let stamp = log.rows.get(&group.name).map_or_else(self.clock, |row| row.modified);
        let ics = ical::render(&group.events, &ical::Writing { zones: &self.zones, stamp }).ok()?;
        Some(Item {
            meta: Meta {
                name: group.name.clone(),
                etag: group.etag(),
            },
            ics,
        })
    }
}

fn meta(group: &Group) -> Meta {
    Meta {
        name: group.name.clone(),
        etag: group.etag(),
    }
}

fn read_only(event: &Event) -> WriteError {
    let app = event.app.as_ref().map_or("An app", |app| app.app.as_str());
    WriteError::Forbidden(format!("{app} owns this event: it is changed there, not from a calendar app"))
}

impl<E: Events, Z: Zones> Store for TaskStore<E, Z> {
    fn calendars(&self) -> Vec<CalendarInfo> {
        let (log, _) = self.look();
        vec![CalendarInfo {
            slug: SLUG.into(),
            name: self.shown.name.clone(),
            color: self.shown.color.clone(),
            description: None,
            ctag: format!("{}-{}", self.boot, log.generation),
            sync_token: Some(self.token(log.generation)),
            writable: true,
        }]
    }

    fn items(&self, calendar: &str) -> Option<Vec<Meta>> {
        (calendar == SLUG).then(|| self.look().1.iter().map(meta).collect())
    }

    fn get(&self, calendar: &str, name: &str) -> Option<Item> {
        if calendar != SLUG {
            return None;
        }
        let (log, groups) = self.look();
        groups
            .iter()
            .find(|group| group.name == name)
            .and_then(|group| self.render(group, &log))
    }

    fn changes(&self, calendar: &str, since: Option<&str>) -> Result<Changes, ChangesError> {
        if calendar != SLUG {
            return Err(ChangesError::NoSuchCalendar);
        }
        let (log, groups) = self.look();
        let after = match since {
            None => 0,
            Some(token) => self.generation_of(token, &log).ok_or(ChangesError::StaleToken)?,
        };
        let changed = groups
            .iter()
            .filter(|group| log.rows.get(&group.name).is_some_and(|row| row.changed > after))
            .map(meta)
            .collect();
        let removed = log
            .removed
            .iter()
            .filter(|(_, at)| **at > after)
            .map(|(name, _)| name.clone())
            .collect();
        Ok(Changes {
            token: self.token(log.generation),
            changed,
            removed,
        })
    }

    fn query(&self, calendar: &str, component: Option<&str>, range: Option<Range>) -> Option<Vec<Item>> {
        if calendar != SLUG {
            return None;
        }
        let (log, groups) = self.look();
        Some(
            groups
                .iter()
                .filter(|group| matches(&group.events, &self.zones, component, range))
                .filter_map(|group| self.render(group, &log))
                .collect(),
        )
    }

    fn put(&self, calendar: &str, name: &str, ics: &str, precondition: &Precondition) -> Result<(Meta, bool), WriteError> {
        if calendar != SLUG {
            return Err(WriteError::NotFound);
        }
        let mut log = self.log();
        let before = self.events.calendar();
        let found = self.refresh(&mut log, &before);
        let existing = found.iter().find(|group| group.name == name);
        match (precondition, existing) {
            (Precondition::Absent, Some(_)) => return Err(WriteError::PreconditionFailed),
            (Precondition::Version(wanted), have) if have.map(Group::etag).as_ref() != Some(wanted) => {
                return Err(WriteError::PreconditionFailed);
            }
            _ => {}
        }
        if let Some(event) = existing.and_then(Group::read_only) {
            return Err(read_only(event));
        }

        let origin = ical::Origin {
            integration: DEVICE.into(),
            calendar: String::new(),
            href: name.into(),
            etag: None,
        };
        let reading = ical::Reading {
            zones: &self.zones,
            floating: self.floating.clone(),
        };
        let parsed = ical::parse(ics, &reading, &origin).map_err(|why| WriteError::Invalid(why.to_string()))?;
        let [one] = parsed.as_slice() else {
            return Err(WriteError::Invalid("one UID to a resource".into()));
        };

        let own: BTreeSet<&EventId> = existing
            .iter()
            .flat_map(|group| group.events.iter().map(|event| &event.id))
            .collect();
        if one
            .events
            .iter()
            .any(|event| before.get(&event.id).is_some() && !own.contains(&event.id))
        {
            return Err(WriteError::Forbidden("no-uid-conflict: another resource has this UID".into()));
        }
        if let Some(event) = one
            .events
            .iter()
            .filter_map(|event| before.get(&event.id))
            .find(|event| event.is_read_only())
        {
            return Err(read_only(event));
        }

        let mut actions = Vec::new();
        for new in &one.events {
            let mut event = new.clone();
            if event.title.trim().is_empty() {
                event.title = UNTITLED.into();
            }
            match before.get(&event.id) {
                Some(old) => {
                    // What is only Task's stays.
                    event.color = old.color;
                    event.links.clone_from(&old.links);
                    event.app.clone_from(&old.app);
                    event.history.clone_from(&old.history);
                    if old.outside.is_none() && event.outside.as_ref().is_none_or(|outside| outside.extra.is_empty()) {
                        event.outside = None;
                    }
                    actions.push(EventAction::Replace { event });
                }
                None => actions.push(EventAction::Add { event }),
            }
        }
        // What the device left out of the file is gone: changed meetings first, the series last.
        for old in existing.iter().flat_map(|group| group.events.iter().rev()) {
            if !one.events.iter().any(|event| event.id == old.id) {
                actions.push(EventAction::Delete {
                    id: old.id.clone(),
                    scope: Scope::All,
                    occurrence: None,
                });
            }
        }

        // All or nothing: the whole of it is tried before any of it is kept.
        let mut trial = before.clone();
        for action in &actions {
            trial = trial
                .apply(&self.zones, action)
                .map_err(|why| WriteError::Invalid(why.to_string()))?;
        }
        for action in actions {
            self.events.execute(action).map_err(|why| WriteError::Invalid(why.to_string()))?;
        }
        let after = self.refresh(&mut log, &self.events.calendar());
        let group = after
            .iter()
            .find(|group| group.name == name)
            .ok_or_else(|| WriteError::Invalid("nothing of it was kept".into()))?;
        Ok((meta(group), existing.is_none()))
    }

    fn delete(&self, calendar: &str, name: &str, if_match: Option<&str>) -> Result<(), WriteError> {
        if calendar != SLUG {
            return Err(WriteError::NotFound);
        }
        let mut log = self.log();
        let found = self.refresh(&mut log, &self.events.calendar());
        let group = found.iter().find(|group| group.name == name).ok_or(WriteError::NotFound)?;
        if if_match.is_some_and(|wanted| wanted != group.etag()) {
            return Err(WriteError::PreconditionFailed);
        }
        if let Some(event) = group.read_only() {
            return Err(read_only(event));
        }
        self.events
            .execute(EventAction::Delete {
                id: group.lead().id.clone(),
                scope: Scope::All,
                occurrence: None,
            })
            .map_err(|why| WriteError::Forbidden(why.to_string()))?;
        self.refresh(&mut log, &self.events.calendar());
        Ok(())
    }
}
