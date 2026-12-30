//! Adding an event, changing one (or some of a series' meetings), leaving a
//! meeting out and putting it back, and finding what is hidden or what an
//! outside system knows.

use event::{Calendar, Change, Event, EventAction, EventError, EventId, Events, Outside, Recurrence, Scope};
use time::{Date, Duration, When, Zone};

use crate::{
    Env, EventEdit, Failure, NewEvent, Reply, Services, days, event_row, fresh,
    words::{self, Point},
};

/// Add an event, known by the outside reference it was given. A second one
/// with the same reference is refused: it is here already.
pub(crate) fn add(services: &Services, env: &Env, new: &NewEvent) -> Result<Reply, Failure> {
    // The same reference is the same id on every device, so two that add it
    // while apart have added one event.
    let id = match &new.reference {
        Some(text) => id_of(&reference(text)?),
        None => fresh("ev", env),
    };
    let mut event = Event::new(&id, &new.title, between(env, &new.start, &new.end)?);
    event.place = new.place.clone().unwrap_or_default();
    event.notes = new.notes.clone().unwrap_or_default();
    if let Some(text) = &new.repeat {
        event.recurrence = repeat(env, text)?.as_deref().map(Recurrence::new);
    }
    if let Some(text) = &new.reference {
        let (integration, uid) = reference(text)?;
        if let Some(have) = known_as(&services.events.calendar(), &integration, &uid).first() {
            return Err(EventError::AlreadySynced { id: have.id.clone() }.into());
        }
        event.outside = Some(outside(integration, uid));
    }
    services.events.execute(EventAction::Add { event })?;
    Ok(Reply::Done { id: Some(id) })
}

/// The events an outside system knows by `text` (`pco:plan_time:123`),
/// hidden or not: a series, and its changed meetings.
pub(crate) fn find(services: &Services, text: &str) -> Result<Reply, Failure> {
    let (integration, uid) = reference(text)?;
    let calendar = services.events.calendar();
    let events = known_as(&calendar, &integration, &uid).into_iter().map(event_row).collect();
    Ok(Reply::Events { events })
}

/// The events hidden because an outside calendar removed them, the last to
/// go first.
pub(crate) fn hidden(services: &Services) -> Reply {
    let calendar = services.events.calendar();
    let mut hidden: Vec<&Event> = calendar.iter().filter(|event| event.tombstone.is_some()).collect();
    hidden.sort_by_key(|event| std::cmp::Reverse((event.tombstone, event.id.clone())));
    Reply::Events {
        events: hidden.into_iter().map(event_row).collect(),
    }
}

/// `pco:plan_time:123` as the system (`pco`) and what it calls the event.
fn reference(text: &str) -> Result<(String, String), Failure> {
    text.split_once(':')
        .map(|(system, id)| (system.trim().to_ascii_lowercase(), id.trim().to_string()))
        .filter(|(system, id)| !system.is_empty() && !id.is_empty())
        .ok_or_else(|| Failure::Input(format!("{text:?} is not a reference like pco:plan_time:123")))
}

/// The id of the event an outside system knows by this reference.
fn id_of((system, uid): &(String, String)) -> String {
    let plain = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_string()
                } else {
                    format!("_{:x}_", u32::from(c))
                }
            })
            .collect()
    };
    format!("ref-{}-{}", plain(system), plain(uid))
}

fn known_as<'a>(calendar: &'a Calendar, integration: &str, uid: &str) -> Vec<&'a Event> {
    calendar
        .iter()
        .filter(|event| {
            event
                .outside
                .as_ref()
                .is_some_and(|outside| outside.integration == integration && outside.uid == uid)
        })
        .collect()
}

/// What is known of an event by its reference alone: a sync fills in which
/// calendar has it and where.
fn outside(integration: String, uid: String) -> Outside {
    Outside {
        integration,
        calendar: String::new(),
        href: String::new(),
        etag: None,
        uid,
        extra: Vec::new(),
    }
}

/// A repeat as its rule, `none` as no repeat.
fn repeat(env: &Env, text: &str) -> Result<Option<String>, Failure> {
    let phrase = words::or_none(text, |text| words::repeat(text, env.today()))?;
    Ok(phrase.map(|phrase| phrase.rule))
}

// ── when ────────────────────────────────────────────────────────────────

/// From `start` to `end`: two moments, or two days for an all-day event.
fn between(env: &Env, start: &str, end: &str) -> Result<When, Failure> {
    let start = words::point(env, start, env.today())?;
    let end = words::point(env, end, day_of(env, start))?;
    spanning(env, start, end, &env.zone)
}

fn spanning(env: &Env, start: Point, end: Point, zone: &Zone) -> Result<When, Failure> {
    match (start, end) {
        (Point::At(start), Point::At(end)) => words::timed(env, start, end, zone),
        (Point::Day(first), Point::Day(last)) => all_day(first, last),
        _ => Err(Failure::Input(
            "say a clock time for both the start and the end, or for neither (an all-day event)".into(),
        )),
    }
}

