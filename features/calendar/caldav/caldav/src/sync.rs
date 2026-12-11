//! How an outside calendar's changes and Task's meet. Pure: calendars,
//! records and what the server said go in, the actions to do and the new
//! record come out. Nothing is read from a clock or a network.
//!
//! **One rule decides every meeting of two edits: the outside copy wins, and
//! what lost is written down.** CalDAV keeps one copy and refuses a stale
//! write; Task's events merge. When both changed (found by a pull, or by the
//! server refusing a write with a stale ETag), the outside version is taken
//! in, and the local version that lost is recorded in the event's history
//! ([`EventAction::Note`]), never dropped silently.
//!
//! How an edit here is told from one already synced: the record keeps, for
//! each resource, a [`fingerprint`] of what it was when it last matched the
//! server. A resource whose fingerprint has moved was edited here.
//!
//! The order a sync takes (the driver's, `caldav-client`): [`plan_pull`],
//! apply its actions and keep its record; [`plan_push`], each step sent,
//! then [`after_push`] or [`plan_refused`] for what the server answered.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::{self, Write};

use event::{Calendar, Event, EventAction, EventId, Outside, Replaces, Scope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Instant, When};

use crate::{CalendarState, Outgoing, Pulled, Resource, Stored, Synced};

/// A local version that lost to the outside one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    pub uid: String,
    pub title: String,
    /// What the lost version said, as it was written in the event's history.
    pub lost: String,
}

/// What a sync of one calendar did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    /// Events that came in new.
    pub created: usize,
    /// Events changed by the server's version.
    pub updated: usize,
    /// Events the server no longer has: kept, hidden.
    pub tombstoned: usize,
    /// Sent to the server, new or changed.
    pub pushed: usize,
    /// Removed from the server, because they were removed here.
    pub deleted: usize,
    pub conflicts: Vec<Conflict>,
    /// Things that couldn't be done, in words (a path or an id, and why).
    pub problems: Vec<String>,
}

/// What a pull comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// To do, in order, to the calendar of events.
    pub actions: Vec<EventAction>,
    /// The calendar's record, after.
    pub state: CalendarState,
    pub report: Report,
}

/// One thing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Put(Outgoing),
    Delete { href: String, etag: Option<String> },
}

// ── the local view ──────────────────────────────────────────────────────

/// The events of one calendar object, as they are here: the series (or the
/// one-off) first, then its changed meetings.
#[derive(Debug, Clone)]
pub struct Local<'a> {
    pub uid: String,
    pub events: Vec<&'a Event>,
}

impl Local<'_> {
    fn lead(&self) -> &Event {
        self.events[0]
    }

    fn outside(&self) -> &Outside {
        self.lead().outside.as_ref().expect("a local resource starts with an outside event")
    }

    /// Its path on the server, once it has one.
    pub fn href(&self) -> Option<&str> {
        Some(self.outside().href.as_str()).filter(|href| !href.is_empty())
    }

    /// Its version on the server, once it has one.
    pub fn etag(&self) -> Option<&str> {
        self.outside().etag.as_deref()
    }

    pub fn is_removed(&self) -> bool {
        self.lead().tombstone.is_some()
    }
}

/// The calendar objects of `calendar` (a collection path) of one
/// integration that are in `events`.
pub fn local_resources<'a>(events: &'a Calendar, integration: &str, calendar: &str) -> Vec<Local<'a>> {
    let mut groups: BTreeMap<&str, Vec<&Event>> = BTreeMap::new();
    for event in events.iter() {
        if let Some(outside) = &event.outside
            && outside.integration == integration
            && outside.calendar == calendar
        {
            groups.entry(outside.uid.as_str()).or_default().push(event);
        }
    }
    let mut out: Vec<Local<'a>> = groups
        .into_iter()
        .map(|(uid, mut members)| {
            // The series (or the one-off) leads, then the rest by date.
            members.sort_by_key(|event| (event.of.is_some(), event.of.as_ref().map(|of| of.occurrence), event.id.clone()));
            Local {
                uid: uid.to_string(),
                events: members,
            }
        })
        .collect();
    // A meeting changed here has no outside identity of its own yet: it
    // belongs to the series it replaces.
    for event in events.iter().filter(|event| event.outside.is_none()) {
        if let Some(of) = &event.of
            && let Some(group) = out
                .iter_mut()
                .find(|group| group.events.iter().any(|member| member.id == of.series))
        {
            group.events.push(event);
            group.events[1..].sort_by_key(|event| (event.of.as_ref().map(|of| of.occurrence), event.id.clone()));
        }
    }
    out.retain(|group| group.events.first().is_some_and(|lead| lead.outside.is_some()));
    out
}

