//! A series changed as a whole, or from one meeting on: what its rule
//! becomes, where its meetings are now, and what that does to the ones left
//! out and the ones changed on their own.

use alloc::{boxed::Box, collections::BTreeSet, format, vec::Vec};

use time::{Date, Moved, Rule, When, Zones};

use crate::{
    Calendar, Change, Event, EventError, EventId, Outside, Recurrence, Replaces,
    calendar::{check, reworded},
    range::{kept, placed_on, series_on},
};

impl Event {
    /// The rule it repeats by, with its end as a date on the event's own
    /// wall (an outside calendar gives it as a moment in UTC, which is
    /// another date in half the world).
    pub(crate) fn rule(&self, zones: &impl Zones) -> Option<Rule> {
        self.recurrence
            .as_ref()
            .and_then(Recurrence::rule)
            .map(|rule| rule.read_for(&self.when, zones))
    }
}

/// Where a change to a series left the meeting that was on a date.
enum Went {
    /// Every meeting is on its date still.
    Nowhere,
    /// The series was dragged to other days.
    Along(Box<Moved>),
    /// It repeats by another rule, from this first date, and was dragged by
    /// so many days with it: only the dates both rules have are meetings
    /// still.
    ByRule(Rule, Date, i64),
    /// It doesn't repeat any more.
    Away,
}

impl Went {
    fn date(&self, old: Date) -> Option<Date> {
        match self {
            Went::Nowhere => Some(old),
            // Not every rule can say where a drag put a meeting (one of "every
            // week in summer", in autumn): such a one is no meeting of it.
            Went::Along(moved) => moved.date(old).filter(|on| moved.rule.falls_on(moved.start, *on)),
            // The new rule may only say in words what the drag did: a meeting
            // is looked for where the drag took it before where it was.
            Went::ByRule(rule, first, by) => [old.plus_days(*by), Some(old)]
                .into_iter()
                .flatten()
                .find(|on| rule.falls_on(*first, *on)),
            Went::Away => None,
        }
    }
}

impl Calendar {
    /// The stored event that stands for the meeting of `series` on `date`.
    pub(crate) fn override_on(&self, series: &EventId, date: Date) -> Option<&Event> {
        self.overrides_of(series)
            .into_iter()
            .find(|event| event.of.as_ref().is_some_and(|of| of.occurrence == date))
    }

    /// Change `series` from its meeting on `date` on: it ends the day before,
    /// and a new series, `new_id`, carries on from there with the change.
    pub(crate) fn change_from(
        &mut self,
        zones: &impl Zones,
        series: &Event,
        date: Date,
        change: &Change,
        new_id: Option<&EventId>,
    ) -> Result<(), EventError> {
        let start = series.when.start_date();
        if date <= start {
            let date = if self.override_on(&series.id, date).is_some() {
                date
            } else {
                start
            };
            return self.change_series(zones, &series.id, series, date, change);
        }
        self.check_meeting(zones, series, date)?;
        let rule = series
            .rule(zones)
            .ok_or_else(|| EventError::RuleNotUnderstood { id: series.id.clone() })?;
        if !self.begins_before(series, &rule, date) {
            return self.change_series(zones, &series.id, series, date, change);
        }
        // A meeting changed on one device can be left over where another
        // ended the series or moved it away. The later half is then what the
        // rule gives after it; when that is nothing, it is this one meeting.
        let first = date.plus_days(-1).and_then(|before| rule.next_after(start, before));
        if first.is_none() && change.recurrence.is_none() {
            return self.change_meeting(zones, series, date, change);
        }
        let first = first.unwrap_or(date);
        let later_id = new_id.cloned().ok_or_else(|| EventError::NeedsNewId { id: series.id.clone() })?;
        if self.events.contains_key(&later_id) {
            return Err(EventError::Exists { id: later_id });
        }
        // The later half takes along what was left out and changed from here
        // on, and is another event to an outside calendar, with the alarms
        // and guests this one has there.
        let later = Event {
            when: series_on(&series.when, first, zones),
            recurrence: Some(Recurrence::from_rule(&rule.starting_at(start, first))),
            except: series.except.iter().copied().filter(|except| *except >= date).collect(),
            outside: series.outside.as_ref().map(|outside| outside.beside(&later_id.0)),
            history: Vec::new(),
            id: later_id,
            ..series.clone()
        };
        self.change_series(zones, &series.id, &later, date, change)?;
        let earlier = Event {
            recurrence: Some(Recurrence::from_rule(&rule.ending_before(start, date))),
            except: series.except.iter().copied().filter(|except| *except < date).collect(),
            ..series.clone()
        };
        self.events.insert(earlier.id.clone(), earlier);
        Ok(())
    }

