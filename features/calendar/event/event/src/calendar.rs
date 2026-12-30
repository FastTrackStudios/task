//! The action on the calendar, and the rule for each.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use link::Link;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Instant, Rule, When, Zones};

use crate::{
    AppLink, Calendar, Color, Event, EventId, Note, Outside, Recurrence,
    range::{kept, series_on},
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
    /// Where the meeting being edited is now. For the whole series, every
    /// meeting takes its time and length, and the days move with it (drag a
    /// Tuesday to Wednesday and every Tuesday becomes a Wednesday).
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
    /// Change an event, or some of a recurring one's meetings. A meeting
    /// changed on its own (an override) may be named instead of its series:
    /// `ThisAndFollowing` and `All` are then for the series.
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
    /// Remove an event, or some of a recurring one's meetings. An override
    /// deleted by its own id is that meeting left out for `This`, and its
    /// series ended before it for `ThisAndFollowing`; for `All` it is the
    /// override alone, and the meeting is its series' again (what a calendar
    /// sync says when the change was taken back).
    Delete {
        id: EventId,
        scope: Scope,
        #[serde(default)]
        occurrence: Option<Date>,
    },
    /// Leave one meeting of a recurring event out (with whatever was changed
    /// about it), or put it back.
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
            EventAction::Delete { id, scope, occurrence } => next.delete(zones, id, *scope, *occurrence)?,
            EventAction::Skip { id, date, on } => {
                let event = next.writable(id)?;
                if !event.is_recurring() {
                    return Err(EventError::NotRecurring { id: id.clone() });
                }
                if *on {
                    event.except.insert(*date);
                    while let Some(gone) = next.override_on(id, *date).map(|event| event.id.clone()) {
                        next.events.remove(&gone);
                    }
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
        if let Some(of) = &master.of
            && scope != Scope::This
            && self.events.get(&of.series).is_some_and(Event::is_recurring)
        {
            let (series, date) = (of.series.clone(), of.occurrence);
            return self.edit(zones, &series, scope, Some(date), change, new_id);
        }
        // An editor sends the repeat back as it was: that is no change of it.
        let mut change = change.clone();
        if let (Some(Some(new)), Some(have)) = (&change.recurrence, &master.recurrence)
            && Recurrence::new(new).raw() == have.raw()
        {
            change.recurrence = None;
        }
        // Whoever moves an event says the instant. Its zone stays its own, so
        // one moved from another city keeps its hour where it is held.
        if let (Some(When::Timed { start, end }), When::Timed { start: held, .. }) = (&mut change.when, &master.when)
            && held.zone.fixed_offset().is_none()
        {
            for at in [start, end] {
                if let Some(there) = zones.zoned(&held.zone, at.instant) {
                    *at = there;
                }
            }
        }
        let change = &change;
        // Not a series (or a meeting already of its own): an edit is an edit.
        if !master.is_recurring() {
            if change.recurrence.is_some() && scope == Scope::This {
                return Err(EventError::ThisCantRepeat);
            }
            let edited = patched(&master, change, zones)?;
            self.events.insert(id.clone(), edited);
            return Ok(());
        }
        match scope {
            Scope::This => {
                if change.recurrence.is_some() {
                    return Err(EventError::ThisCantRepeat);
                }
                let date = occurrence.ok_or_else(|| EventError::NeedsOccurrence { id: id.clone() })?;
                self.change_meeting(zones, &master, date, change)?;
            }
            Scope::ThisAndFollowing => {
                let date = occurrence.ok_or_else(|| EventError::NeedsOccurrence { id: id.clone() })?;
                self.change_from(zones, &master, date, change, new_id)?;
            }
            Scope::All => {
                let date = occurrence.unwrap_or(master.when.start_date());
                if occurrence.is_some() && master.rule(zones).is_some() {
                    self.check_meeting(zones, &master, date)?;
                }
                self.change_series(zones, id, &master, date, change)?;
            }
        }
        Ok(())
    }

    /// Change the one meeting of `series` on `date`: it becomes an event of
    /// its own that stands for that meeting.
    pub(crate) fn change_meeting(&mut self, zones: &impl Zones, series: &Event, date: Date, change: &Change) -> Result<(), EventError> {
        self.check_meeting(zones, series, date)?;
        let base = match self.override_on(&series.id, date) {
            Some(have) => have.clone(),
            None => Event {
                id: self.free_id(EventId::occurrence(&series.id, date)),
                ..kept(series, date, zones)
            },
        };
        let edited = patched(&base, change, zones)?;
        self.events.insert(edited.id.clone(), edited);
        Ok(())
    }

    /// Whether `date` is a meeting of `series` (and not one left out), or
    /// one an override already stands for.
    pub(crate) fn check_meeting(&self, zones: &impl Zones, series: &Event, date: Date) -> Result<(), EventError> {
        if self.override_on(&series.id, date).is_some() {
            return Ok(());
        }
        let rule = series
            .rule(zones)
            .ok_or_else(|| EventError::RuleNotUnderstood { id: series.id.clone() })?;
        if !series.except.contains(&date) && rule.falls_on(series.when.start_date(), date) {
            Ok(())
        } else {
            Err(EventError::NotAnOccurrence {
                id: series.id.clone(),
                date,
            })
        }
    }

    /// Whether `series` has a meeting before `date`, laid out by its rule or
    /// changed on its own. When not, `date` and after is all of it.
    pub(crate) fn begins_before(&self, series: &Event, rule: &Rule, date: Date) -> bool {
        let start = series.when.start_date();
        let laid_out = date.plus_days(-1).map_or_else(Vec::new, |last| rule.dates(start, start, last));
        laid_out.iter().any(|on| !series.except.contains(on))
            || self
                .overrides_of(&series.id)
                .iter()
                .any(|event| event.of.as_ref().is_some_and(|of| of.occurrence < date))
    }

    /// `id`, or while that is another event's, `id-2`, `id-3` and so on: the
    /// same on every device that has the same events.
    pub(crate) fn free_id(&self, id: EventId) -> EventId {
        let mut free = id.clone();
        let mut n = 1;
        while self.events.contains_key(&free) {
            n += 1;
            free = EventId(format!("{id}-{n}"));
        }
        free
    }

    fn delete(&mut self, zones: &impl Zones, id: &EventId, scope: Scope, occurrence: Option<Date>) -> Result<(), EventError> {
        let event = self.writable(id)?.clone();
        // A meeting moved or changed: leaving it out, or ending with the one
        // before it, is for its series.
        if let Some(of) = &event.of
            && scope != Scope::All
            && self.events.get(&of.series).is_some_and(Event::is_recurring)
        {
            return self.delete(zones, &of.series, scope, Some(of.occurrence));
        }
        if !event.is_recurring() {
            // What still says it is a meeting of this one shows as an event
            // of its own: a person sees two, and deleted one.
            self.events.remove(id);
            return Ok(());
        }
        if scope == Scope::All {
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
                self.check_meeting(zones, &event, date)?;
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
                    return self.delete(zones, id, Scope::All, None);
                }
                let rule = event.rule(zones).ok_or_else(|| EventError::RuleNotUnderstood { id: id.clone() })?;
                if !self.begins_before(&event, &rule, date) {
                    return self.delete(zones, id, Scope::All, None);
                }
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
}

/// Whether an event may be in the calendar as it stands.
pub(crate) fn check(event: &Event) -> Result<(), EventError> {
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

/// `base` with the words and colour of `change`.
pub(crate) fn reworded(base: &Event, change: &Change) -> Result<Event, EventError> {
    let mut event = base.clone();
    if let Some(title) = &change.title {
        if title.trim().is_empty() {
            return Err(EventError::EmptyTitle);
        }
        event.title = title.trim().to_string();
    }
    if let Some(place) = &change.place {
        event.place.clone_from(place);
    }
    if let Some(notes) = &change.notes {
        event.notes.clone_from(notes);
    }
    if let Some(color) = change.color {
        event.color = color;
    }
    Ok(event)
}

/// `base`, one event or one meeting, with `change` made to it.
fn patched(base: &Event, change: &Change, zones: &impl Zones) -> Result<Event, EventError> {
    let mut event = reworded(base, change)?;
    if let Some(when) = &change.when {
        event.when = when.clone();
    }
    if let Some(recurrence) = &change.recurrence {
        event.recurrence = recurrence.as_deref().filter(|raw| !raw.trim().is_empty()).map(Recurrence::new);
        event.except.clear();
    }
    if event.is_recurring() {
        event = begun(event, zones);
    }
    check(&event)?;
    Ok(event)
}

/// One event that repeats from now on, as a series: it starts on the first
/// day its rule names ("every Wednesday", set on a Sunday, starts on the
/// Wednesday), and is no meeting of the series it may once have been of.
fn begun(event: Event, zones: &impl Zones) -> Event {
    let start = event.when.start_date();
    let first = event.rule(zones).and_then(|rule| rule.first_named(start));
    let when = match first {
        Some(first) if first != start => series_on(&event.when, first, zones),
        _ => event.when.clone(),
    };
    let outside = match &event.of {
        Some(_) => event.outside.as_ref().map(|outside| outside.beside(&event.id.0)),
        None => event.outside.clone(),
    };
    Event {
        when,
        of: None,
        outside,
        ..event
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