/// A short hash of what of an event goes to the server: its words, its time,
/// its rule and the dates left out, its changed meetings, and the properties
/// kept for the way back. Not its colour, links or history, which are Task's
/// own. Stable for as long as those types are written the same; if one
/// changes, the cost is that every resource is sent once more.
pub fn fingerprint<'a>(events: impl IntoIterator<Item = &'a Event>) -> String {
    let mut events: Vec<&Event> = events.into_iter().collect();
    events.sort_by_key(|event| (event.of.is_some(), event.of.as_ref().map(|of| of.occurrence)));
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    for event in events {
        // `write!` to a hash can't fail.
        let _ = write!(
            hash,
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?};",
            event.title,
            event.when,
            event.place,
            event.notes,
            event.recurrence.as_ref().map(event::Recurrence::raw),
            event.except,
            event.of.as_ref().map(|of| of.occurrence),
            event.outside.as_ref().map_or(&[][..], |outside| &outside.extra[..]),
        );
    }
    format!("{:016x}", hash.0)
}

/// FNV-1a, 64 bits.
struct Fnv(u64);

impl Write for Fnv {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

/// The `UID` a set of events is written under: the series' own outside
/// identity's, else its id.
pub fn uid_of(events: &[Event]) -> Option<String> {
    let lead = events.iter().find(|event| event.of.is_none()).or_else(|| events.first())?;
    Some(
        lead.outside
            .as_ref()
            .map_or_else(|| lead.id.0.clone(), |outside| outside.uid.clone()),
    )
}

// ── pulling ─────────────────────────────────────────────────────────────

/// What taking the server's changes in comes to.
///
/// - A resource new to Task is added.
/// - One whose version we already have is left alone (the echo of our own
///   write).
/// - One changed on the server, and not here since the last sync, replaces
///   the local copy, which keeps what is only Task's (colour, links, history).
/// - One changed on both: the server's replaces it, and the local version
///   is written in the history ([`Conflict`]).
/// - One removed on the server is tombstoned, a local edit of it noted.
pub fn plan_pull(calendar: &Calendar, integration: &str, state: &CalendarState, pulled: &Pulled, now: Instant) -> Planned {
    let locals = local_resources(calendar, integration, &state.href);
    let mut plan = Plan::new(calendar, integration, state, now);
    for resource in &pulled.changed {
        let local = locals
            .iter()
            .find(|local| local.href() == Some(resource.href.as_str()))
            .or_else(|| {
                resource.events.first().and_then(|first| {
                    locals
                        .iter()
                        .find(|local| Some(local.uid.as_str()) == first.outside.as_ref().map(|o| o.uid.as_str()))
                })
            });
        plan.take(local, Some(resource), false);
    }
    for href in &pulled.removed {
        if let Some(local) = locals.iter().find(|local| local.href() == Some(href.as_str())) {
            plan.take(Some(local), None, false);
        }
        plan.state.synced.remove(href);
    }
    for (href, why) in &pulled.unreadable {
        plan.report.problems.push(format!("{href}: {why}"));
    }
    plan.state.sync_token.clone_from(&pulled.sync_token);
    plan.state.ctag.clone_from(&pulled.ctag);
    plan.state.last_synced = Some(now);
    plan.done()
}

/// The server wouldn't take a write of `uid` (it was changed since we
/// read it, or it is gone): what is on the server now (`fetched`) wins, and
/// the version here is written in the history. With no copy here (it was
/// removed here, then changed on the server) the server's is brought back.
pub fn plan_refused(
    calendar: &Calendar,
    integration: &str,
    state: &CalendarState,
    uid: &str,
    fetched: Option<&Resource>,
    now: Instant,
) -> Planned {
    let locals = local_resources(calendar, integration, &state.href);
    let local = locals.iter().find(|local| local.uid == uid);
    let mut plan = Plan::new(calendar, integration, state, now);
    plan.take(local, fetched, true);
    if fetched.is_none()
        && let Some(local) = local
        && let Some(href) = local.href()
    {
        plan.state.synced.remove(href);
    }
    plan.done()
}

struct Plan<'a> {
    calendar: &'a Calendar,
    integration: &'a str,
    now: Instant,
    actions: Vec<EventAction>,
    state: CalendarState,
    report: Report,
    /// Ids given to new events in this plan, so two don't take one.
    taken: BTreeSet<EventId>,
}