    /// Put `base` in the calendar with `change` made to all of it. `base` is
    /// the series `was` itself, or its later half once it was split; `date`
    /// is the meeting the change was made on, and `change.when` is where that
    /// meeting is now.
    ///
    /// - The meetings left out stay left out, on the days they are on now.
    /// - A meeting changed on its own follows in everything that was still
    ///   the series' own, and keeps what was its own. One whose date is no
    ///   meeting any more after a drag, or another changed meeting's, is an
    ///   event of its own from then on; a new repeat takes the ones it
    ///   doesn't have with it.
    /// - The meeting that was dragged is where it was dropped.
    pub(crate) fn change_series(
        &mut self,
        zones: &impl Zones,
        was: &EventId,
        base: &Event,
        date: Date,
        change: &Change,
    ) -> Result<(), EventError> {
        let own = self.override_on(was, date).cloned();
        let laid_out = own.is_none();
        let shown = own.unwrap_or_else(|| kept(base, date, zones));
        // Dropped where it began is no move.
        let mut change = change.clone();
        if change.when.as_ref() == Some(&shown.when) {
            change.when = None;
        }

        let (now, went) = changed(base, &shown, date, &change, zones)?;
        let since = if was == &base.id { None } else { Some(date) };
        let mut overrides: Vec<Event> = self
            .overrides_of(was)
            .into_iter()
            .filter(|event| since.is_none_or(|since| event.of.as_ref().is_some_and(|of| of.occurrence >= since)))
            .cloned()
            .collect();
        // All out before any goes back: a series moved by a week gives one
        // meeting the id another had.
        for event in &overrides {
            self.events.remove(&event.id);
        }
        // Where the rule can't say it, the one that was dragged is still where
        // it was dropped: changed on its own, then.
        if laid_out && matches!(went, Went::Along(_)) && went.date(date) != change.when.as_ref().map(When::start_date) {
            overrides.push(shown);
        }
        // The one the change was made on comes first: it is the series' when
        // another ends up on its day.
        overrides.sort_by_key(|event| event.of.as_ref().is_none_or(|of| of.occurrence != date));
        for event in overrides {
            if let Some(event) = followed(event, base, &now, date, &change, &went, zones)? {
                self.keep(event, &now);
            }
        }
        self.events.insert(now.id.clone(), now);
        Ok(())
    }

    /// Put a changed meeting back that followed `series`, under the one id
    /// its series and date give it. One that has no date there, or whose date
    /// another changed meeting has, stays as an event of its own: what a
    /// person wrote in it is never lost to a drag.
    fn keep(&mut self, mut event: Event, series: &Event) {
        let free = event.of.take().filter(|of| self.override_on(&of.series, of.occurrence).is_none());
        if let Some(of) = &free {
            event.id = self.free_id(EventId::occurrence(&of.series, of.occurrence));
            event.outside = outside_in(series, event.outside);
        } else {
            event.id = self.free_id(EventId(format!("{}-own", event.id)));
            let known = event.outside.or_else(|| series.outside.clone());
            event.outside = known.map(|outside| outside.beside(&event.id.0));
        }
        event.of = free;
        self.events.insert(event.id.clone(), event);
    }
}

/// What an outside calendar knows a changed meeting of `series` by, when it
/// had `had` until now. The two are one thing there: only what is kept of
/// the meeting itself (its own alarms) is its own.
fn outside_in(series: &Event, had: Option<Outside>) -> Option<Outside> {
    match (&series.outside, had) {
        (Some(there), Some(had)) => Some(Outside {
            extra: had.extra,
            ..there.clone()
        }),
        (Some(there), None) => Some(there.of_one_meeting()),
        // A phone gave an alarm to one meeting of a series made here.
        (None, Some(had)) if had.uid != series.id.0 => Some(had.beside(&series.id.0)),
        (None, had) => had,
    }
}

