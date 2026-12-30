//! How an outside calendar's changes and Task's meet. Pure: calendars,
//! records and what the server said go in, the actions to do and the new
//! record come out. Nothing is read from a clock or a network.
//!
//! **Two edits of one event are put together part by part.** The record
//! keeps, for each resource, what each part of it said when it last matched
//! the server ([`crate::Synced`]). A part (the title, the time, one date left
//! out) changed on one side only is taken from that side: a new time given
//! here stands when a guest only answered there, and goes out again. A part
//! changed on both sides is the outside's (CalDAV keeps one copy), and what
//! it said here is written down in the event's history
//! ([`EventAction::Note`]), never dropped silently.
//!
//! **A deletion is never guessed.** An event that isn't here is removed from
//! the server only when whoever keeps the events says it was deleted; one
//! that only can't be found stays, and is reported. More than a handful at
//! once ([`HANDFUL`]) is not sent at all.
//!
//! **What isn't here whole is never sent.** When an event of a resource
//! can't be kept, [`settle`] forgets the resource's record, so the rest of
//! it doesn't replace the whole on the server.
//!
//! The order a sync takes (the driver's, `caldav-client`): [`plan_pull`],
//! apply its actions, [`settle`]; [`plan_push`], each step sent, then
//! [`after_push`] (and [`plan_kept`]) or [`plan_refused`] for what the
//! server answered.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{
    cmp::Ordering,
    fmt::{self, Write},
};

use event::{Calendar, Event, EventAction, EventId, Outside, Replaces, Scope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Instant, When, Zoned};

use crate::{
    CalendarState, Outgoing, Pulled, Resource, Stored, Synced,
    merge::{Marks, Merged, SERIES, detached, followed, merged, of_which, part_of, property, said},
};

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
    /// Each resource taken in, with a hash of what is here of it once the
    /// actions are done: what [`settle`] checks.
    pub whole: BTreeMap<String, String>,
}

/// One thing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Put(Outgoing),
    Delete { href: String, etag: Option<String> },
}

/// What a push comes to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sending {
    pub steps: Vec<Step>,
    /// What is left as it is on the server though it isn't here, and why.
    pub problems: Vec<String>,
}

// ── the local view ──────────────────────────────────────────────────────

/// The events of one calendar object, as they are here: the series (or the
/// one-off) first, then its changed meetings.
#[derive(Debug, Clone)]
pub struct Local<'a> {
    pub uid: String,
    pub events: Vec<&'a Event>,
}

impl<'a> Local<'a> {
    fn lead(&self) -> &'a Event {
        self.events[0]
    }

    fn outside(&self) -> &'a Outside {
        self.lead().outside.as_ref().expect("a local resource starts with an outside event")
    }

    /// The event here that is `part` of the resource.
    fn part(&self, part: &str) -> Option<&'a Event> {
        self.events.iter().copied().find(|event| part_of(event) == part)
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

/// The place of an event among its resource's: the series, then its changed
/// meetings by date (or by the `RECURRENCE-ID` of one that is there without
/// its series).
fn order(event: &Event) -> (bool, Option<Date>, Option<&str>) {
    (event.of.is_some(), event.of.as_ref().map(|of| of.occurrence), detached(event))
}

fn in_order(a: &Event, b: &Event) -> Ordering {
    order(a).cmp(&order(b)).then_with(|| a.id.cmp(&b.id))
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
            members.sort_by(|a, b| in_order(a, b));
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
            group.events[1..].sort_by(|a, b| in_order(a, b));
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
    events.sort_by(|a, b| order(a).cmp(&order(b)));
    let mut hash = Fnv::new();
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

/// [`fingerprint`], whatever name the store gives a zone: it may know a file's
/// `local` by its real name. The hours on the wall stay.
fn as_kept<'a>(events: impl IntoIterator<Item = &'a Event>) -> String {
    let events: Vec<Event> = events
        .into_iter()
        .map(|event| {
            let mut event = event.clone();
            if let When::Timed { start, end } = &mut event.when {
                let length = start.instant.until(end.instant);
                *start = Zoned::utc(Instant(start.instant.0 + i64::from(start.offset.0)));
                *end = start.plus(length);
            }
            event
        })
        .collect();
    fingerprint(&events)
}