impl<'a> Plan<'a> {
    fn new(calendar: &'a Calendar, integration: &'a str, state: &CalendarState, now: Instant) -> Plan<'a> {
        Plan {
            calendar,
            integration,
            now,
            actions: Vec::new(),
            state: state.clone(),
            report: Report::default(),
            taken: BTreeSet::new(),
        }
    }

    fn done(self) -> Planned {
        Planned {
            actions: self.actions,
            state: self.state,
            report: self.report,
        }
    }

    /// Whether the local copy was edited since it matched the server.
    fn edited_here(&self, local: &Local<'_>, forced: bool) -> bool {
        if forced {
            return true;
        }
        match local.href().and_then(|href| self.state.synced.get(href)) {
            Some(synced) => synced.fingerprint != fingerprint(local.events.iter().copied()),
            // Never matched: new here, and the server hasn't got it.
            None => local.etag().is_none(),
        }
    }

    /// The meeting of the two copies of one resource: `local` here, `remote`
    /// on the server (none: gone from it).
    fn take(&mut self, local: Option<&Local<'_>>, remote: Option<&Resource>, forced: bool) {
        match (local, remote) {
            (None, None) => {}
            (None, Some(remote)) => self.add(remote, forced),
            (Some(local), None) => self.gone(local, forced),
            (Some(local), Some(remote)) => self.replace(local, remote, forced),
        }
    }

    fn free_id(&self, uid: &str) -> EventId {
        let candidates = [
            uid.to_string(),
            format!("{}:{uid}", self.integration),
            format!("{}:{}:{uid}", self.integration, self.state.href),
        ];
        for candidate in candidates {
            let id = EventId(candidate);
            if self.calendar.get(&id).is_none() && !self.taken.contains(&id) {
                return id;
            }
        }
        EventId(format!("{}:{uid}", self.now.0))
    }

    /// A resource we have no copy of.
    fn add(&mut self, remote: &Resource, restored: bool) {
        let Some(first) = remote.events.first() else { return };
        let uid = first
            .outside
            .as_ref()
            .map_or_else(|| first.id.0.clone(), |outside| outside.uid.clone());
        let master_id = remote.events.iter().any(|event| event.of.is_none()).then(|| self.free_id(&uid));
        if let Some(id) = &master_id {
            self.taken.insert(id.clone());
        }
        for event in &remote.events {
            let mut event = event.clone();
            match (event.of.as_ref().map(|of| of.occurrence), &master_id) {
                (Some(occurrence), Some(master)) => {
                    event.of = Some(Replaces {
                        series: master.clone(),
                        occurrence,
                    });
                    event.id = EventId::occurrence(master, occurrence);
                }
                (None, Some(master)) => event.id = master.clone(),
                // Only a meeting, its series elsewhere: its own id stands.
                (_, None) => {}
            }
            if restored && event.of.is_none() {
                event.history.push(event::Note {
                    at: self.now,
                    text: "Removed here, but changed on the outside calendar since: the outside version is back.".to_string(),
                });
            }
            self.actions.push(EventAction::Add { event });
        }
        self.state.synced.insert(
            remote.href.clone(),
            Synced {
                etag: remote.etag.clone(),
                fingerprint: fingerprint(&remote.events),
            },
        );
        self.report.created += 1;
    }

    /// Both copies are here: take the server's.
    fn replace(&mut self, local: &Local<'_>, remote: &Resource, forced: bool) {
        // The version we already have: the echo of our own write.
        if !forced && local.etag() == Some(remote.etag.as_str()) {
            self.state.synced.entry(remote.href.clone()).or_insert_with(|| Synced {
                etag: remote.etag.clone(),
                fingerprint: fingerprint(&remote.events),
            });
            return;
        }
        let edited = self.edited_here(local, forced);
        let lead = local.lead();
        let series_id = local
            .events
            .iter()
            .find(|event| event.of.is_none())
            .map_or_else(|| lead.id.clone(), |event| event.id.clone());
        let mut matched: BTreeSet<EventId> = BTreeSet::new();
        for incoming in &remote.events {
            let counterpart = local.events.iter().find(|have| match (&have.of, &incoming.of) {
                (None, None) => true,
                (Some(have), Some(of)) => have.occurrence == of.occurrence,
                _ => false,
            });
            match counterpart {
                Some(have) => {
                    matched.insert(have.id.clone());
                    let mut event = incoming.clone();
                    event.id = have.id.clone();
                    if let Some(of) = &mut event.of {
                        of.series = series_id.clone();
                    }
                    event.color = have.color;
                    event.links.clone_from(&have.links);
                    event.app.clone_from(&have.app);
                    event.history.clone_from(&have.history);
                    event.tombstone = None;
                    self.actions.push(EventAction::Replace { event });
                }
                None => {
                    let mut event = incoming.clone();
                    match &incoming.of {
                        Some(of) => {
                            event.of = Some(Replaces {
                                series: series_id.clone(),
                                occurrence: of.occurrence,
                            });
                            event.id = EventId::occurrence(&series_id, of.occurrence);
                        }
                        None => event.id = series_id.clone(),
                    }
                    self.actions.push(EventAction::Add { event });
                }
            }
        }
        // A changed meeting the server no longer has: that meeting is the
        // series' again.
        for have in &local.events {
            if !matched.contains(&have.id) && have.of.is_some() {
                self.actions.push(EventAction::Delete {
                    id: have.id.clone(),
                    scope: Scope::All,
                    occurrence: None,
                });
            }
        }
        if edited {
            let lost = losing_version(&local.events, &remote.events);
            self.actions.push(EventAction::Note {
                id: series_id,
                at: self.now,
                text: format!("The outside calendar's version was kept. The edit made here was dropped: {lost}"),
            });
            self.report.conflicts.push(Conflict {
                uid: local.uid.clone(),
                title: lead.title.clone(),
                lost,
            });
        } else {
            self.report.updated += 1;
        }
        self.state.synced.insert(
            remote.href.clone(),
            Synced {
                etag: remote.etag.clone(),
                fingerprint: fingerprint(&remote.events),
            },
        );
    }

    /// The server no longer has it.
    fn gone(&mut self, local: &Local<'_>, forced: bool) {
        if local.is_removed() {
            return;
        }
        let edited = self.edited_here(local, forced) && local.etag().is_some();
        let lead_id = local.lead().id.clone();
        for event in &local.events {
            self.actions.push(EventAction::Tombstone {
                id: event.id.clone(),
                at: Some(self.now),
            });
        }
        if edited {
            let lost = losing_version(&local.events, &[]);
            self.actions.push(EventAction::Note {
                id: lead_id,
                at: self.now,
                text: format!("Removed on the outside calendar, so hidden here. The edit made here was dropped: {lost}"),
            });
            self.report.conflicts.push(Conflict {
                uid: local.uid.clone(),
                title: local.lead().title.clone(),
                lost,
            });
        }
        if let Some(href) = local.href() {
            self.state.synced.remove(href);
        }
        self.report.tombstoned += 1;
    }
}

