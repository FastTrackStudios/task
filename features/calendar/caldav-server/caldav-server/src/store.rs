//! Task's events as one CalDAV calendar, kept where they are: this holds
//! no copy of an event, only a log of what changed, so a device can ask.
//!
//! **What is shown.** Every event that is Task's own (made here, by an app
//! such as Studio, or brought over from old Task) or that a device wrote
//! through this server. Events that came from another CalDAV account are not:
//! they live on that server, and showing them here would send them round in a
//! circle. A series and its changed meetings are one resource, named
//! `<id>.ics`, or the name the device gave it when it made it.
//!
//! **An event's id is not always its `UID`.** It is whenever that is free;
//! an event moved here from another account finds its `UID` taken by the copy
//! that came from there (hidden, once it was removed there), and gets an id
//! of its own. A `UID` is refused only while another resource *here* has it.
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
//!
//! **One request, one look.** [`TaskStore::one_answer`] reads the events,
//! puts them together and compares them with the log once, and makes the whole
//! answer from that, however many resources a device asks for at a time.

use std::{
    cell::OnceCell,
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use caldav::sync::fingerprint;
use caldav_wire::{
    dav::Range,
    serve::{CalendarInfo, Changes, ChangesError, Item, Meta, Precondition, Store, WriteError, matches},
};
use event::{Calendar, Event, EventAction, EventId, Events, Outside, Scope};
use time::{Instant, When, Zone, Zoned, Zones};

/// The path segment of the one calendar.
pub const SLUG: &str = "task";

/// `Outside::integration` of an event a device wrote here.
pub const DEVICE: &str = "device";

/// What a device's event is called when it left the title empty (Task's
/// events need one).
const UNTITLED: &str = "(untitled)";

/// The zone the app says its times are in when it has no name for the
/// device's own. No calendar app knows it.
const LOCAL: &str = "local";

/// How this server writes an event, as a number. Raise it when the same
/// event is written another way: it is part of every ETag, so each device
/// fetches again what it was once given wrong.
const WRITTEN: u32 = 2;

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

/// A calendar object: a series or an event, and its changed meetings, as a
/// device is given them.
struct Group {
    name: String,
    uid: String,
    etag: String,
    /// The series (or the event) first.
    events: Vec<Event>,
    /// When this version was first seen: its `DTSTAMP`, so the same version is
    /// the same bytes every time.
    modified: Instant,
    /// The generation it is of.
    changed: u64,
}

impl Group {
    fn lead(&self) -> &Event {
        &self.events[0]
    }

    fn read_only(&self) -> Option<&Event> {
        self.events.iter().find(|event| event.is_read_only())
    }

    fn meta(&self) -> Meta {
        Meta {
            name: self.name.clone(),
            etag: self.etag.clone(),
        }
    }

    /// The event here that `new` is a new version of, by its id, or by the
    /// meeting of the series it stands for.
    fn counterpart(&self, new: &Event) -> Option<&Event> {
        let same_meeting = |have: &&Event| matches!((&have.of, &new.of), (Some(have), Some(of)) if have.occurrence == of.occurrence);
        self.events
            .iter()
            .find(|have| have.id == new.id)
            .or_else(|| self.events.iter().find(same_meeting))
    }
}

/// Whether an event is this server's to show. One that lives on another
/// server is known by the calendar it is in there; one that only remembers
/// where it once came from is nowhere else.
fn ours(event: &Event) -> bool {
    event.outside.as_ref().is_none_or(|outside| outside.calendar.is_empty())
}

/// The meetings changed on their own, by the series they belong to.
#[derive(Default)]
struct Meetings<'a> {
    of_series: BTreeMap<&'a EventId, Vec<&'a Event>>,
    /// Those of a series that isn't in Task (invitations to some of its
    /// meetings), by its `UID`.
    of_uid: BTreeMap<&'a str, Vec<&'a Event>>,
}