/// FNV-1a, 64 bits.
pub(crate) struct Fnv(pub(crate) u64);

impl Fnv {
    pub(crate) fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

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

/// What a resource of the server is to Task.
enum Found<'l, 'a> {
    /// Nothing here is it.
    New,
    Here(&'l Local<'a>),
    /// The event here with its `UID` is another resource, still on the
    /// server at this path.
    Twin(String),
}

/// `homes` is the path each `UID` was found at in this same pull.
fn find<'l, 'a>(
    locals: &'l [Local<'a>],
    homes: &BTreeMap<String, String>,
    state: &CalendarState,
    pulled: &Pulled,
    resource: &Resource,
) -> Found<'l, 'a> {
    if let Some(local) = locals.iter().find(|local| local.href() == Some(resource.href.as_str())) {
        return Found::Here(local);
    }
    let Some(uid) = uid_of(&resource.events) else { return Found::New };
    if let Some(home) = homes.get(&uid) {
        return Found::Twin(home.clone());
    }
    let Some(local) = locals.iter().find(|local| local.uid == uid) else {
        return Found::New;
    };
    match local.href() {
        Some(home) if state.synced.contains_key(home) && !pulled.removed.iter().any(|gone| gone == home) => Found::Twin(home.to_string()),
        _ => Found::Here(local),
    }
}

/// What taking the server's changes in comes to.
///
/// - A resource new to Task is added.
/// - One whose version we already have is left alone (the echo of our own
///   write).
/// - One changed on the server replaces the local copy, which keeps what is
///   only Task's (colour, links, history) and every part that was changed
///   only here. A part changed on both sides is the server's, and what it
///   said here is written in the history ([`Conflict`]).
/// - One removed on the server is tombstoned, a local edit of it noted. One
///   that is at another path now has only moved.
/// - A second resource with the `UID` of one that is here is left alone and
///   reported: neither is changed or removed.
pub fn plan_pull(calendar: &Calendar, integration: &str, state: &CalendarState, pulled: &Pulled, now: Instant) -> Planned {
    let locals = local_resources(calendar, integration, &state.href);
    let mut plan = Plan::new(calendar, integration, state, now);
    let mut homes: BTreeMap<String, String> = BTreeMap::new();
    for resource in &pulled.changed {
        let local = match find(&locals, &homes, state, pulled, resource) {
            Found::Twin(home) => {
                plan.leave_twin(resource, &home);
                continue;
            }
            Found::Here(local) => Some(local),
            Found::New => None,
        };
        if let Some(uid) = uid_of(&resource.events) {
            homes.insert(uid, resource.href.clone());
        }
        plan.take(local, Some(resource), Why::Pulled);
    }
    for href in &pulled.removed {
        if pulled.changed.iter().any(|resource| &resource.href == href) {
            continue;
        }
        if let Some(local) = locals.iter().find(|local| local.href() == Some(href.as_str()))
            && !homes.contains_key(&local.uid)
        {
            plan.take(Some(local), None, Why::Pulled);
        }
        plan.state.synced.remove(href);
    }
    for (href, why) in &pulled.unreadable {
        plan.report.problems.push(format!("{href}: {why}"));
    }
    plan.complete_records(&locals);
    plan.state.sync_token.clone_from(&pulled.sync_token);
    plan.state.ctag.clone_from(&pulled.ctag);
    plan.state.last_synced = Some(now);
    if plan.look_again {
        ask_for_everything(&mut plan.state);
    }
    plan.done()
}