/// What the local version said that the server's didn't: each field that
/// differs, as it was here. With no server version, the whole of it.
fn losing_version(local: &[&Event], remote: &[Event]) -> String {
    let Some(mine) = local.iter().find(|event| event.of.is_none()).or_else(|| local.first()) else {
        return String::new();
    };
    let theirs = remote.iter().find(|event| event.of.is_none()).or_else(|| remote.first());
    let mut parts: Vec<String> = Vec::new();
    let differs = |same: bool| theirs.is_none() || !same;
    if differs(theirs.is_some_and(|t| t.title == mine.title)) {
        parts.push(format!("title {:?}", mine.title));
    }
    if differs(theirs.is_some_and(|t| t.when == mine.when)) {
        parts.push(format!("when {}", describe_when(&mine.when)));
    }
    if differs(theirs.is_some_and(|t| t.place == mine.place)) && !mine.place.is_empty() {
        parts.push(format!("place {:?}", mine.place));
    }
    if differs(theirs.is_some_and(|t| t.notes == mine.notes)) && !mine.notes.is_empty() {
        parts.push(format!("notes {:?}", shortened(&mine.notes)));
    }
    if differs(
        theirs.is_some_and(|t| t.recurrence.as_ref().map(event::Recurrence::raw) == mine.recurrence.as_ref().map(event::Recurrence::raw)),
    ) {
        if let Some(rule) = &mine.recurrence {
            parts.push(format!("repeats {}", rule.raw()));
        } else {
            parts.push("no repeat".to_string());
        }
    }
    if differs(theirs.is_some_and(|t| t.except == mine.except)) && !mine.except.is_empty() {
        let dates: Vec<String> = mine.except.iter().map(ToString::to_string).collect();
        parts.push(format!("left out {}", dates.join(", ")));
    }
    let kept = local.iter().filter(|event| event.of.is_some()).count();
    let theirs_kept = remote.iter().filter(|event| event.of.is_some()).count();
    if kept != theirs_kept {
        parts.push(format!("{kept} changed meeting(s)"));
    }
    if parts.is_empty() {
        parts.push("a change outside what the title, time, place, notes and repeat say".to_string());
    }
    parts.join("; ")
}

fn describe_when(when: &When) -> String {
    match when {
        When::AllDay { first, days } => format!("{first}, {days} day(s)"),
        When::Timed { start, end } => format!("{} to {} ({})", start.instant, end.instant, start.zone),
    }
}

