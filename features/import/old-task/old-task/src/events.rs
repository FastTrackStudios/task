//! Events: `vault/Records/events/<name>.md` into [`EventAction`]s.
//!
//! Old Task: `features/scheduling/scheduling/src/vault_scheduler.rs:41,
//! 125-165, 310-336` (the folder, non-recursive; an existing file keeps its
//! name, so the id is the `id:` and not the file name),
//! `parse/cal_event.rs:13-60` (the keys),
//! `scheduling-proto/src/cal_event.rs:240-258` (the reserved keys),
//! `view-calendar/src/time.rs:55-63` and `components/time_grid.rs:312-317`
//! (an all-day event is midnight UTC to midnight UTC, and a day or more
//! from midnight UTC is shown as all-day whatever its flag says).
//!
//! An all-day event becomes `When::AllDay` on the day it starts. A timed
//! one is read in the owner's zone (`Options::zone`), because a repeating
//! 19:00 must stay 19:00 across the clocks changing: old Task expanded
//! repeats in the server's zone. Old Task had no exceptions or overrides
//! for a series, so there are none to bring across.

use std::collections::BTreeMap;

use event::{Color, Event, EventAction, Outside, Recurrence};
use link::Link;
use serde_yaml::Value;
use time::{Date, DateTime, Instant, When, Zones};

use crate::{
    clock::{self, Clock},
    front::{self, Front, NoFront},
    org::{Page, Unreadable},
    plan::Item,
    report::{Kind, Note, Reason, Report},
};

/// The folder old Task kept events in, under the vault.
pub(crate) const DIR: &str = "Records/events/";

/// Keys the new event reads; links, and every other key, are handled below.
const KEPT: &[&str] = &[
    "type",
    "id",
    "title",
    "start",
    "end",
    "all_day",
    "color",
    "description",
    "recurrence",
    "location",
    "external_ref",
    "tombstone",
];

/// Obsidian's own keys: reserved by old Task, never part of an event.
const OBSIDIAN: &[&str] = &["tags", "aliases", "cssclasses"];

/// Whether a vault path is an event's file: a `.md` directly in the folder.
pub(crate) fn is_event_path(path: &str) -> bool {
    path.strip_prefix(DIR)
        .is_some_and(|name| !name.contains('/') && name.ends_with(".md"))
}

pub(crate) fn plan<Z: Zones>(
    pages: &[&Page],
    unreadable: &[&Unreadable],
    clock: &Clock<'_, Z>,
    report: &mut Report,
) -> Vec<Item<EventAction>> {
    let mut items = Vec::new();
    let mut firsts: BTreeMap<String, String> = BTreeMap::new();
    for file in unreadable {
        report.read(Kind::Event);
        report.skip(Kind::Event, &file.path, &file.path, Reason::Unreadable(file.why.clone()));
    }
    for page in pages {
        report.read(Kind::Event);
        let front = match front::read(&page.text) {
            Ok(front) => front,
            Err(NoFront::NoFence) => {
                report.skip(Kind::Event, &page.path, &page.path, Reason::NoFrontmatter);
                continue;
            }
            Err(NoFront::NotYaml(why)) => {
                report.skip(Kind::Event, &page.path, &page.path, Reason::BadFrontmatter(why));
                continue;
            }
        };
        let id = front::str_at(&front.map, "id").unwrap_or_else(|| front::file_stem(&page.path).to_string());
        match read_event(&id, page, &front, clock, report) {
            Ok(event) => {
                if let Some(first) = firsts.get(&id) {
                    report.skip(Kind::Event, &id, &page.path, Reason::DuplicateId { first: first.clone() });
                    continue;
                }
                firsts.insert(id.clone(), page.path.clone());
                items.push(Item {
                    kind: Kind::Event,
                    id,
                    origin: page.path.clone(),
                    actions: vec![EventAction::Add { event }],
                });
            }
            Err(reason) => report.skip(Kind::Event, &id, &page.path, reason),
        }
    }
    items
}

fn read_event<Z: Zones>(id: &str, page: &Page, front: &Front, clock: &Clock<'_, Z>, report: &mut Report) -> Result<Event, Reason> {
    let map = &front.map;
    if id.trim().is_empty() {
        return Err(Reason::NoId);
    }
    let title = front::str_at(map, "title").unwrap_or_else(|| {
        report.note(Kind::Event, id, Note::TitleFromFile);
        front::file_stem(&page.path).to_string()
    });
    if title.trim().is_empty() {
        return Err(Reason::EmptyTitle);
    }
    let when = when_of(id, map, clock, report)?;

    let mut event = Event::new(id, &title, when);
    event.place = front::str_at(map, "location").unwrap_or_default();
    event.notes = notes(front::str_at(map, "description"), &front.body);
    event.color = color_of(map, id, report);
    event.links = links_of(map, id, report);
    event.recurrence = front::str_at(map, "recurrence").map(|raw| {
        let recurrence = Recurrence::new(&raw);
        if recurrence.rule().is_none() {
            report.note(Kind::Event, id, Note::RuleNotExpandable(raw));
        }
        recurrence
    });
    event.outside = outside_of(map, id, report);
    event.tombstone = front::str_at(map, "tombstone").map(|text| {
        report.note(Kind::Event, id, Note::Tombstoned);
        clock.instant(&text).unwrap_or_else(|| {
            report.note(
                Kind::Event,
                id,
                Note::BadDate {
                    field: "tombstone".into(),
                    text,
                },
            );
            Instant(0)
        })
    });
    // The seed wrote `type: event`; the calendar writes `scheduling-cal-event`.
    if front::str_at(map, "type").is_some_and(|word| word == "event") {
        report.note(Kind::Event, id, Note::SeededEvent);
    }

    for key in OBSIDIAN {
        if front::has(map, key) {
            report.lose(Kind::Event, id, key);
        }
    }
    let known: Vec<&str> = KEPT.iter().chain(OBSIDIAN).copied().collect();
    for key in front::unknown_keys(map, &known) {
        if !is_link_relation(map, &key) {
            report.lose(Kind::Event, id, &key);
        }
    }
    Ok(event)
}