/// Whole days, the last one in it.
fn all_day(first: Date, last: Date) -> Result<When, Failure> {
    u32::try_from(last.days_after(first) + 1)
        .ok()
        .filter(|days| *days > 0)
        .map(|days| When::AllDay { first, days })
        .ok_or_else(|| Failure::Input("the event ends before it starts".into()))
}

fn day_of(env: &Env, point: Point) -> Date {
    match point {
        Point::Day(day) => day,
        Point::At(at) => words::day_of(env, at),
    }
}

/// When an event that is `now` happens after an edit: a new start keeps its
/// length, a day alone keeps the hour, a clock alone keeps the day.
fn moved(env: &Env, now: &When, start: Option<&str>, end: Option<&str>) -> Result<When, Failure> {
    let (starts, zone) = match now {
        When::AllDay { first, .. } => (Point::Day(*first), &env.zone),
        When::Timed { start, .. } => (Point::At(start.instant), &start.zone),
    };
    let only_the_end = start.is_none();
    let start = match start {
        Some(text) => words::point(env, text, day_of(env, starts))?,
        None => starts,
    };
    if let Some(text) = end {
        let meant = match now {
            // The day it ended; one that ends at midnight ended the day before.
            When::Timed { end: was, .. } if only_the_end => words::day_of(env, was.instant.plus(Duration::seconds(-1))),
            _ => day_of(env, start),
        };
        return spanning(env, start, words::point(env, text, meant)?, zone);
    }
    match (now, start) {
        (When::AllDay { days, .. }, Point::Day(first)) => Ok(When::AllDay { first, days: *days }),
        (When::AllDay { .. }, Point::At(_)) => Err(Failure::Input("say when it ends, too: it lasts all day now".into())),
        (When::Timed { start: was, .. }, start) => {
            let start = match start {
                Point::At(at) => at,
                Point::Day(day) => words::same_clock(env, was.instant, day)?,
            };
            words::timed(env, start, start.plus(now.length()), zone)
        }
    }
}

fn day_it_starts(env: &Env, when: &When) -> Date {
    match when {
        When::AllDay { first, .. } => *first,
        When::Timed { start, .. } => words::day_of(env, start.instant),
    }
}

// ── which event, which meeting ──────────────────────────────────────────

/// The event a person named: a stored one, and the date of the meeting when
/// they named one meeting of a series.
#[derive(Debug, Clone)]
struct Named {
    event: Event,
    meeting: Option<Date>,
}

/// What `id` (and `date`) name. A meeting of a series is `series@2026-12-14`,
/// as `events` lists it, whether it was changed on its own or not; the series
/// with a date is the same meeting.
fn named(services: &Services, env: &Env, id: &str, date: Option<&str>) -> Result<Named, Failure> {
    let calendar = services.events.calendar();
    let id = id.trim();
    let date = date.map(|text| words::day(text, env.today())).transpose()?;
    // An id that names a meeting, and a date that names another, contradict.
    let the_one = |occurrence: Date| match date {
        Some(said) if said != occurrence => Err(Failure::Input(format!("{id} is the meeting on {occurrence}, not on {said}"))),
        _ => Ok(Some(occurrence)),
    };
    let series_of = |id: &EventId| calendar.get(id).filter(|event| event.is_recurring()).cloned();
    if let Some(event) = calendar.get(&EventId(id.to_string())) {
        let changed = event.of.as_ref().and_then(|of| Some((series_of(&of.series)?, of.occurrence)));
        return Ok(match changed {
            Some((series, occurrence)) => Named {
                event: series,
                meeting: the_one(occurrence)?,
            },
            None => Named {
                event: event.clone(),
                meeting: date,
            },
        });
    }
    let laid_out = id.rsplit_once('@').and_then(|(series, on)| {
        let event = series_of(&EventId(series.to_string()))?;
        Some((event, words::day(on, env.today()).ok()?))
    });
    let (event, occurrence) = laid_out.ok_or_else(|| Failure::NotFound {
        what: "event",
        id: id.to_string(),
    })?;
    Ok(Named {
        event,
        meeting: the_one(occurrence)?,
    })
}