fn shortened(text: &str) -> String {
    const LIMIT: usize = 120;
    if text.chars().count() <= LIMIT {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(LIMIT).collect();
    cut.push('…');
    cut
}

// ── pushing ─────────────────────────────────────────────────────────────

/// What to send so the server has what is here: each new resource, each one
/// edited since it matched the server, and the removal of each that was
/// removed here. Resources the server removed (tombstoned here) are left.
pub fn plan_push(calendar: &Calendar, integration: &str, state: &CalendarState) -> Vec<Step> {
    let locals = local_resources(calendar, integration, &state.href);
    let mut steps = Vec::new();
    let mut here: BTreeSet<&str> = BTreeSet::new();
    for local in &locals {
        if let Some(href) = local.href() {
            here.insert(href);
        }
        if local.is_removed() {
            continue;
        }
        let events = || local.events.iter().map(|event| (*event).clone()).collect::<Vec<Event>>();
        match (local.href(), local.etag()) {
            (href, None) => steps.push(Step::Put(Outgoing {
                href: href.map(str::to_string),
                etag: None,
                events: events(),
            })),
            (Some(href), Some(etag)) => {
                let matches = state
                    .synced
                    .get(href)
                    .is_some_and(|synced| synced.fingerprint == fingerprint(local.events.iter().copied()));
                if !matches {
                    steps.push(Step::Put(Outgoing {
                        href: Some(href.to_string()),
                        etag: Some(etag.to_string()),
                        events: events(),
                    }));
                }
            }
            (None, Some(_)) => {}
        }
    }
    for (href, synced) in &state.synced {
        if !here.contains(href.as_str()) {
            steps.push(Step::Delete {
                href: href.clone(),
                etag: Some(synced.etag.clone()),
            });
        }
    }
    steps
}

/// The server took a write: where it is and its version go in each event's
/// outside identity and in the record.
pub fn after_push(
    calendar: &Calendar,
    integration: &str,
    state: &CalendarState,
    uid: &str,
    stored: &Stored,
) -> (Vec<EventAction>, CalendarState) {
    let locals = local_resources(calendar, integration, &state.href);
    let mut state = state.clone();
    let mut actions = Vec::new();
    if let Some(local) = locals.iter().find(|local| local.uid == uid) {
        for event in &local.events {
            let mut outside = event.outside.clone().unwrap_or_else(|| local.outside().clone());
            outside.href.clone_from(&stored.href);
            outside.etag = Some(stored.etag.clone());
            actions.push(EventAction::SetOutside {
                id: event.id.clone(),
                outside: Some(outside),
            });
        }
        // What was sent is what matched: fingerprint what the server now has.
        if let Some(old) = local.href().filter(|href| *href != stored.href) {
            state.synced.remove(old);
        }
        state.synced.insert(
            stored.href.clone(),
            Synced {
                etag: stored.etag.clone(),
                fingerprint: fingerprint(local.events.iter().copied()),
            },
        );
    }
    (actions, state)
}

/// Where a new resource goes on the server when nothing says otherwise:
/// the calendar's path and its `UID` as a file name, anything but letters,
/// digits and `-_.@` written as `%XX`. Every [`crate::Remote`] uses it, so a
/// write that is refused can be fetched at the same path.
pub fn resource_href(calendar: &str, uid: &str) -> String {
    let mut out = String::from(calendar);
    if !out.ends_with('/') {
        out.push('/');
    }
    for byte in uid.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'@') {
            out.push(char::from(byte));
        } else {
            // `write!` to a String can't fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out.push_str(".ics");
    out
}

/// The server removed a resource we asked it to: the record forgets it.
pub fn after_delete(state: &CalendarState, href: &str) -> CalendarState {
    let mut state = state.clone();
    state.synced.remove(href);
    state
}

/// What Task knows of the calendars a server listed: new ones are added (off,
/// until a person turns them on), known ones renamed, and ones the server no
/// longer lists are kept as they are, off.
pub fn merge_calendars(have: &BTreeMap<String, CalendarState>, found: &[crate::RemoteCalendar]) -> BTreeMap<String, CalendarState> {
    let mut merged = have.clone();
    for calendar in found {
        let state = merged
            .entry(calendar.href.clone())
            .or_insert_with(|| CalendarState::new(&calendar.href, &calendar.name));
        state.name.clone_from(&calendar.name);
        state.color.clone_from(&calendar.color);
        state.writable = calendar.writable;
    }
    for (href, state) in &mut merged {
        if !found.iter().any(|calendar| &calendar.href == href) {
            state.enabled = false;
        }
    }
    merged
}
