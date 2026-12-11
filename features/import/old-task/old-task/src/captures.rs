//! Captures: `vault/Records/inbox/<id>.md` into [`CaptureAction`]s.
//!
//! Old Task: `features/inbox/inbox/src/vault_inbox.rs:11-16, 93-125`
//! (the folder, non-recursive), `parse.rs:23-58` (the keys),
//! `inbox-proto/src/decision.rs:44-60, 122-125` (what `processed_into`
//! holds: a to-do's vault path, `project:<id>`, or a note's path).
//!
//! The words are kept exactly: the body, trimmed the way old Task trimmed
//! it. The creator is whatever the file says (`created_by`,
//! `created_by_name`), never taken from the words. A suggestion stays a
//! suggestion; a processed capture keeps what it became, as the new id of
//! that to-do or project.

use std::collections::BTreeMap;

use capture::{BASE_EASE, Became, Capture, CaptureAction, Kind as CaptureKind, Source, Status};
use time::{Date, Zones};

use crate::{
    clock::Clock,
    common,
    front::{self, NoFront},
    org::{Page, Unreadable},
    plan::Item,
    projects::ProjectIndex,
    report::{Kind, Note, Reason, Report},
};

/// Keys read into the new capture; every other key with a value is a loss.
const KEPT: &[&str] = &[
    "type",
    "id",
    "kind",
    "status",
    "source",
    "created",
    "created_by",
    "created_by_name",
    "resurface_on",
    "processed_into",
    "sr-ease",
    "sr-interval",
    "sr-reviews",
];

/// The folder old Task kept captures in, under the vault.
pub(crate) const DIR: &str = "Records/inbox/";

/// Whether a vault path is a capture's file: a `.md` directly in the folder.
pub(crate) fn is_capture_path(path: &str) -> bool {
    path.strip_prefix(DIR)
        .is_some_and(|name| !name.contains('/') && name.ends_with(".md"))
}

/// What the to-dos and projects imported, for the walk back from a capture.
pub(crate) struct Becomes<'a> {
    pub todos_by_path: &'a BTreeMap<String, String>,
    pub projects: &'a ProjectIndex,
}

pub(crate) fn plan<Z: Zones>(
    pages: &[&Page],
    unreadable: &[&Unreadable],
    becomes: &Becomes<'_>,
    clock: &Clock<'_, Z>,
    report: &mut Report,
) -> Vec<Item<CaptureAction>> {
    let mut items = Vec::new();
    let mut firsts: BTreeMap<String, String> = BTreeMap::new();
    for file in unreadable {
        report.read(Kind::Capture);
        report.skip(Kind::Capture, &file.path, &file.path, Reason::Unreadable(file.why.clone()));
    }
    for page in pages {
        report.read(Kind::Capture);
        let front = match front::read(&page.text) {
            Ok(front) => front,
            Err(NoFront::NoFence) => {
                report.skip(Kind::Capture, &page.path, &page.path, Reason::NoFrontmatter);
                continue;
            }
            Err(NoFront::NotYaml(why)) => {
                report.skip(Kind::Capture, &page.path, &page.path, Reason::BadFrontmatter(why));
                continue;
            }
        };
        let map = &front.map;
        // The id in the file, else the file's name (not made safe: the name was).
        let id = front::str_at(map, "id").unwrap_or_else(|| front::file_stem(&page.path).to_string());
        if id.trim().is_empty() {
            report.skip(Kind::Capture, &page.path, &page.path, Reason::NoId);
            continue;
        }
        // The words, trimmed the way old Task trimmed them (`parse.rs:34`).
        let words = front.body.trim().to_string();
        if words.is_empty() {
            report.skip(Kind::Capture, &id, &page.path, Reason::NoWords);
            continue;
        }
        if let Some(first) = firsts.get(&id) {
            report.skip(Kind::Capture, &id, &page.path, Reason::DuplicateId { first: first.clone() });
            continue;
        }
        firsts.insert(id.clone(), page.path.clone());

        let (created, note) = common::created(map, &["created"], page.modified, clock);
        if let Some(note) = note {
            report.note(Kind::Capture, &id, note);
        }
        let source = front::str_at(map, "source").map_or_else(|| Source::Other("unknown".into()), |text| Source::parse(&text));
        let mut capture = Capture::new(&id, &words, source, created, common::creator(map, "created_by", "created_by_name"));
        capture.kind = kind_of(map, &id, report);
        capture.status = status_of(map, &id, report);
        capture.resurface_on = resurface_on(map, &id, clock, report);
        capture.into = front::str_at(map, "processed_into").map(|text| became(&text, becomes, &id, report));
        capture.ease = front::int_at(map, "sr-ease").unwrap_or(BASE_EASE);
        capture.interval = front::int_at(map, "sr-interval").unwrap_or(0);
        capture.reviews = front::int_at(map, "sr-reviews").unwrap_or(0);

        for key in ["on_behalf_of", "on_behalf_of_name"] {
            if front::has(map, key) {
                report.lose(Kind::Capture, &id, key);
            }
        }
        let known: Vec<&str> = KEPT.iter().copied().chain(["on_behalf_of", "on_behalf_of_name"]).collect();
        for key in front::unknown_keys(map, &known) {
            report.lose(Kind::Capture, &id, &key);
        }

        // A waiting capture is added; one already decided is put back as it was.
        let action = if capture.status.is_waiting() {
            CaptureAction::Add { capture }
        } else {
            CaptureAction::Put { capture }
        };
        items.push(Item {
            kind: Kind::Capture,
            id,
            origin: page.path.clone(),
            actions: vec![action],
        });
    }
    items
}

fn kind_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> CaptureKind {
    match front::str_at(map, "kind").as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("fleeting") => CaptureKind::Fleeting,
        Some("literature") => CaptureKind::Literature,
        Some("lecture") => CaptureKind::Lecture,
        Some(other) => {
            report.note(Kind::Capture, id, Note::UnknownKind(other.to_string()));
            CaptureKind::Fleeting
        }
    }
}

fn status_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> Status {
    match front::str_at(map, "status").as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("open") => Status::Open,
        Some("processed") => Status::Processed,
        Some("archived") => Status::Archived,
        Some("suggested") => Status::Suggested,
        Some(other) => {
            report.note(Kind::Capture, id, Note::UnknownStatus(other.to_string()));
            Status::Open
        }
    }
}

fn resurface_on<Z: Zones>(map: &serde_yaml::Mapping, id: &str, clock: &Clock<'_, Z>, report: &mut Report) -> Option<Date> {
    let text = front::str_at(map, "resurface_on")?;
    let day = clock.day(&text);
    if day.is_none() {
        report.note(
            Kind::Capture,
            id,
            Note::BadDate {
                field: "resurface_on".into(),
                text,
            },
        );
    }
    day.map(|day| day.date)
}

/// What a capture became, as a reference into the new data: `todo:<id>`
/// for a to-do's vault path, `project:<id>`, otherwise the note's path.
fn became(text: &str, becomes: &Becomes<'_>, id: &str, report: &mut Report) -> Became {
    if let Some(project) = text.strip_prefix("project:") {
        return match becomes.projects.resolve(project) {
            Some(found) => Became::Project(found),
            None => {
                report.note(Kind::Capture, id, Note::ProcessedIntoNotFound(text.to_string()));
                Became::Note(text.to_string())
            }
        };
    }
    match crate::todos::find_by_path(becomes.todos_by_path, text) {
        Some(todo) => Became::Todo(todo.clone()),
        None => Became::Note(text.to_string()),
    }
}