impl<'a> Meetings<'a> {
    fn in_calendar(calendar: &'a Calendar) -> Meetings<'a> {
        let mut meetings = Meetings::default();
        for event in calendar.iter().filter(|event| ours(event)) {
            let Some(of) = &event.of else { continue };
            if calendar.get(&of.series).is_some() {
                meetings.of_series.entry(&of.series).or_default().push(event);
            } else if let Some(outside) = &event.outside {
                meetings.of_uid.entry(&outside.uid).or_default().push(event);
            }
        }
        meetings
    }

    /// The ones that go with `lead` in one resource.
    fn with(&self, lead: &Event, uid: &str) -> impl Iterator<Item = &'a Event> {
        let of_series = self.of_series.get(&lead.id).into_iter().flatten();
        of_series.chain(self.of_uid.get(uid).into_iter().flatten()).copied()
    }
}

/// What was seen of a resource at the last look ([`Group`] says of what).
struct Row {
    etag: String,
    modified: Instant,
    changed: u64,
}

/// The calendar at one moment, by the names of its resources.
struct Look {
    generation: u64,
    groups: BTreeMap<String, Group>,
    /// What is gone, and since which generation.
    removed: BTreeMap<String, u64>,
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

    /// What a device's request is answered from.
    pub(crate) fn one_answer(&self) -> OneAnswer<'_, E, Z> {
        OneAnswer {
            store: self,
            look: OnceCell::new(),
        }
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        // Held across a write so check and change are one step. The log is
        // made again from the events at each look, so one left behind by a
        // request that failed is as good as any.
        self.log.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn token(&self, generation: u64) -> String {
        format!("task-{}-{generation}", self.boot)
    }

    /// The generation a token names, if it is of this run and not ahead of it.
    fn generation_of(&self, token: &str, now: u64) -> Option<u64> {
        let (boot, generation) = token.strip_prefix("task-")?.split_once('-')?;
        let generation: u64 = generation.parse().ok()?;
        (boot.parse::<i64>().ok()? == self.boot && generation <= now).then_some(generation)
    }

    /// The resources of the calendar, by name.
    fn groups(&self, calendar: &Calendar) -> BTreeMap<String, Group> {
        let meetings = Meetings::in_calendar(calendar);
        let mut groups = BTreeMap::new();
        for lead in calendar.iter().filter(|event| event.of.is_none() && ours(event)) {
            // A cancelled event is hidden in Task, and still the device's.
            let cancelled = ical::is_cancelled(lead);
            if lead.tombstone.is_some() && !cancelled {
                continue;
            }
            let uid = lead.outside.as_ref().map_or(&lead.id.0, |outside| &outside.uid);
            let events: Vec<Event> = std::iter::once(lead)
                .chain(meetings.with(lead, uid).filter(|event| cancelled || event.tombstone.is_none()))
                .map(|event| self.as_served(event, uid))
                .collect();
            let name = match &lead.outside {
                Some(outside) if !outside.href.is_empty() => outside.href.clone(),
                _ => format!("{}.ics", lead.id.0),
            };
            groups.entry(name.clone()).or_insert_with(|| Group {
                name,
                uid: uid.clone(),
                etag: format!("\"{}-{WRITTEN}\"", fingerprint(&events)),
                events,
                modified: Instant(0),
                changed: 0,
            });
        }
        groups
    }

    /// An event as a device is given it: under the `UID` of its resource, not
    /// hidden, and in a zone the device knows.
    fn as_served(&self, event: &Event, uid: &str) -> Event {
        let mut event = event.clone();
        event.tombstone = None;
        if let Some(outside) = &mut event.outside {
            outside.uid = uid.to_string();
        }
        if let When::Timed { start, end } = &mut event.when {
            self.at_home(start);
            self.at_home(end);
        }
        event
    }

    /// The app's own zone is the owner's, when it has the owner's offset: by
    /// that name a weekly meeting keeps its hour when the clocks change.
    fn at_home(&self, at: &mut Zoned) {
        if at.zone.name() == LOCAL && self.zones.offset_at(&self.floating, at.instant) == Some(at.offset) {
            at.zone = self.floating.clone();
        }
    }