/// The next pull lists the whole calendar, and gets what the record lacks.
fn ask_for_everything(state: &mut CalendarState) {
    state.sync_token = None;
    state.ctag = None;
}

/// The server wouldn't take a write of `uid` (it was changed since we
/// read it, or it is gone): what is on the server now (`fetched`) and what is
/// here are put together as in [`plan_pull`]; what was changed only here goes
/// out again with the next push. With no copy here (it was removed here, then
/// changed on the server) the server's is brought back.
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
    if let Some(why) = nothing_to_settle(uid, local, fetched) {
        plan.report.problems.push(format!("{uid}: {why}"));
        return plan.done();
    }
    plan.take(local, fetched, Why::Refused);
    if fetched.is_none()
        && let Some(local) = local
        && let Some(href) = local.href()
    {
        plan.state.synced.remove(href);
    }
    plan.done()
}

/// Why a refused write says nothing about the event here: what the server
/// has isn't it.
fn nothing_to_settle(uid: &str, local: Option<&Local<'_>>, fetched: Option<&Resource>) -> Option<&'static str> {
    match (local, fetched) {
        (Some(local), None) if local.etag().is_none() => {
            Some("the server wouldn't take it as a new event, and has nothing in its place: it is kept here")
        }
        (Some(_), Some(resource)) if uid_of(&resource.events).as_deref() != Some(uid) => {
            Some("another event is on the server in its place: it is kept here")
        }
        _ => None,
    }
}

/// The server took a write of `uid` and keeps something else than what it was
/// sent (`kept`): once [`after_push`] is done, that is a change of the
/// server's like any other.
pub fn plan_kept(calendar: &Calendar, integration: &str, state: &CalendarState, uid: &str, kept: &Resource, now: Instant) -> Planned {
    let locals = local_resources(calendar, integration, &state.href);
    let mut plan = Plan::new(calendar, integration, state, now);
    // Removed here while it was being sent: that goes out next time.
    if let Some(local) = locals.iter().find(|local| local.uid == uid) {
        plan.take(Some(local), Some(kept), Why::Kept);
    }
    plan.done()
}

/// Once a plan's actions were done: the record, without the resources that
/// aren't here as planned (`whole`, from [`Planned`]), and a line for each. An
/// event of theirs was refused, and sending the rest would take it off the
/// server. They are asked for again next time.
pub fn settle(
    calendar: &Calendar,
    integration: &str,
    state: &CalendarState,
    whole: &BTreeMap<String, String>,
) -> (CalendarState, Vec<String>) {
    let locals = local_resources(calendar, integration, &state.href);
    let mut state = state.clone();
    let mut problems = Vec::new();
    for (href, planned) in whole {
        let here = locals.iter().find(|local| local.href() == Some(href.as_str()));
        if here.is_some_and(|local| &as_kept(local.events.iter().copied()) == planned) {
            continue;
        }
        state.synced.remove(href);
        ask_for_everything(&mut state);
        problems.push(format!("{href}: not all of it could be kept here, so nothing is sent in its place"));
    }
    (state, problems)
}

fn marks_of<'a>(events: impl IntoIterator<Item = &'a Event>) -> BTreeMap<String, Marks> {
    events.into_iter().map(|event| (part_of(event), Marks::of(event))).collect()
}

/// Why a resource is being taken in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The server listed it as changed.
    Pulled,
    /// The server wouldn't take what we sent.
    Refused,
    /// The server keeps something else than what we sent.
    Kept,
}

