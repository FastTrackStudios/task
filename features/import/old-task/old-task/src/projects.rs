//! Projects: `projects/**/project.md` into [`ProjectAction`]s.
//!
//! Old Task: `features/project/project/src/entity.rs:115-186` (the page),
//! `backend.rs:187-218` (which pages are listed), `backend.rs:1016-1032`
//! (an alias).
//!
//! A project keeps its id, name, state (one still `planned` stays planned)
//! and target date. Its nesting,
//! details, priority, tags, progress, parts and deliverables have no place
//! in the shared project (`project`'s core and work sections), so each is a
//! [`Loss`](crate::Loss) naming the project.

use std::collections::{BTreeMap, BTreeSet};

use project::{ProjectAction, ProjectId, State};
use time::{Instant, Zones};
use uuid::Uuid;

use crate::{
    clock::Clock,
    common,
    front::{self, Front, NoFront},
    org::{Page, Unreadable},
    plan::Item,
    report::{Kind, Note, Reason, Report},
};

/// Old keys read here, so every other key with a value is a loss.
const KEPT: &[&str] = &[
    "type",
    "id",
    "title",
    "status",
    "targetDate",
    "archived",
    "dateCreated",
    "dateModified",
    "sameAs",
    "same_as",
];

/// Old keys with a value that the shared project has no place for.
const LOST: &[&str] = &[
    "priority",
    "projectType",
    "project_type",
    "lead",
    "tags",
    "parentId",
    "parent_id",
    "progressPercent",
    "clientId",
    "billableDefault",
    "currency",
    "defaultRateCents",
    "estimatedSeconds",
    "agentProfile",
    "verifyCommand",
    "color",
    "image",
    "parts",
    "capabilities",
    "deliverables",
    "form",
    "states",
];

/// How a to-do or a time entry names a project, resolved.
#[derive(Debug, Default)]
pub(crate) struct ProjectIndex {
    imported: BTreeSet<String>,
    /// A merged-away project's id and the id it points to.
    aliases: BTreeMap<String, String>,
    /// Titles in lower case; a title two projects share names neither.
    by_title: BTreeMap<String, Option<String>>,
}

/// Old Task follows a merge chain this far before giving up.
const MERGE_HOPS: usize = 16;

impl ProjectIndex {
    /// The imported project `id` names, following merges.
    pub fn resolve(&self, id: &str) -> Option<String> {
        let mut at = id.trim().to_ascii_lowercase();
        for _ in 0..MERGE_HOPS {
            if self.imported.contains(&at) {
                return Some(at);
            }
            at = self.aliases.get(&at)?.clone();
        }
        None
    }

    /// The imported project a `[[Name]]` or `[[Projects/Name]]` link names.
    pub fn by_link(&self, link: &str) -> Option<String> {
        let (path, _) = front::wikilink(link)?;
        let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
        self.by_title.get(&name)?.clone()
    }
}

pub(crate) struct Projects {
    pub items: Vec<Item<ProjectAction>>,
    pub index: ProjectIndex,
}

/// Whether a vault page says it is a project (`type: project` in any case,
/// or the tag): how old Task found the ones that predate the projects folder.
pub(crate) fn looks_like_project(front: &Front) -> bool {
    front::str_at(&front.map, "type").is_some_and(|word| word.eq_ignore_ascii_case("project"))
        || front::list_at(&front.map, "tags")
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case("project"))
}

/// Read every project page of the projects folder, and the legacy pages of
/// the vault (`legacy`), which old Task no longer lists.
pub(crate) fn plan<Z: Zones>(
    pages: &[&Page],
    legacy: &[&Page],
    unreadable: &[&Unreadable],
    clock: &Clock<'_, Z>,
    report: &mut Report,
) -> Projects {
    let mut found: Vec<Found> = Vec::new();
    for page in pages {
        report.read(Kind::Project);
        match front::read(&page.text) {
            Ok(front) => found.push(Found::of(page, front)),
            // A page with no frontmatter is skipped silently by old Task
            // (mid-edit); here it is counted.
            Err(NoFront::NoFence) => report.skip(Kind::Project, &page.path, &page.path, Reason::NoFrontmatter),
            Err(NoFront::NotYaml(why)) => report.skip(Kind::Project, &page.path, &page.path, Reason::BadFrontmatter(why)),
        }
    }
    for page in legacy {
        report.read(Kind::Project);
        report.skip(Kind::Project, &page.path, &page.path, Reason::LegacyProjectPage);
    }
    for file in unreadable {
        report.read(Kind::Project);
        report.skip(Kind::Project, &file.path, &file.path, Reason::Unreadable(file.why.clone()));
    }

    let mut index = ProjectIndex::default();
    let mut firsts: BTreeMap<String, String> = BTreeMap::new();
    let mut kept: Vec<Found> = Vec::new();
    for project in found {
        if let Some(of) = project.alias_of() {
            index.aliases.insert(project.id.clone(), of.clone());
            report.skip(Kind::Project, &project.id, &project.path, Reason::Alias { of });
            continue;
        }
        if let Some(first) = firsts.get(&project.id) {
            report.skip(
                Kind::Project,
                &project.id,
                &project.path,
                Reason::DuplicateId { first: first.clone() },
            );
            continue;
        }
        firsts.insert(project.id.clone(), project.path.clone());
        index.imported.insert(project.id.clone());
        index
            .by_title
            .entry(project.title.to_lowercase())
            .and_modify(|id| *id = None)
            .or_insert_with(|| Some(project.id.clone()));
        kept.push(project);
    }

    let items = kept.into_iter().map(|project| project.into_item(clock, report)).collect();
    Projects { items, index }
}