    /// Bring the log up to the events as they are, and give their resources.
    fn refresh(&self, log: &mut Log, calendar: &Calendar) -> BTreeMap<String, Group> {
        let now = (self.clock)();
        let mut found = self.groups(calendar);
        let next = log.generation + 1;
        let mut moved = false;
        for (name, group) in &mut found {
            if log.rows.get(name).is_none_or(|row| row.etag != group.etag) {
                log.rows.insert(
                    name.clone(),
                    Row {
                        etag: group.etag.clone(),
                        modified: now,
                        changed: next,
                    },
                );
                log.removed.remove(name);
                moved = true;
            }
            let row = &log.rows[name];
            (group.modified, group.changed) = (row.modified, row.changed);
        }
        let gone: Vec<String> = log.rows.keys().filter(|name| !found.contains_key(*name)).cloned().collect();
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

    fn look(&self) -> Look {
        let mut log = self.log();
        let groups = self.refresh(&mut log, &self.events.calendar());
        Look {
            generation: log.generation,
            groups,
            removed: log.removed.clone(),
        }
    }

    fn render(&self, group: &Group) -> Option<Item> {
        let writing = ical::Writing {
            zones: &self.zones,
            stamp: group.modified,
        };
        Some(Item {
            meta: group.meta(),
            ics: ical::render(&group.events, &writing).ok()?,
        })
    }

    /// What a device sent as `name`: the events of one `UID`.
    fn read(&self, name: &str, ics: &str) -> Result<ical::Resource, WriteError> {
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
        let mut found = ical::parse(ics, &reading, &origin).map_err(|why| WriteError::Invalid(why.to_string()))?;
        match (found.pop(), found.is_empty()) {
            (Some(one), true) => Ok(one),
            _ => Err(WriteError::Invalid("one UID to a resource".into())),
        }
    }

    fn put(&self, name: &str, ics: &str, precondition: &Precondition) -> Result<(Meta, bool), WriteError> {
        let mut log = self.log();
        let before = self.events.calendar();
        let found = self.refresh(&mut log, &before);
        let existing = found.get(name);
        match (precondition, existing) {
            (Precondition::Absent, Some(_)) => return Err(WriteError::PreconditionFailed),
            (Precondition::Version(wanted), have) if have.map(|group| &group.etag) != Some(wanted) => {
                return Err(WriteError::PreconditionFailed);
            }
            _ => {}
        }
        if let Some(event) = existing.and_then(Group::read_only) {
            return Err(read_only(event));
        }

        let sent = self.read(name, ics)?;
        if found.values().any(|group| group.uid == sent.uid && group.name != name) {
            return Err(WriteError::Forbidden("no-uid-conflict: another resource has this UID".into()));
        }
        let sent = with_ids(sent, existing, &before);
        let (replaced, added): (Vec<EventAction>, Vec<EventAction>) = sent
            .iter()
            .map(|event| kept_as(event, before.get(&event.id)))
            .partition(|action| matches!(action, EventAction::Replace { .. }));
        // What the device left out of the file is gone: changed meetings
        // first, the series last. It goes before anything new comes, which may
        // have its `UID`.
        let left_out = existing
            .iter()
            .flat_map(|group| group.events.iter().rev())
            .filter(|old| !sent.iter().any(|event| event.id == old.id))
            .map(|old| removal(&old.id));
        let actions = replaced.into_iter().chain(left_out).chain(added).collect();
        self.all_or_nothing(&before, actions).map_err(WriteError::Invalid)?;

        let after = self.refresh(&mut log, &self.events.calendar());
        let group = after
            .get(name)
            .ok_or_else(|| WriteError::Invalid("nothing of it was kept".into()))?;
        Ok((group.meta(), existing.is_none()))
    }

    fn delete(&self, name: &str, if_match: Option<&str>) -> Result<(), WriteError> {
        let mut log = self.log();
        let before = self.events.calendar();
        let found = self.refresh(&mut log, &before);
        let group = found.get(name).ok_or(WriteError::NotFound)?;
        if if_match.is_some_and(|wanted| wanted != group.etag) {
            return Err(WriteError::PreconditionFailed);
        }
        if let Some(event) = group.read_only() {
            return Err(read_only(event));
        }
        // A series takes its changed meetings with it. The meetings of a
        // series that isn't here go one by one.
        let series = &group.lead().id;
        let actions = group
            .events
            .iter()
            .rev()
            .filter(|event| event.of.as_ref().is_none_or(|of| of.series != *series))
            .map(|event| removal(&event.id))
            .collect();
        self.all_or_nothing(&before, actions).map_err(WriteError::Forbidden)?;
        self.refresh(&mut log, &self.events.calendar());
        Ok(())
    }

    /// Do `actions`, once the whole of it was tried on `before`.
    fn all_or_nothing(&self, before: &Calendar, actions: Vec<EventAction>) -> Result<(), String> {
        let mut trial = before.clone();
        for action in &actions {
            trial = trial.apply(&self.zones, action).map_err(|why| why.to_string())?;
        }
        for action in actions {
            self.events.execute(action).map_err(|why| why.to_string())?;
        }
        Ok(())
    }
}

fn removal(id: &EventId) -> EventAction {
    EventAction::Delete {
        id: id.clone(),
        scope: Scope::All,
        occurrence: None,
    }
}

/// The events a device sent, under the ids they have here, or get.
fn with_ids(sent: ical::Resource, existing: Option<&Group>, before: &Calendar) -> Vec<Event> {
    let existing = existing.filter(|group| group.uid == sent.uid);
    let base = base_of(&sent, existing, before);
    // The reader names every event after its `UID`.
    let based = |id: &EventId| EventId(id.0.replacen(&sent.uid, &base, 1));
    sent.events
        .iter()
        .map(|new| {
            let mut event = new.clone();
            event.id = based(&new.id);
            if let Some(of) = &mut event.of {
                of.series = based(&of.series);
            }
            if let Some(have) = existing.and_then(|group| group.counterpart(&event)) {
                event.id = have.id.clone();
            }
            event
        })
        .collect()
}

/// What the ids of a resource start with: its `UID`, or another when that is
/// the id of something else (hidden here, or another account's).
fn base_of(sent: &ical::Resource, existing: Option<&Group>, before: &Calendar) -> String {
    let uid = &sent.uid;
    let ids = |base: &str| -> Vec<EventId> { sent.events.iter().map(|new| EventId(new.id.0.replacen(uid, base, 1))).collect() };
    let free = |id: &EventId| {
        before.get(id).is_none_or(|have| {
            // The same event, hidden: it comes back.
            have.tombstone.is_some()
                && have
                    .outside
                    .as_ref()
                    .is_some_and(|outside| outside.integration == DEVICE && outside.uid == *uid)
        })
    };
    let first = [uid.clone(), format!("{DEVICE}:{uid}")];
    match existing {
        Some(group) => first
            .into_iter()
            .find(|base| ids(base).iter().any(|id| group.events.iter().any(|have| have.id == *id)))
            .unwrap_or_else(|| group.lead().id.0.clone()),
        None => first
            .into_iter()
            .chain((2..).map(|n| format!("{DEVICE}:{uid}:{n}")))
            .find(|base| ids(base).iter().all(free))
            .unwrap_or_else(|| uid.clone()),
    }
}

/// Keep an event a device sent, in place of `old`. What only Task or the
/// place it first came from says of it stays.
fn kept_as(sent: &Event, old: Option<&Event>) -> EventAction {
    let mut event = sent.clone();
    if event.title.trim().is_empty() {
        event.title = UNTITLED.into();
    }
    let Some(old) = old else {
        return EventAction::Add { event };
    };
    event.color = old.color;
    event.links.clone_from(&old.links);
    event.app.clone_from(&old.app);
    event.history.clone_from(&old.history);
    event.outside = match (&old.outside, event.outside) {
        (None, Some(new)) if new.extra.is_empty() => None,
        (Some(old), Some(new)) => Some(Outside {
            uid: new.uid,
            extra: new.extra,
            ..old.clone()
        }),
        (_, new) => new,
    };
    EventAction::Replace { event }
}

fn read_only(event: &Event) -> WriteError {
    let app = event.app.as_ref().map_or("An app", |app| app.app.as_str());
    WriteError::Forbidden(format!("{app} owns this event: it is changed there, not from a calendar app"))
}

/// The stretch of time to look for a resource in. A series whose rule nobody
/// here can lay out may meet at any time after it begins, and a device that
/// isn't told of it takes it for deleted.
fn range_for(group: &Group, range: Option<Range>) -> Option<Range> {
    let unreadable = group
        .lead()
        .recurrence
        .as_ref()
        .is_some_and(|recurrence| recurrence.rule().is_none());
    if unreadable {
        range.map(|range| Range { start: None, ..range })
    } else {
        range
    }
}

/// One request's view of a [`TaskStore`]. A device asks for thousands of
/// resources in one request, and each is found in the one look taken for it.
pub(crate) struct OneAnswer<'a, E, Z> {
    store: &'a TaskStore<E, Z>,
    look: OnceCell<Look>,
}