struct Plan<'a> {
    calendar: &'a Calendar,
    integration: &'a str,
    now: Instant,
    actions: Vec<EventAction>,
    state: CalendarState,
    report: Report,
    whole: BTreeMap<String, String>,
    /// Ids given to new events in this plan, so two don't take one.
    taken: BTreeSet<EventId>,
    /// Something of the server's isn't in the record: list everything next time.
    look_again: bool,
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
            whole: BTreeMap::new(),
            taken: BTreeSet::new(),
            look_again: false,
        }
    }

    fn done(self) -> Planned {
        Planned {
            actions: self.actions,
            state: self.state,
            report: self.report,
            whole: self.whole,
        }
    }

    /// Two resources are one event by their `UID`: the one here stays, and
    /// the other is looked for again each time, to be found when that one goes.
    fn leave_twin(&mut self, resource: &Resource, home: &str) {
        self.report.problems.push(format!(
            "{}: the same event (by its UID) as {home}, which is the one shown; both are left as they are",
            resource.href
        ));
        self.look_again = true;
    }

    /// Records an earlier version wrote, made to say what this one keeps. One
    /// whose event isn't here doesn't tell why: the server is asked for the
    /// event again.
    fn complete_records(&mut self, locals: &[Local<'_>]) {
        let old: Vec<String> = self
            .state
            .synced
            .iter()
            .filter(|(_, synced)| synced.id.is_none())
            .map(|(href, _)| href.clone())
            .collect();
        for href in old {
            let Some(local) = locals.iter().find(|local| local.href() == Some(href.as_str())) else {
                self.state.synced.remove(&href);
                self.look_again = true;
                continue;
            };
            let Some(synced) = self.state.synced.get_mut(&href) else { continue };
            if synced.fingerprint == fingerprint(local.events.iter().copied()) {
                *synced = Synced::new(&synced.etag, &local.lead().id, local.events.iter().copied());
            } else {
                synced.id = Some(local.lead().id.clone());
            }
        }
    }

    /// The meeting of the two copies of one resource: `local` here, `remote`
    /// on the server (none: gone from it).
    fn take(&mut self, local: Option<&Local<'_>>, remote: Option<&Resource>, why: Why) {
        match (local, remote) {
            (None, None) => {}
            (None, Some(remote)) => self.add(remote, why),
            (Some(local), None) => self.gone(local, why),
            (Some(local), Some(remote)) => self.replace(local, remote, why),
        }
    }

    /// An id for a new event: the one wanted, or the nearest that is free.
    fn free_id(&mut self, wanted: &str) -> EventId {
        let (integration, calendar) = (self.integration, self.state.href.clone());
        let mut tried = 0_u32;
        loop {
            let id = EventId(match tried {
                0 => wanted.to_string(),
                1 => format!("{integration}:{wanted}"),
                2 => format!("{integration}:{calendar}:{wanted}"),
                n => format!("{integration}:{calendar}:{wanted}:{n}"),
            });
            if self.calendar.get(&id).is_none() && !self.taken.contains(&id) {
                self.taken.insert(id.clone());
                return id;
            }
            tried += 1;
        }
    }

    /// Put an event there. Two meetings of a series that is elsewhere share
    /// its `UID`, which [`EventAction::Add`] takes for one event twice.
    fn put(&mut self, event: Event, is_here: bool) {
        self.actions.push(if is_here || detached(&event).is_some() {
            EventAction::Replace { event }
        } else {
            EventAction::Add { event }
        });
    }

    /// The record of `remote`, of which `whole` is what is here once this is
    /// done.
    fn remember(&mut self, remote: &Resource, whole: &[Event]) {
        let Some(lead) = whole.iter().find(|event| event.of.is_none()).or_else(|| whole.first()) else {
            return;
        };
        let synced = Synced::new(&remote.etag, &lead.id, &remote.events);
        self.state.synced.insert(remote.href.clone(), synced);
        self.whole.insert(remote.href.clone(), as_kept(whole));
    }

    /// A resource we have no copy of: new there, or removed here. One removed
    /// here of which nothing Task keeps has changed (a guest answered) stays
    /// removed, at the version it is at now.
    fn add(&mut self, remote: &Resource, why: Why) {
        let Some(uid) = uid_of(&remote.events) else { return };
        let mut restored = why == Why::Refused;
        if let Some(synced) = self.state.synced.get_mut(&remote.href)
            && synced.id.is_some()
        {
            if synced.marks() == Some(marks_of(&remote.events)) {
                synced.etag.clone_from(&remote.etag);
                return;
            }
            restored = true;
        }
        let has_series = remote.events.iter().any(|event| part_of(event) == SERIES);
        let series = has_series.then(|| self.free_id(&uid));
        let mut whole = Vec::new();
        for event in &remote.events {
            let mut event = self.placed(event, series.as_ref());
            if restored && event.of.is_none() {
                event.history.push(event::Note {
                    at: self.now,
                    text: "Removed here, but changed on the outside calendar since: the outside version is back.".to_string(),
                });
            }
            self.put(event.clone(), false);
            whole.push(event);
        }
        self.remember(remote, &whole);
        self.report.created += 1;
    }

    /// An event of the server's as a new one here, in the series `series` if
    /// its own is in the same file.
    fn placed(&mut self, event: &Event, series: Option<&EventId>) -> Event {
        let mut event = event.clone();
        match (event.of.as_ref().map(|of| of.occurrence), series) {
            (Some(occurrence), Some(series)) => {
                event.of = Some(Replaces {
                    series: series.clone(),
                    occurrence,
                });
                event.id = EventId::occurrence(series, occurrence);
            }
            (None, Some(series)) if part_of(&event) == SERIES => event.id = series.clone(),
            _ => event.id = self.free_id(&event.id.0),
        }
        event
    }

    /// Both copies are here: put them together.
    fn replace(&mut self, local: &Local<'_>, remote: &Resource, why: Why) {
        let record = local.href().and_then(|href| self.state.synced.get(href)).cloned();
        if nothing_new(local, remote, record.as_ref(), why) {
            return;
        }
        let agreed = last_agreed(local, remote, record.as_ref(), why);
        let mut both = Both::new(local, remote, agreed, record.is_some());
        let series = match (both.series_here, both.series_there) {
            (Some(series), _) => Some(series.id.clone()),
            (None, Some(_)) => Some(self.free_id(&local.uid)),
            (None, None) => None,
        };
        for incoming in &remote.events {
            both.meet(incoming, |event| self.placed(event, series.as_ref()));
        }
        both.keep_what_is_only_here();
        self.write(local, remote, both);
    }

    /// Do what [`Both`] came to.
    fn write(&mut self, local: &Local<'_>, remote: &Resource, both: Both<'_>) {
        // Out before in: a meeting whose series arrives now gets the id the
        // meeting alone had.
        for id in both.gone {
            self.actions.push(EventAction::Delete {
                id,
                scope: Scope::All,
                occurrence: None,
            });
        }
        let mut whole = Vec::new();
        for (event, is_here) in both.whole {
            self.put(event.clone(), is_here);
            whole.push(event);
        }
        if let Some(old) = local.href().filter(|old| *old != remote.href) {
            self.state.synced.remove(old);
        }
        self.remember(remote, &whole);
        if both.lost.is_empty() {
            self.report.updated += 1;
            return;
        }
        let lost = both.lost.join("; ");
        if let Some(event) = whole.first() {
            self.actions.push(EventAction::Note {
                id: event.id.clone(),
                at: self.now,
                text: format!("The outside calendar's version was kept. The edit made here was dropped: {lost}"),
            });
        }
        self.report.conflicts.push(Conflict {
            uid: local.uid.clone(),
            title: local.lead().title.clone(),
            lost,
        });
    }

    /// The server no longer has it.
    fn gone(&mut self, local: &Local<'_>, why: Why) {
        if local.is_removed() {
            return;
        }
        let edited = local.etag().is_some()
            && (why == Why::Refused
                || local
                    .href()
                    .and_then(|href| self.state.synced.get(href))
                    .is_some_and(|synced| synced.fingerprint != fingerprint(local.events.iter().copied())));
        for event in &local.events {
            self.actions.push(EventAction::Tombstone {
                id: event.id.clone(),
                at: Some(self.now),
            });
        }
        if edited {
            let lost: Vec<String> = local.events.iter().map(|event| of_which(event, &said(event))).collect();
            let lost = lost.join("; ");
            self.actions.push(EventAction::Note {
                id: local.lead().id.clone(),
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

/// Whether the server's version is the one we already have: the echo of our
/// own write, or a write it kept as it was.
fn nothing_new(local: &Local<'_>, remote: &Resource, record: Option<&Synced>, why: Why) -> bool {
    let Some(record) = record else { return false };
    match why {
        Why::Pulled => {
            record.etag == remote.etag && local.etag() == Some(remote.etag.as_str()) && local.href() == Some(remote.href.as_str())
        }
        Why::Refused => false,
        Why::Kept => record.fingerprint == fingerprint(&remote.events),
    }
}

/// What the two sides said when they were last the same, part by part. None
/// when nobody knows.
fn last_agreed(local: &Local<'_>, remote: &Resource, record: Option<&Synced>, why: Why) -> Option<BTreeMap<String, Marks>> {
    // Our copy is from this very version: every difference was made here.
    if why != Why::Kept && local.etag() == Some(remote.etag.as_str()) {
        return Some(marks_of(&remote.events));
    }
    let here = || marks_of(local.events.iter().copied());
    match record {
        Some(record) if record.fingerprint == fingerprint(local.events.iter().copied()) => Some(here()),
        Some(record) => record.marks(),
        // Never sent: all of it is from here.
        None if local.etag().is_none() => None,
        // From another time (an account added again): nothing says it was
        // edited here.
        None => Some(here()),
    }
}

/// The two copies of one resource, on their way to being one.
struct Both<'r> {
    local: &'r Local<'r>,
    remote: &'r Resource,
    agreed: Option<BTreeMap<String, Marks>>,
    /// Whether all of it was here once, so a part that isn't was taken out.
    was_whole: bool,
    series_here: Option<&'r Event>,
    series_there: Option<&'r Event>,
    /// What is here afterwards, and whether an event with its id is already.
    whole: Vec<(Event, bool)>,
    gone: Vec<EventId>,
    lost: Vec<String>,
}

impl<'r> Both<'r> {
    fn new(local: &'r Local<'r>, remote: &'r Resource, agreed: Option<BTreeMap<String, Marks>>, was_whole: bool) -> Both<'r> {
        Both {
            local,
            remote,
            agreed,
            was_whole,
            series_here: local.part(SERIES),
            series_there: remote.events.iter().find(|event| part_of(event) == SERIES),
            whole: Vec::new(),
            gone: Vec::new(),
            lost: Vec::new(),
        }
    }

    fn agreed(&self, part: &str) -> Option<&Marks> {
        self.agreed.as_ref().and_then(|agreed| agreed.get(part))
    }

    /// One of the server's events meets the one here that is the same, or is
    /// placed as a new one.
    fn meet(&mut self, incoming: &Event, mut place: impl FnMut(&Event) -> Event) {
        let part = part_of(incoming);
        let base = self.agreed(&part);
        if let Some(have) = self.local.part(&part) {
            let Merged { event, lost } = merged(base, have, incoming);
            if !lost.is_empty() {
                self.lost.push(of_which(have, &lost));
            }
            self.whole.push((with_ours(event, have), true));
            return;
        }
        if self.was_whole && part != SERIES && base.is_some() {
            // Taken out here. It stays out, unless it was changed there since.
            if base == Some(&Marks::of(incoming)) {
                return;
            }
            self.lost.push(format!("the meeting of {part} was taken out"));
        }
        self.whole.push((place(incoming), false));
    }

    /// The events here the server doesn't have. A meeting changed here since
    /// stays, as long as the server's series still has that meeting; the
    /// others the server dropped, and are the series' own again.
    fn keep_what_is_only_here(&mut self) {
        let local = self.local;
        for have in &local.events {
            let part = part_of(have);
            if self.remote.events.iter().any(|incoming| part_of(incoming) == part) {
                continue;
            }
            let made_here = match &self.agreed {
                Some(agreed) => !agreed.contains_key(&part),
                None => have.outside.is_none(),
            };
            if made_here && let Some(kept) = self.in_their_series(have) {
                self.whole.push((kept, true));
                continue;
            }
            if self.agreed(&part) != Some(&Marks::of(have)) {
                self.lost.push(of_which(have, &said(have)));
            }
            self.gone.push(have.id.clone());
        }
        self.leave_in_what_is_changed();
    }

    /// A meeting changed here, as one of the series the server has now; none
    /// when that series is gone or leaves the meeting out.
    fn in_their_series(&self, meeting: &Event) -> Option<Event> {
        let date = meeting.of.as_ref()?.occurrence;
        if self.series_there?.except.contains(&date) {
            return None;
        }
        let (now, _) = self.whole.iter().find(|(event, _)| part_of(event) == SERIES)?;
        Some(followed(meeting.clone(), self.series_here?, now))
    }

    /// A date with a changed meeting isn't one that is left out.
    fn leave_in_what_is_changed(&mut self) {
        let Some(there) = self.series_there else { return };
        let changed: BTreeSet<Date> = self
            .whole
            .iter()
            .filter_map(|(event, _)| event.of.as_ref().map(|of| of.occurrence))
            .collect();
        for (event, _) in &mut self.whole {
            event.except.retain(|date| !changed.contains(date) || there.except.contains(date));
        }
    }
}

/// `event`, in the place of `have`: its id, its series, and what is only
/// Task's. Whether it is hidden is the server's to say: one cancelled there
/// stays hidden, one that is back there is shown again.
fn with_ours(event: Event, have: &Event) -> Event {
    Event {
        id: have.id.clone(),
        of: have.of.clone(),
        color: have.color,
        links: have.links.clone(),
        app: have.app.clone(),
        history: have.history.clone(),
        ..event
    }
}

// ── pushing ─────────────────────────────────────────────────────────────

/// More events than this are never removed from a calendar in one sync.
pub const HANDFUL: usize = 5;

/// Whether removing `gone` of a calendar's `of` resources at once looks more
/// like something went wrong here than like a person tidying up.
fn too_many(gone: usize, of: usize) -> bool {
    gone > HANDFUL || (gone > 1 && gone * 2 > of)
}

/// What whoever keeps Task's events knows of one that isn't among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absent {
    /// It was there, and was deleted.
    Deleted,
    /// It is there, but this version can't read it.
    Unreadable,
    /// There is no trace of it.
    Unknown,
}

/// What to send so the server has what is here: each new resource, each one
/// edited since it matched the server, and the removal of each that was
/// deleted here, by what `absent` says of its event. Resources the server
/// removed (tombstoned here) are left, and so is one that isn't here whole
/// ([`settle`]).
///
/// An event that isn't here for another reason stays on the server; one there
/// is no trace of here is asked for again, which is what may differ in the
/// record that comes back with the steps: use it from here on.
pub fn plan_push(
    calendar: &Calendar,
    integration: &str,
    state: &CalendarState,
    absent: impl Fn(&EventId) -> Absent,
) -> (Sending, CalendarState) {
    let locals = local_resources(calendar, integration, &state.href);
    let mut sending = Sending::default();
    let mut here: BTreeSet<&str> = BTreeSet::new();
    for local in &locals {
        here.extend(local.href());
        if !local.is_removed()
            && let Some(outgoing) = outgoing(local, state)
        {
            sending.steps.push(Step::Put(outgoing));
        }
    }

    let mut kept = state.clone();
    let mut deletes = Vec::new();
    for (href, synced) in &state.synced {
        let Some(id) = synced.id.as_ref().filter(|_| !here.contains(href.as_str())) else {
            continue;
        };
        let why = if calendar.get(id).is_some() {
            "its event is here, but not linked to it any more"
        } else {
            match absent(id) {
                Absent::Deleted => {
                    deletes.push(Step::Delete {
                        href: href.clone(),
                        etag: Some(synced.etag.clone()),
                    });
                    continue;
                }
                Absent::Unreadable => "its event is here, but this version of Task can't read it",
                Absent::Unknown => {
                    kept.synced.remove(href);
                    ask_for_everything(&mut kept);
                    "there is no trace of its event here: it is asked for again"
                }
            }
        };
        sending
            .problems
            .push(format!("{href}: left as it is on the outside calendar: {why}"));
    }
    if too_many(deletes.len(), state.synced.len()) {
        sending.problems.push(format!(
            "{} of {} events were deleted here since the last sync. That is a lot at once, so none was removed from the outside calendar: remove them there if it was meant",
            deletes.len(),
            state.synced.len()
        ));
    } else {
        sending.steps.append(&mut deletes);
    }
    (sending, kept)
}

/// What to send of a resource, if the server hasn't got it as it is here.
fn outgoing(local: &Local<'_>, state: &CalendarState) -> Option<Outgoing> {
    if let Some(etag) = local.etag() {
        // With no record it isn't known to be whole.
        let synced = state.synced.get(local.href()?)?;
        if synced.fingerprint == fingerprint(local.events.iter().copied()) {
            return None;
        }
        return Some(Outgoing {
            href: local.href().map(str::to_string),
            etag: Some(etag.to_string()),
            events: as_sent(local),
        });
    }
    Some(Outgoing {
        href: local.href().map(str::to_string),
        etag: None,
        events: as_sent(local),
    })
}

/// The events as they go out: a meeting changed here goes with what its
/// series carries (guests, alarms), so the server doesn't take it for one
/// without any.
fn as_sent(local: &Local<'_>) -> Vec<Event> {
    let series = local.outside();
    local
        .events
        .iter()
        .map(|event| {
            let mut event = (*event).clone();
            event.outside.get_or_insert_with(|| of_one_meeting(series));
            event
        })
        .collect()
}

/// A series' outside identity, for one meeting of it: not the properties that
/// say when the series meets.
fn of_one_meeting(series: &Outside) -> Outside {
    let of_series = |name: &str| matches!(property(name).as_str(), "RDATE" | "RRULE" | "EXRULE");
    Outside {
        extra: series.extra.iter().filter(|(name, _)| !of_series(name)).cloned().collect(),
        ..series.clone()
    }
}

/// The server took a write of the events `sent`: where it is and its version
/// go in each event's outside identity, and what was **sent** in the record. An
/// edit made while it was on its way is then still one to send.
pub fn after_push(calendar: &Calendar, state: &CalendarState, sent: &[Event], stored: &Stored) -> (Vec<EventAction>, CalendarState) {
    let mut state = state.clone();
    let mut actions = Vec::new();
    for event in sent {
        // One deleted meanwhile has nowhere to say it.
        if let Some(outside) = &event.outside
            && calendar.get(&event.id).is_some()
        {
            state.synced.remove(&outside.href);
            actions.push(EventAction::SetOutside {
                id: event.id.clone(),
                outside: Some(Outside {
                    href: stored.href.clone(),
                    etag: Some(stored.etag.clone()),
                    ..outside.clone()
                }),
            });
        }
    }
    if let Some(lead) = sent.iter().find(|event| event.of.is_none()).or_else(|| sent.first()) {
        state.synced.insert(stored.href.clone(), Synced::new(&stored.etag, &lead.id, sent));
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
/// until a person turns them on), known ones renamed, and ones the server
/// didn't list are kept as they are. A person says which are synced; a
/// listing that lacks one (a server in the middle of an upgrade) doesn't.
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
    merged
}