/// A project page, read.
struct Found {
    path: String,
    id: String,
    id_note: Option<Note>,
    title: String,
    front: Front,
    modified: Option<Instant>,
}

impl Found {
    fn of(page: &Page, front: Front) -> Found {
        let (id, note) = common::uuid_id(&front.map, &page.path);
        // The directory's name stands in for a title (`crescendum/project.md`).
        let basename = page.path.rsplit('/').nth(1).unwrap_or(&page.path);
        Found {
            path: page.path.clone(),
            id,
            id_note: note,
            title: front::str_at(&front.map, "title").unwrap_or_else(|| basename.to_string()),
            front,
            modified: page.modified,
        }
    }

    /// The project this one was merged into (a UUID `sameAs`; the
    /// `@org/slug` form points somewhere else and is not an alias).
    fn alias_of(&self) -> Option<String> {
        let same = front::str_at(&self.front.map, "sameAs").or_else(|| front::str_at(&self.front.map, "same_as"))?;
        Uuid::parse_str(&same).ok().map(|id| id.to_string())
    }

    fn into_item<Z: Zones>(self, clock: &Clock<'_, Z>, report: &mut Report) -> Item<ProjectAction> {
        let map = &self.front.map;
        let id = ProjectId(self.id.clone());
        if let Some(note) = self.id_note.clone() {
            report.note(Kind::Project, &self.id, note);
        }

        let (created, created_notes) = common::created(map, &["dateCreated", "dateModified"], self.modified, clock);
        for note in created_notes {
            report.note(Kind::Project, &self.id, note);
        }

        let mut actions = vec![ProjectAction::Create {
            id: id.clone(),
            name: self.title.clone(),
            kind: String::new(),
            // The shared project counts its creation in milliseconds.
            created: created.0.saturating_mul(1000),
        }];

        let archived = front::loose_flag_at(map, "archived").unwrap_or(false);
        let status = front::str_at(map, "status").unwrap_or_else(|| "active".into());
        let mut state = State::parse(&status).unwrap_or_else(|| {
            report.note(Kind::Project, &self.id, Note::UnknownStatus(status.clone()));
            State::Active
        });
        // An archived project is put away: the contract reads "archived" as stale.
        if archived && state.is_current() {
            state = State::Stale;
        }
        if state != State::default() {
            actions.push(ProjectAction::SetState { id: id.clone(), state });
        }

        if let Some(text) = front::str_at(map, "targetDate") {
            match clock.day(&text) {
                Some(day) => actions.push(ProjectAction::SetDates {
                    id: id.clone(),
                    start: None,
                    target: Some(day.date),
                }),
                None => report.note(
                    Kind::Project,
                    &self.id,
                    Note::BadDate {
                        field: "targetDate".into(),
                        text,
                    },
                ),
            }
        }

        self.record_losses(report);
        Item {
            kind: Kind::Project,
            id: self.id,
            origin: self.path,
            actions,
        }
    }

    fn record_losses(&self, report: &mut Report) {
        let map = &self.front.map;
        for key in LOST {
            let kept_by_default = match *key {
                "priority" => front::str_at(map, key).is_none_or(|word| word.eq_ignore_ascii_case("normal")),
                "progressPercent" => front::int_at(map, key).is_none_or(|percent| percent < 0),
                _ => !front::has(map, key),
            };
            if !kept_by_default {
                report.lose(Kind::Project, &self.id, key);
            }
        }
        // A federation pointer (`@org/slug`) is not an alias and has no place.
        if front::str_at(map, "sameAs").or_else(|| front::str_at(map, "same_as")).is_some() {
            report.lose(Kind::Project, &self.id, "sameAs");
        }
        if !self.front.body.trim().is_empty() {
            report.lose(Kind::Project, &self.id, "details");
        }
        let known: Vec<&str> = KEPT.iter().chain(LOST).copied().collect();
        for key in front::unknown_keys(map, &known) {
            report.lose(Kind::Project, &self.id, &key);
        }
    }
}
