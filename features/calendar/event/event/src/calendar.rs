//! The action on the calendar, and the rule for each.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use link::Link;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, DateTime, Instant, When, Zones};

use crate::{
    AppLink, Calendar, Color, Event, EventId, Note, Outside, Recurrence,
    range::{meeting, when_on},
};

/// Which meetings of a recurring event an edit or a delete is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Just the one meeting, on `occurrence`: it becomes an event of its own
    /// (an override) that replaces that meeting.
    This,
    /// That meeting and every one after it: the series is split in two at
    /// `occurrence`, and the later half is the one changed.
    ThisAndFollowing,
    /// The whole series.
    All,
}

/// What an edit changes. Anything left out stays as it was; an empty change
/// is refused.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub place: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub color: Option<Color>,
    /// Where the meeting being edited moves to. For the whole series, the
    /// series moves by the same amount on the wall (drag a Tuesday to
    /// Wednesday and every Tuesday becomes a Wednesday).
    #[serde(default)]
    pub when: Option<When>,
    /// A new rule (`Some(Some(raw))`), or no repeat (`Some(None)`).
    #[serde(default)]
    pub recurrence: Option<Option<String>>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        *self == Change::default()
    }
}

/// Everything a person (or an app, or a sync) does to the calendar. As JSON
/// `{"action": "skip", "id": "service", "date": "2026-12-06", "on": true}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EventAction {
    /// A new event.
    Add {
        event: Event,
    },
    /// Put this event there: add it, or replace the one with its id (an
    /// app updating its own event; a sync).
    Replace {
        event: Event,
    },
    /// Change an event, or some of a recurring one's meetings.
    Edit {
        id: EventId,
        scope: Scope,
        /// The date of the meeting being edited (needed for `This` and
        /// `ThisAndFollowing` of a recurring event).
        #[serde(default)]
        occurrence: Option<Date>,
        change: Change,
        /// The id of the later half, when a series is split.
        #[serde(default)]
        new_id: Option<EventId>,
    },
    /// Remove an event, or some of a recurring one's meetings.
    Delete {
        id: EventId,
        scope: Scope,
        #[serde(default)]
        occurrence: Option<Date>,
    },
    /// Leave one meeting of a recurring event out, or put it back.
    Skip {
        id: EventId,
        date: Date,
        on: bool,
    },
    SetLink {
        id: EventId,
        link: Link,
        on: bool,
    },
    /// Record what the outside calendar knows it by.
    SetOutside {
        id: EventId,
        outside: Option<Outside>,
    },
    /// Mark it removed on the outside calendar (it stays, hidden), or clear
    /// the mark.
    Tombstone {
        id: EventId,
        at: Option<Instant>,
    },
    /// Write a line in its history.
    Note {
        id: EventId,
        at: Instant,
        text: String,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum EventError {
    #[error("no event {id}")]
    NoSuchEvent { id: EventId },
    #[error("event {id} already exists")]
    Exists { id: EventId },
    #[error("an event needs a title")]
    EmptyTitle,
    #[error("an event needs an id")]
    NoId,
    #[error("an event can't end before it starts")]
    EndsBeforeStart,
    #[error("an all-day event covers at least one day")]
    NoDays,
    #[error("{id} is already here, from the outside calendar")]
    AlreadySynced { id: EventId },
    #[error("{id} can't be a meeting of itself")]
    OverridesItself { id: EventId },
    #[error("{id} doesn't repeat")]
    NotRecurring { id: EventId },
    #[error("{app} owns {id}: Task doesn't change it")]
    ReadOnly { id: EventId, app: String },
    #[error("nothing to change")]
    NothingToChange,
    #[error("say which meeting: this edit is for one date of {id}")]
    NeedsOccurrence { id: EventId },
    #[error("{date} isn't a meeting of {id}")]
    NotAnOccurrence { id: EventId, date: Date },
    #[error("{id} repeats by a rule Task can't expand, so only the whole series can change")]
    RuleNotUnderstood { id: EventId },
    #[error("splitting {id} needs the id of the new series")]
    NeedsNewId { id: EventId },
    #[error("one meeting can't be given a repeat of its own")]
    ThisCantRepeat,
}

impl Calendar {
    /// The calendar after `action`, or why it can't be done. Pure: nothing
    /// is changed here. `zones` says what a wall-clock time means on a given
    /// day, so a meeting that moves keeps its time on the wall.
    ///
    /// # Errors
    ///
    /// One [`EventError`] for each way an action can be refused.
    pub fn apply(&self, zones: &impl Zones, action: &EventAction) -> Result<Calendar, EventError> {
        let mut next = self.clone();
        match action {
            EventAction::Add { event } => {
                check(event)?;
                if self.events.contains_key(&event.id) {
                    return Err(EventError::Exists { id: event.id.clone() });
                }
                if let Some(outside) = &event.outside
                    && let Some(have) = self.find_outside(outside, event.of.as_ref().map(|of| of.occurrence))
                {
                    return Err(EventError::AlreadySynced { id: have.id.clone() });
                }
                next.events.insert(event.id.clone(), event.clone());
            }
            EventAction::Replace { event } => {
                check(event)?;
                let mut event = event.clone();
                if let Some(before) = self.events.get(&event.id)
                    && event.history.is_empty()
                {
                    event.history = before.history.clone();
                }
                next.events.insert(event.id.clone(), event);
            }
            EventAction::Edit {
                id,
                scope,
                occurrence,
                change,
                new_id,
            } => {
                if change.is_empty() {
                    return Err(EventError::NothingToChange);
                }
                next.edit(zones, id, *scope, *occurrence, change, new_id.as_ref())?;
            }
            EventAction::Delete { id, scope, occurrence } => next.delete(id, *scope, *occurrence)?,
            EventAction::Skip { id, date, on } => {
                let event = next.writable(id)?;
                if !event.is_recurring() {
                    return Err(EventError::NotRecurring { id: id.clone() });
                }
                if *on {
                    event.except.insert(*date);
                } else {
                    event.except.remove(date);
                }
            }
            EventAction::SetLink { id, link, on } => {
                let event = next.writable_any(id)?;
                event.links.retain(|have| have != link);
                if *on {
                    event.links.push(link.clone());
                }
            }
            EventAction::SetOutside { id, outside } => next.writable_any(id)?.outside = outside.clone(),
            EventAction::Tombstone { id, at } => next.writable_any(id)?.tombstone = *at,
            EventAction::Note { id, at, text } => next.writable_any(id)?.history.push(Note {
                at: *at,
                text: text.clone(),
            }),
        }
        Ok(next)
    }

    fn found(&mut self, id: &EventId) -> Result<&mut Event, EventError> {
        self.events.get_mut(id).ok_or_else(|| EventError::NoSuchEvent { id: id.clone() })
    }

    /// The event `id`, to change by a person: not one an app owns.
    fn writable(&mut self, id: &EventId) -> Result<&mut Event, EventError> {
        let event = self.found(id)?;
        match &event.app {
            Some(app) if app.read_only => Err(EventError::ReadOnly {
                id: id.clone(),
                app: app.app.clone(),
            }),
            _ => Ok(event),
        }
    }

    /// The event `id`, for what its owner or a sync writes beside it.
    fn writable_any(&mut self, id: &EventId) -> Result<&mut Event, EventError> {
        self.found(id)
    }

    fn edit(
        &mut self,
        zones: &impl Zones,
        id: &EventId,
        scope: Scope,
        occurrence: Option<Date>,
        change: &Change,
        new_id: Option<&EventId>,
    ) -> Result<(), EventError> {
        let master = self.writable(id)?.clone();
        // Not a series (or a meeting already of its own): an edit is an edit.
        if !master.is_recurring() {
            if change.recurrence.is_some() && scope == Scope::This {
                return Err(EventError::ThisCantRepeat);
            }
            let moved = patched(&master, change, None, zones, &master)?;
            self.events.insert(id.clone(), moved);
            return Ok(());
        }
        let start = master.when.start_date();
        let named = occurrence.filter(|date| *date != start || scope != Scope::All);
        match scope {
            Scope::This => {
                if change.recurrence.is_some() {
                    return Err(EventError::ThisCantRepeat);
                }
                let date = occurrence.ok_or_else(|| EventError::NeedsOccurrence { id: id.clone() })?;
                self.check_meeting(&master, date)?;
                let existing = self
                    .overrides_of(id)
                    .into_iter()
                    .find(|event| event.of.as_ref().is_some_and(|of| of.occurrence == date))
                    .cloned();
                let base = existing.unwrap_or_else(|| meeting(&master, date, zones));
                let edited = patched(&base, change, None, zones, &base)?;
                self.events.insert(edited.id.clone(), edited);
            }
            Scope::ThisAndFollowing => {
                let date = named.ok_or_else(|| EventError::NeedsOccurrence { id: id.clone() })?;
                if date <= start {
                    return self.edit(zones, id, Scope::All, None, change, None);
                }
                self.check_meeting(&master, date)?;
                let rule = master
                    .recurrence
                    .as_ref()
                    .and_then(Recurrence::rule)
                    .ok_or_else(|| EventError::RuleNotUnderstood { id: id.clone() })?;
                let later_id = new_id.cloned().ok_or_else(|| EventError::NeedsNewId { id: id.clone() })?;
                if self.events.contains_key(&later_id) {
                    return Err(EventError::Exists { id: later_id });
                }
                // The earlier half stops the day before; the later one is this
                // meeting carrying on, with what was left out and moved after it.
                let earlier = Event {
                    recurrence: Some(Recurrence::from_rule(&rule.ending_before(start, date))),
                    except: master.except.iter().copied().filter(|except| *except < date).collect(),
                    ..master.clone()
                };
                let base = Event {
                    id: later_id.clone(),
                    when: when_on(&master, date, zones),
                    recurrence: Some(Recurrence::from_rule(&rule.starting_at(start, date))),
                    except: master.except.iter().copied().filter(|except| *except >= date).collect(),
                    outside: None,
                    history: Vec::new(),
                    ..master.clone()
                };
                let later = patched(&base, change, Some(date), zones, &base)?;
                let moved: Vec<EventId> = self
                    .overrides_of(id)
                    .into_iter()
                    .filter(|event| event.of.as_ref().is_some_and(|of| of.occurrence >= date))
                    .map(|event| event.id.clone())
                    .collect();
                for override_id in moved {
                    if let Some(of) = self.events.get_mut(&override_id).and_then(|event| event.of.as_mut()) {
                        of.series = later_id.clone();
                    }
                }
                self.events.insert(id.clone(), earlier);
                self.events.insert(later_id, later);
            }
            Scope::All => {
                let date = occurrence.unwrap_or(start);
                if occurrence.is_some() && master.recurrence.as_ref().and_then(Recurrence::rule).is_some() {
                    self.check_meeting(&master, date)?;
                }
                let edited = patched(&master, change, Some(date), zones, &master)?;
                self.events.insert(id.clone(), edited);
            }
        }
        Ok(())
    }

    /// Whether `date` is a meeting of `series` (and not one left out).
    fn check_meeting(&self, series: &Event, date: Date) -> Result<(), EventError> {
        let rule = series
            .recurrence
            .as_ref()
            .and_then(Recurrence::rule)
            .ok_or_else(|| EventError::RuleNotUnderstood { id: series.id.clone() })?;
        let is_one = !series.except.contains(&date) && rule.dates(series.when.start_date(), date, date).contains(&date);
        if is_one {
            Ok(())
        } else {
            Err(EventError::NotAnOccurrence {
                id: series.id.clone(),
                date,
            })
        }
    }

    fn delete(&mut self, id: &EventId, scope: Scope, occurrence: Option<Date>) -> Result<(), EventError> {
        let event = self.writable(id)?.clone();
        // A meeting moved or changed: deleting it leaves that date out of its series.
        if let (Scope::This, Some(of)) = (scope, &event.of) {
            self.events.remove(id);
            if let Some(series) = self.events.get_mut(&of.series) {
                series.except.insert(of.occurrence);
            }
            return Ok(());
        }
        if !event.is_recurring() || scope == Scope::All {
            self.events.remove(id);
            let overridden: Vec<EventId> = self.overrides_of(id).into_iter().map(|event| event.id.clone()).collect();
            for gone in overridden {
                self.events.remove(&gone);
            }
            return Ok(());
        }
        let date = occurrence.ok_or_else(|| EventError::NeedsOccurrence { id: id.clone() })?;
        let start = event.when.start_date();
        match scope {
            Scope::This => {
                self.check_meeting_or_override(&event, date)?;
                let replaced: Vec<EventId> = self
                    .overrides_of(id)
                    .into_iter()
                    .filter(|over| over.of.as_ref().is_some_and(|of| of.occurrence == date))
                    .map(|over| over.id.clone())
                    .collect();
                for gone in replaced {
                    self.events.remove(&gone);
                }
                self.found(id)?.except.insert(date);
            }
            Scope::ThisAndFollowing => {
                if date <= start {
                    return self.delete(id, Scope::All, None);
                }
                let rule = event
                    .recurrence
                    .as_ref()
                    .and_then(Recurrence::rule)
                    .ok_or_else(|| EventError::RuleNotUnderstood { id: id.clone() })?;
                let later: Vec<EventId> = self
                    .overrides_of(id)
                    .into_iter()
                    .filter(|over| over.of.as_ref().is_some_and(|of| of.occurrence >= date))
                    .map(|over| over.id.clone())
                    .collect();
                for gone in later {
                    self.events.remove(&gone);
                }
                let series = self.found(id)?;
                series.recurrence = Some(Recurrence::from_rule(&rule.ending_before(start, date)));
                series.except.retain(|except| *except < date);
            }
            Scope::All => {}
        }
        Ok(())
    }

    /// A date that is a meeting, or one an override already stands for.
    fn check_meeting_or_override(&self, series: &Event, date: Date) -> Result<(), EventError> {
        let overridden = self
            .overrides_of(&series.id)
            .iter()
            .any(|over| over.of.as_ref().is_some_and(|of| of.occurrence == date));
        if overridden { Ok(()) } else { self.check_meeting(series, date) }
    }
}

/// Whether an event may be in the calendar as it stands.
fn check(event: &Event) -> Result<(), EventError> {
    if event.id.0.trim().is_empty() {
        return Err(EventError::NoId);
    }
    if event.title.trim().is_empty() {
        return Err(EventError::EmptyTitle);
    }
    match &event.when {
        When::Timed { start, end } if end.instant < start.instant => return Err(EventError::EndsBeforeStart),
        When::AllDay { days: 0, .. } => return Err(EventError::NoDays),
        _ => {}
    }
    if event.of.as_ref().is_some_and(|of| of.series == event.id) {
        return Err(EventError::OverridesItself { id: event.id.clone() });
    }
    Ok(())
}

/// `base` with `change` made to it. `occurrence` is the meeting `change.when`
/// speaks of, when `base` is a series (the series then moves by the same
/// amount); `original` is the event the change was asked of.
fn patched(base: &Event, change: &Change, occurrence: Option<Date>, zones: &impl Zones, original: &Event) -> Result<Event, EventError> {
    let mut event = base.clone();
    if let Some(title) = &change.title {
        if title.trim().is_empty() {
            return Err(EventError::EmptyTitle);
        }
        event.title = title.trim().to_string();
    }
    if let Some(place) = &change.place {
        event.place = place.clone();
    }
    if let Some(notes) = &change.notes {
        event.notes = notes.clone();
    }
    if let Some(color) = change.color {
        event.color = color;
    }
    if let Some(recurrence) = &change.recurrence {
        event.recurrence = recurrence.as_deref().filter(|raw| !raw.trim().is_empty()).map(Recurrence::new);
        event.except.clear();
    }
    if let Some(when) = &change.when {
        event.when = match (original.is_recurring(), occurrence) {
            (true, Some(date)) => shifted(original, date, when, zones),
            _ => when.clone(),
        };
        check(&event)?;
    }
    Ok(event)
}

/// `series` moved so that its meeting on `date` becomes `new`: the same
/// distance on the wall, the new length, the new zone.
fn shifted(series: &Event, date: Date, new: &When, zones: &impl Zones) -> When {
    match (&series.when, new) {
        (When::AllDay { first, .. }, When::AllDay { first: moved_to, days }) => When::AllDay {
            first: first.plus_days(moved_to.days_after(date)).unwrap_or(*first),
            days: *days,
        },
        (
            When::Timed { start, .. },
            When::Timed {
                start: new_start,
                end: new_end,
            },
        ) => {
            let was = crate::range::occurrence_start(series, date, zones).map_or_else(|| start.local(), |at| at.local());
            let delta = new_start.local().wall_seconds() - was.wall_seconds();
            let wall = DateTime::from_wall_seconds(start.local().wall_seconds() + delta).unwrap_or_else(|| start.local());
            let moved = zones
                .at_local(&new_start.zone, wall)
                .unwrap_or_else(|| time::Zoned::new(start.instant.plus(time::Duration(delta)), new_start.zone.clone(), new_start.offset));
            let length = new_start.instant.until(new_end.instant);
            let end_at = moved.instant.plus(length);
            let end = zones
                .zoned(&new_end.zone, end_at)
                .unwrap_or_else(|| time::Zoned::new(end_at, new_end.zone.clone(), new_end.offset));
            When::Timed { start: moved, end }
        }
        // All day to timed or back: there is no distance to keep.
        (_, new) => new.clone(),
    }
}

/// An app's link for an event, as a one-line helper for the apps that make them.
pub fn app_event(app: &str, link: &str, read_only: bool) -> AppLink {
    AppLink {
        app: app.to_string(),
        link: link.to_string(),
        read_only,
    }
}