/// The description, then the page's own text (a setlist, notes), so
/// neither is lost.
fn notes(description: Option<String>, body: &str) -> String {
    let body = body.trim();
    match (description, body.is_empty()) {
        (Some(description), true) => description,
        (Some(description), false) => format!("{description}\n\n{body}"),
        (None, _) => body.to_string(),
    }
}

fn when_of<Z: Zones>(id: &str, map: &serde_yaml::Mapping, clock: &Clock<'_, Z>, report: &mut Report) -> Result<When, Reason> {
    let moment = |field: &str| -> Result<(Instant, String), Reason> {
        let text = front::str_at(map, field).ok_or_else(|| Reason::MissingTime(field.to_string()))?;
        let at = clock.instant(&text).ok_or_else(|| Reason::BadTime {
            field: field.to_string(),
            text: text.clone(),
        })?;
        Ok((at, text))
    };
    let (start, start_text) = moment("start")?;
    let (end, end_text) = moment("end")?;
    let flagged = front::flag_at(map, "all_day").unwrap_or(false);
    let day_or_more = Instant::until(start, end).as_seconds() >= 86_400;
    let effectively = !flagged && clock::is_utc_midnight(start) && day_or_more;
    if effectively {
        report.note(Kind::Event, id, Note::TreatedAsAllDay);
    }
    let backwards = end < start;
    if backwards {
        report.note(Kind::Event, id, Note::EndClamped);
    }

    if flagged || effectively {
        // The day it starts on, by the offset it was written with.
        let offset = clock::written_offset(&start_text);
        let wall = DateTime::from_wall_seconds(start.0 + i64::from(offset.0)).ok_or_else(|| Reason::BadTime {
            field: "start".into(),
            text: start_text.clone(),
        })?;
        let first: Date = wall.date;
        let seconds = if backwards { 0 } else { start.until(end).as_seconds() };
        let days = u32::try_from((seconds + 86_399).div_euclid(86_400).max(1)).unwrap_or(1);
        return Ok(When::AllDay { first, days });
    }

    let (from, known) = clock.zoned(start, clock::written_offset(&start_text));
    let (to, _) = clock.zoned(end.max(start), clock::written_offset(&end_text));
    if !known {
        report.note(Kind::Event, id, Note::ZoneUnknown(clock.zone.to_string()));
    }
    Ok(When::Timed { start: from, end: to })
}

fn color_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> Color {
    match front::str_at(map, "color").as_deref() {
        None | Some("primary") => Color::Primary,
        Some("neutral") => Color::Neutral,
        Some("success") => Color::Success,
        Some("warning") => Color::Warning,
        Some("danger") => Color::Danger,
        Some("info") => Color::Info,
        Some(other) => {
            report.note(Kind::Event, id, Note::UnknownColor(other.to_string()));
            Color::Primary
        }
    }
}

/// Whether `key` is an event link: a relation word whose value is a
/// wikilink, or a list of nothing but wikilinks (`scheduling-proto`
/// `EventLink::valid_relation`, `parse/cal_event.rs:44-65`).
fn is_link_relation(map: &serde_yaml::Mapping, key: &str) -> bool {
    let mut chars = key.chars();
    let word = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    word && !KEPT.contains(&key) && !OBSIDIAN.contains(&key) && map.get(key).and_then(wikilink_values).is_some()
}

/// The targets of a wikilink value, or none when it isn't one.
fn wikilink_values(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Sequence(items) if !items.is_empty() => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .filter(|texts| texts.iter().all(|text| front::wikilink(text).is_some())),
        Value::String(text) if front::wikilink(text).is_some() => Some(vec![text.clone()]),
        _ => None,
    }
}

fn links_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> Vec<Link> {
    let mut links = Vec::new();
    for (key, value) in map {
        let Some(relation) = key.as_str().filter(|relation| is_link_relation(map, relation)) else {
            continue;
        };
        for text in wikilink_values(value).unwrap_or_default() {
            let Some((path, label)) = front::wikilink(&text) else { continue };
            let link = Link::new(&path, &label, relation).or_else(|_| {
                report.note(
                    Kind::Event,
                    id,
                    Note::LinkRelationChanged {
                        relation: relation.to_string(),
                    },
                );
                Link::new(&path, &label, "")
            });
            if let Ok(link) = link {
                links.push(link);
            }
        }
    }
    links
}

/// `external_ref: pco:plan_time:123` as what an outside calendar knows it by.
/// Old Task recorded only that one string, so the calendar and the address
/// are empty (a CalDAV sync fills them in when it finds the event).
fn outside_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> Option<Outside> {
    let text = front::str_at(map, "external_ref")?;
    let parsed = text
        .split_once(':')
        .map(|(system, rest)| (system.trim().to_ascii_lowercase(), rest.trim().to_string()))
        .filter(|(system, rest)| !system.is_empty() && !rest.is_empty());
    let Some((integration, uid)) = parsed else {
        // Old Task ignored a reference it couldn't read, too.
        report.lose(Kind::Event, id, "external_ref");
        return None;
    };
    report.note(Kind::Event, id, Note::OutsideIdentityPartial);
    Some(Outside {
        integration,
        calendar: String::new(),
        href: String::new(),
        etag: None,
        uid,
        extra: Vec::new(),
    })
}