/// When the event, or the one meeting named, is now.
fn when_now(services: &Services, env: &Env, named: &Named) -> Result<When, Failure> {
    let Some(date) = named.meeting.filter(|_| named.event.is_recurring()) else {
        return Ok(named.event.when.clone());
    };
    let series = &named.event.id;
    let calendar = services.events.calendar();
    let changed = calendar
        .overrides_of(series)
        .into_iter()
        .find(|event| event.of.as_ref().is_some_and(|of| of.occurrence == date));
    if let Some(changed) = changed {
        return Ok(changed.when.clone());
    }
    let (before, after) = (date.plus_days(-1).unwrap_or(date), date.plus_days(1).unwrap_or(date));
    let shown = services.events.range(days(env, before, after)?);
    shown
        .into_iter()
        .find(|shown| shown.series.as_ref() == Some(series) && shown.occurrence == Some(date))
        .map(|shown| shown.event.when)
        .ok_or_else(|| EventError::NotAnOccurrence { id: series.clone(), date }.into())
}

// ── changing ────────────────────────────────────────────────────────────

/// Change an event, one meeting of a series, that one and the rest, or all
/// of them. A meeting named is the one changed unless the edit says more.
pub(crate) fn edit(services: &Services, env: &Env, edit: &EventEdit) -> Result<Reply, Failure> {
    let named = named(services, env, &edit.id, edit.date.as_deref())?;
    let scope = edit.scope.unwrap_or(if named.meeting.is_some() { Scope::This } else { Scope::All });
    let when = if edit.start.is_some() || edit.end.is_some() {
        let now = when_now(services, env, &named)?;
        let when = moved(env, &now, edit.start.as_deref(), edit.end.as_deref())?;
        // Another day for a series, with no meeting named, would leave out
        // every one before it.
        if named.event.is_recurring() && named.meeting.is_none() && day_it_starts(env, &when) != day_it_starts(env, &now) {
            return Err(EventError::NeedsOccurrence {
                id: named.event.id.clone(),
            }
            .into());
        }
        Some(when)
    } else {
        None
    };
    let change = Change {
        title: edit.title.clone(),
        place: edit.place.clone(),
        notes: edit.notes.clone(),
        when,
        recurrence: edit.repeat.as_deref().map(|text| repeat(env, text)).transpose()?,
        ..Change::default()
    };
    let later = EventId(fresh("ev", env));
    services.events.execute(EventAction::Edit {
        id: named.event.id.clone(),
        scope,
        occurrence: named.meeting,
        change,
        new_id: Some(later.clone()),
    })?;
    // A series split in two: the later half is what was changed.
    let split = services.events.get(later.clone()).is_some();
    let changed = if split { later } else { named.event.id };
    Ok(Reply::Done { id: Some(changed.0) })
}

/// Leave one meeting of a series out.
pub(crate) fn skip(services: &Services, env: &Env, id: &str, date: Option<&str>) -> Result<Reply, Failure> {
    let named = named(services, env, id, date)?;
    let id = named.event.id;
    if named.event.recurrence.is_none() {
        return Err(EventError::NotRecurring { id }.into());
    }
    let Some(date) = named.meeting else {
        return Err(EventError::NeedsOccurrence { id }.into());
    };
    services.events.execute(EventAction::Delete {
        id: id.clone(),
        scope: Scope::This,
        occurrence: Some(date),
    })?;
    Ok(Reply::Done { id: Some(id.0) })
}

/// Put a meeting left out back, or (with no meeting named) show an event
/// again that an outside calendar removed.
pub(crate) fn restore(services: &Services, env: &Env, id: &str, date: Option<&str>) -> Result<Reply, Failure> {
    let named = named(services, env, id, date)?;
    let event = named.event;
    let Some(date) = named.meeting.filter(|_| event.tombstone.is_none()) else {
        return bring_back(services, &event);
    };
    if !event.except.contains(&date) {
        return Err(Failure::Input(format!("{} on {date} was not left out", event.title)));
    }
    services.events.execute(EventAction::Skip {
        id: event.id.clone(),
        date,
        on: false,
    })?;
    Ok(Reply::Done { id: Some(event.id.0) })
}

/// Show a hidden event again, its changed meetings with it. Its place on the
/// outside calendar is gone, so that is forgotten and a sync makes it there
/// anew instead of being refused and hiding it again.
fn bring_back(services: &Services, event: &Event) -> Result<Reply, Failure> {
    let calendar = services.events.calendar();
    let family = calendar.overrides_of(&event.id).into_iter().chain([event]);
    let hidden: Vec<&Event> = family.filter(|event| event.tombstone.is_some()).collect();
    if hidden.is_empty() {
        return Err(Failure::Input(format!(
            "{} is not hidden (to put back a meeting left out, say its date)",
            event.title
        )));
    }
    for event in hidden {
        if let Some(outside) = &event.outside {
            services.events.execute(EventAction::SetOutside {
                id: event.id.clone(),
                outside: Some(Outside {
                    href: String::new(),
                    etag: None,
                    ..outside.clone()
                }),
            })?;
        }
        services.events.execute(EventAction::Tombstone {
            id: event.id.clone(),
            at: None,
        })?;
    }
    Ok(Reply::Done {
        id: Some(event.id.0.clone()),
    })
}