impl<E: Events, Z: Zones> OneAnswer<'_, E, Z> {
    fn look(&self) -> &Look {
        self.look.get_or_init(|| self.store.look())
    }
}

impl<E: Events, Z: Zones> Store for OneAnswer<'_, E, Z> {
    fn calendars(&self) -> Vec<CalendarInfo> {
        let (store, look) = (self.store, self.look());
        vec![CalendarInfo {
            slug: SLUG.into(),
            name: store.shown.name.clone(),
            color: store.shown.color.clone(),
            description: None,
            ctag: format!("{}-{}", store.boot, look.generation),
            sync_token: Some(store.token(look.generation)),
            writable: true,
        }]
    }

    fn items(&self, calendar: &str) -> Option<Vec<Meta>> {
        (calendar == SLUG).then(|| self.look().groups.values().map(Group::meta).collect())
    }

    fn get(&self, calendar: &str, name: &str) -> Option<Item> {
        if calendar != SLUG {
            return None;
        }
        self.store.render(self.look().groups.get(name)?)
    }

    fn changes(&self, calendar: &str, since: Option<&str>) -> Result<Changes, ChangesError> {
        if calendar != SLUG {
            return Err(ChangesError::NoSuchCalendar);
        }
        let look = self.look();
        let after = match since {
            None => 0,
            Some(token) => self.store.generation_of(token, look.generation).ok_or(ChangesError::StaleToken)?,
        };
        Ok(Changes {
            token: self.store.token(look.generation),
            changed: look
                .groups
                .values()
                .filter(|group| group.changed > after)
                .map(Group::meta)
                .collect(),
            removed: look
                .removed
                .iter()
                .filter(|(_, at)| **at > after)
                .map(|(name, _)| name.clone())
                .collect(),
        })
    }

    fn query(&self, calendar: &str, component: Option<&str>, range: Option<Range>) -> Option<Vec<Item>> {
        if calendar != SLUG {
            return None;
        }
        Some(
            self.look()
                .groups
                .values()
                .filter(|group| matches(&group.events, &self.store.zones, component, range_for(group, range)))
                .filter_map(|group| self.store.render(group))
                .collect(),
        )
    }

    fn put(&self, calendar: &str, name: &str, ics: &str, precondition: &Precondition) -> Result<(Meta, bool), WriteError> {
        if calendar != SLUG {
            return Err(WriteError::NotFound);
        }
        self.store.put(name, ics, precondition)
    }

    fn delete(&self, calendar: &str, name: &str, if_match: Option<&str>) -> Result<(), WriteError> {
        if calendar != SLUG {
            return Err(WriteError::NotFound);
        }
        self.store.delete(name, if_match)
    }
}