/// `base` with `change` made to it, and where its meetings went. `shown` is
/// its meeting on `date` as a person sees it.
fn changed(base: &Event, shown: &Event, date: Date, change: &Change, zones: &impl Zones) -> Result<(Event, Went), EventError> {
    let start = base.when.start_date();
    let when = change.when.as_ref().unwrap_or(&base.when);
    let by = change.when.as_ref().map_or(0, |when| when.start_date().days_after(date));
    let mut event = reworded(base, change)?;
    let went = match (&change.recurrence, base.rule(zones)) {
        (Some(new), _) => match new.as_deref().filter(|raw| !raw.trim().is_empty()) {
            Some(raw) => {
                event.recurrence = Some(Recurrence::new(raw));
                // The first date moves with the drag, then on to the first
                // day the new rule has.
                let near = start.plus_days(by).unwrap_or(start);
                event.when = series_on(when, near, zones);
                match event.rule(zones) {
                    Some(rule) => {
                        let first = rule.first_named(near).unwrap_or(near);
                        event.when = series_on(when, first, zones);
                        Went::ByRule(rule, first, by)
                    }
                    None => Went::Nowhere,
                }
            }
            None => {
                event = only(base, shown, change)?;
                Went::Away
            }
        },
        (None, _) if change.when.is_none() => Went::Nowhere,
        (None, Some(rule)) => {
            // One the rule doesn't give (left over from another device) takes
            // the series as many days along as it went itself.
            let from = if rule.falls_on(start, date) { date } else { start };
            let moved = rule.moved(start, from, from.plus_days(by).unwrap_or(from));
            // The rule as it was written stays, unless it says other days now.
            if base.recurrence.as_ref().and_then(Recurrence::rule) != Some(&moved.rule) {
                event.recurrence = Some(Recurrence::from_rule(&moved.rule));
            }
            event.when = series_on(when, moved.start, zones);
            if by == 0 { Went::Nowhere } else { Went::Along(Box::new(moved)) }
        }
        // A rule nobody here can read: it shows once, and moves as one event.
        (None, None) => {
            event.when = when.clone();
            Went::Nowhere
        }
    };
    event.except = left_out(base, &went, by, zones);
    check(&event)?;
    Ok((event, went))
}

/// The dates `base` leaves out, once its meetings went where they did. A
/// date two meetings came to is left out only when neither was there. A drag
/// that takes one weekday past another also gives the rule dates at its ends
/// that no meeting came to: nobody made those, so they are left out too.
fn left_out(base: &Event, went: &Went, by: i64, zones: &impl Zones) -> BTreeSet<Date> {
    let start = base.when.start_date();
    let rule = match went {
        Went::Nowhere => return base.except.clone(),
        _ => base.rule(zones),
    };
    // No meeting goes further than the drag and the half month that months
    // of another length can add.
    let reach = by.abs() + 16;
    let taken = |on: Date| {
        let (Some(rule), Some(from), Some(to)) = (&rule, on.plus_days(-reach), on.plus_days(reach)) else {
            return false;
        };
        rule.dates(start, from, to)
            .into_iter()
            .any(|old| !base.except.contains(&old) && went.date(old) == Some(on))
    };
    let mut except: BTreeSet<Date> = base
        .except
        .iter()
        .filter_map(|old| went.date(*old))
        .filter(|on| !taken(*on))
        .collect();
    if let Went::Along(moved) = went {
        except.extend(moved.added());
    }
    except
}

/// A series that doesn't repeat any more: the meeting it was asked on is the
/// one that stays, as it shows.
fn only(series: &Event, shown: &Event, change: &Change) -> Result<Event, EventError> {
    let meeting = Event {
        id: series.id.clone(),
        of: None,
        recurrence: None,
        links: series.links.clone(),
        outside: series.outside.as_ref().map(Outside::of_one_meeting),
        tombstone: series.tombstone,
        history: series.history.clone(),
        when: change.when.clone().unwrap_or_else(|| shown.when.clone()),
        ..shown.clone()
    };
    reworded(&meeting, change)
}

/// A meeting changed on its own, after its series `was` became `now`: `of`
/// says which of its meetings it is, or nothing when a drag left it without
/// one. None when it went with the rule that had it.
fn followed(
    mut event: Event,
    was: &Event,
    now: &Event,
    date: Date,
    change: &Change,
    went: &Went,
    zones: &impl Zones,
) -> Result<Option<Event>, EventError> {
    let Some(of) = event.of.take() else { return Ok(Some(event)) };
    let on = went.date(of.occurrence);
    if on.is_none() && !matches!(went, Went::Along(_)) {
        return Ok(None);
    }
    if of.occurrence == date {
        // The one the change was made on.
        event = reworded(&event, change)?;
        if let Some(when) = &change.when {
            event.when = when.clone();
        }
    } else {
        if event.title == was.title {
            event.title.clone_from(&now.title);
        }
        if event.place == was.place {
            event.place.clone_from(&now.place);
        }
        if event.notes == was.notes {
            event.notes.clone_from(&now.notes);
        }
        if event.color == was.color {
            event.color = now.color;
        }
        if let Some(on) = on
            && event.when == placed_on(&was.when, of.occurrence, zones)
        {
            event.when = placed_on(&now.when, on, zones);
        }
    }
    event.of = on.map(|occurrence| Replaces {
        series: now.id.clone(),
        occurrence,
    });
    Ok(Some(event))
}
