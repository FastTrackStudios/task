//! A series changed as a whole, or from one meeting on: what its rule
//! becomes, where its meetings are now, and what that does to the ones left
//! out and the ones changed on their own.

use alloc::vec::Vec;

use time::{Date, Moved, Rule, When, Zones};

use crate::{
    Calendar, Change, Event, EventError, EventId, Recurrence, Replaces,
    calendar::{check, reworded},
    range::{meeting, placed_on},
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
    Along(Moved),
    /// It repeats by another rule, from this date: only the dates both
    /// rules have are meetings still.
    ByRule(Rule, Date),
    /// It doesn't repeat any more.
    Away,
}

impl Went {
    fn date(&self, old: Date) -> Option<Date> {
        match self {
            Went::Nowhere => Some(old),
            Went::Along(moved) => moved.date(old),
            Went::ByRule(rule, start) => rule.falls_on(*start, old).then_some(old),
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

    /// Put `base` in the calendar with `change` made to all of it. `base` is
    /// the series `was` itself, or its later half once it was split; `date`
    /// is the meeting the change was made on, and `change.when` is where that
    /// meeting is now.
    ///
    /// - The meetings left out stay left out, on the days they are on now.
    /// - A meeting changed on its own follows in everything that was still
    ///   the series' own, and keeps what was its own.
    pub(crate) fn change_series(
        &mut self,
        zones: &impl Zones,
        was: &EventId,
        base: &Event,
        date: Date,
        change: &Change,
    ) -> Result<(), EventError> {
        let shown = self.override_on(was, date).cloned().unwrap_or_else(|| meeting(base, date, zones));
        // Dropped where it began is no move.
        let mut change = change.clone();
        if change.when.as_ref() == Some(&shown.when) {
            change.when = None;
        }

        let (now, went) = changed(base, &shown, date, &change, zones)?;
        let since = if was == &base.id { None } else { Some(date) };
        let overrides: Vec<Event> = self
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
        for event in overrides {
            let Some(event) = followed(event, base, &now, date, &change, &went, zones)? else {
                continue;
            };
            self.events.insert(event.id.clone(), event);
        }
        self.events.insert(now.id.clone(), now);
        Ok(())
    }
}

/// `base` with `change` made to it, and where its meetings went. `shown` is
/// its meeting on `date` as a person sees it.
fn changed(base: &Event, shown: &Event, date: Date, change: &Change, zones: &impl Zones) -> Result<(Event, Went), EventError> {
    let start = base.when.start_date();
    let when = change.when.as_ref().unwrap_or(&base.when);
    let to = change.when.as_ref().map_or(date, When::start_date);
    let mut event = reworded(base, change)?;
    let went = match (&change.recurrence, base.rule(zones)) {
        (Some(new), _) => match new.as_deref().filter(|raw| !raw.trim().is_empty()) {
            Some(raw) => {
                event.recurrence = Some(Recurrence::new(raw));
                // The first date moves with the drag, then on to the first
                // day the new rule has.
                let first = start.plus_days(to.days_after(date)).unwrap_or(start);
                event.when = placed_on(when, first, zones);
                match event.rule(zones) {
                    Some(rule) => {
                        let before = first.plus_days(-1).unwrap_or(first);
                        let first = rule.next_after(first, before).unwrap_or(first);
                        event.when = placed_on(when, first, zones);
                        Went::ByRule(rule, first)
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
            let moved = rule.moved(start, date, to);
            // The rule as it was written stays, unless it says other days now.
            if base.recurrence.as_ref().and_then(Recurrence::rule) != Some(&moved.rule) {
                event.recurrence = Some(Recurrence::from_rule(&moved.rule));
            }
            event.when = placed_on(when, moved.start, zones);
            if to == date { Went::Nowhere } else { Went::Along(moved) }
        }
        // A rule nobody here can read: it shows once, and moves as one event.
        (None, None) => {
            event.when = when.clone();
            Went::Nowhere
        }
    };
    event.except = base.except.iter().filter_map(|except| went.date(*except)).collect();
    check(&event)?;
    Ok((event, went))
}

/// A series that doesn't repeat any more: the meeting it was asked on is the
/// one that stays, as it shows.
fn only(series: &Event, shown: &Event, change: &Change) -> Result<Event, EventError> {
    let meeting = Event {
        id: series.id.clone(),
        of: None,
        recurrence: None,
        links: series.links.clone(),
        outside: series.outside.clone(),
        tombstone: series.tombstone,
        history: series.history.clone(),
        when: change.when.clone().unwrap_or_else(|| shown.when.clone()),
        ..shown.clone()
    };
    reworded(&meeting, change)
}

/// A meeting changed on its own, after its series `was` became `now`. None
/// when that meeting is no more.
fn followed(
    mut event: Event,
    was: &Event,
    now: &Event,
    date: Date,
    change: &Change,
    went: &Went,
    zones: &impl Zones,
) -> Result<Option<Event>, EventError> {
    let Some(of) = event.of.clone() else { return Ok(Some(event)) };
    let Some(on) = went.date(of.occurrence) else { return Ok(None) };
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
        if event.when == placed_on(&was.when, of.occurrence, zones) {
            event.when = placed_on(&now.when, on, zones);
        }
    }
    if of.series == now.id {
        if event.id == EventId::occurrence(&of.series, of.occurrence) {
            event.id = EventId::occurrence(&now.id, on);
        }
    } else {
        // Another series is another event to the outside calendar.
        event.outside = None;
    }
    event.of = Some(Replaces {
        series: now.id.clone(),
        occurrence: on,
    });
    Ok(Some(event))
}
