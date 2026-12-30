//! The shared project: one piece of work (a song, its music video, a sample
//! library) that **both** Task and Drive have a stake in, as one Loro
//! document per project (`project-document`, later) whose layout this
//! contract settles. It is a protocol: versioned, changed rarely, `no_std`,
//! and it depends on nothing of Task's but [`time::Date`], so Drive can pin
//! this crate by revision and work with Task absent.
//!
//! | Section | Written by | Holds |
//! |---|---|---|
//! | [`Core`] | either app, only through [`ProjectAction`] | id, name, kind (schema.org), created, people, app documents |
//! | [`Work`] | Task | state and dates, and nothing else: to-dos, events and time point *at* the project from Task's own documents |
//! | [`Files`] | Drive | parts (folders on any computer, in any org), whether each is kept on the always-on peer, and which orgs it is shared with |
//!
//! Each app writes only its own section ([`App::may_write`]): one app's
//! upgrade never rewrites the other's data. [`ProjectError::NotYourSection`]
//! says so.
//!
//! The fields of core and files are Drive's `drive-files/src/projects.rs`
//! `Project` and `Part`, name for name (`id`, `name`, `kind`, `created`,
//! `parts`, `docs`, `shared_with`; a part's `id`, `label`, `space`,
//! `location`, `path`, `available`), so Drive moves onto this without a
//! migration of what it holds. [`Lend`], a folder one org lends to another's
//! project part, is the registry's, not the project's (only the lending
//! org's members may write it), and is here so both sides share its rule.
//!
//! [`Projects`] is the service over every project: get, list, execute,
//! and a feed of changes (live sync is required everywhere).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Date;

// ── ids ─────────────────────────────────────────────────────────────────

/// A project's id, unique across peers, kept for good (it survives a
/// rename). Everything that points at a project points at this.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ProjectId(pub String);

/// A part's id, unique inside its project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PartId(pub String);

macro_rules! shown {
    ($($id:ty),*) => {$(
        impl core::fmt::Display for $id {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                core::fmt::Display::fmt(&self.0, f)
            }
        }
    )*};
}
shown!(ProjectId, PartId);

/// The two apps that write a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum App {
    Task,
    Drive,
}

/// A section of the project document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Core,
    Work,
    Files,
}

impl App {
    /// Whether this app writes `section`: core either, work Task's, files Drive's.
    pub fn may_write(self, section: Section) -> bool {
        matches!(
            (self, section),
            (_, Section::Core) | (App::Task, Section::Work) | (App::Drive, Section::Files)
        )
    }
}

// ── the project ─────────────────────────────────────────────────────────

/// What a project is called when its kind is left empty.
pub const DEFAULT_KIND: &str = "Project";

/// A part's location when it is a folder of the org's Drive tree (an app's
/// uploads linked to a project).
pub const TREE: &str = "drive";

/// A piece of work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub core: Core,
    #[serde(default)]
    pub work: Work,
    #[serde(default)]
    pub files: Files,
}

/// Written by either app, only through [`ProjectAction`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Core {
    pub id: ProjectId,
    pub name: String,
    /// What it is, as a schema.org type: `MusicRecording`, `Movie`,
    /// `Collection` (a sample library), or plain `Project`.
    pub kind: String,
    /// When it was made, milliseconds since the epoch (Drive's unit).
    pub created: i64,
    /// Who it is for or with: a Drive contact key (`doc:<id>`) or a name.
    #[serde(default)]
    pub people: BTreeSet<String>,
    /// App documents in it (`studio:song:amazing-grace`).
    #[serde(default)]
    pub docs: BTreeSet<String>,
}

/// Written by Task: where the work stands, and nothing else. Its to-dos,
/// events and time point at the project; the project holds no list of them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Work {
    #[serde(default)]
    pub state: State,
    /// When work began.
    #[serde(default)]
    pub start: Option<Date>,
    /// When it should be done.
    #[serde(default)]
    pub target: Option<Date>,
}

/// Where a project's work stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Active,
    /// Meant to happen, not begun: it has a name, perhaps a date, and to-dos
    /// can be filed under it, but nobody is working on it yet.
    Planned,
    /// Paused on purpose, meaning to come back.
    OnHold,
    Done,
    Cancelled,
    /// Dormant: nobody has touched it and nobody decided to stop.
    Stale,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Active => "active",
            State::Planned => "planned",
            State::OnHold => "on_hold",
            State::Done => "done",
            State::Cancelled => "cancelled",
            State::Stale => "stale",
        }
    }

    /// The state a word names, as people write it.
    pub fn parse(word: &str) -> Option<State> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "active" | "open" | "in_progress" => State::Active,
            "planned" | "planning" | "proposed" | "backlog" | "someday" => State::Planned,
            "on_hold" | "on-hold" | "paused" | "waiting" => State::OnHold,
            "done" | "complete" | "completed" | "shipped" => State::Done,
            "cancelled" | "canceled" | "abandoned" => State::Cancelled,
            "stale" | "dormant" | "archived" | "inactive" => State::Stale,
            _ => return None,
        })
    }

    /// Whether it no longer takes new work.
    pub fn is_closed(self) -> bool {
        matches!(self, State::Done | State::Cancelled)
    }

    /// Whether the default list shows it: active, planned, or paused on
    /// purpose. A stale project is neither finished nor something to look at.
    pub fn is_current(self) -> bool {
        matches!(self, State::Active | State::Planned | State::OnHold)
    }

    /// Which of two projects of one name new work goes to, the lower first:
    /// the one being worked on, then one that is planned or paused, then a
    /// stale one.
    fn rank(self) -> u8 {
        match self {
            State::Active => 0,
            State::Planned | State::OnHold => 1,
            State::Stale => 2,
            State::Done | State::Cancelled => 3,
        }
    }
}

impl Work {
    /// The work with dates that agree. Two devices can each move one date
    /// while apart, and the two then meet with the start after the target.
    /// The target is the promise, so the work is read as starting that day.
    pub fn settled(self) -> Work {
        let start = match (self.start, self.target) {
            (Some(start), Some(target)) if target < start => Some(target),
            (start, _) => start,
        };
        Work { start, ..self }
    }
}

/// Written by Drive: where a project's files are, and who may read them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Files {
    #[serde(default)]
    pub parts: BTreeMap<PartId, Part>,
    /// Other orgs it is shared with (their slugs): their members see it, its
    /// parts and documents. It still belongs to its own org.
    #[serde(default)]
    pub shared_with: BTreeSet<String>,
}

/// A folder of a project, on whichever computer (or storage) has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub id: PartId,
    /// `Audio`, `Footage`, `Client mixes`.
    pub label: String,
    /// The org whose location it is; empty: the project's own.
    #[serde(default)]
    pub space: String,
    /// A location id of that org, or [`TREE`] for its Drive tree.
    pub location: String,
    /// Inside the location (empty: all of it), without a leading or trailing `/`.
    #[serde(default)]
    pub path: String,
    /// Keep every file of it on the always-on peer, reachable when its
    /// computer is off.
    #[serde(default)]
    pub available: bool,
}

impl Part {
    /// A part of the project's own org, not yet kept available.
    pub fn new(id: &str, label: &str, location: &str, path: &str) -> Part {
        Part {
            id: PartId(id.to_string()),
            label: label.to_string(),
            space: String::new(),
            location: location.to_string(),
            path: path.trim_matches('/').to_string(),
            available: false,
        }
    }

    /// The same part in another org's location (`space`).
    pub fn in_space(self, space: &str) -> Part {
        Part {
            space: space.to_string(),
            ..self
        }
    }

    /// The org whose location this part is in, for a project of `org`.
    pub fn space_in<'a>(&'a self, org: &'a str) -> &'a str {
        if self.space.is_empty() { org } else { &self.space }
    }

    /// A folder of the org's Drive tree, not of a location.
    pub fn in_tree(&self) -> bool {
        self.location == TREE
    }

    /// Whether a path of its location is inside this part. A path with `.`
    /// or `..` in it, or a leading `/`, is never inside: it could name a
    /// place outside the part while starting with the part's path.
    pub fn contains(&self, path: &str) -> bool {
        if path.starts_with('/') || path.split('/').any(|segment| segment == "." || segment == "..") {
            return false;
        }
        self.path.is_empty() || path == self.path || path.starts_with(&format!("{}/", self.path))
    }

    /// A path of its location, relative to the part (`Mixes/v3.wav`).
    pub fn relative<'a>(&self, path: &'a str) -> &'a str {
        if self.path.is_empty() {
            path
        } else {
            path.strip_prefix(&self.path).unwrap_or(path).trim_start_matches('/')
        }
    }
}

impl Project {
    /// A new project: its core, the work just started, no files.
    pub fn new(id: ProjectId, name: &str, kind: &str, created: i64) -> Project {
        Project {
            core: Core {
                id,
                name: name.to_string(),
                kind: if kind.trim().is_empty() {
                    DEFAULT_KIND.to_string()
                } else {
                    kind.trim().to_string()
                },
                created,
                people: BTreeSet::new(),
                docs: BTreeSet::new(),
            },
            work: Work::default(),
            files: Files::default(),
        }
    }

    pub fn id(&self) -> &ProjectId {
        &self.core.id
    }

    /// Its parts by label (then id), as Drive lists them.
    pub fn parts(&self) -> Vec<&Part> {
        let mut parts: Vec<&Part> = self.files.parts.values().collect();
        parts.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
        parts
    }
}

/// Whether a file of a location is inside a part of any of these projects
/// marked available (and in the project's own org: a part another org lends
/// is never kept by this one).
pub fn in_available_part<'a>(projects: impl IntoIterator<Item = &'a Project>, location: &str, path: &str) -> bool {
    projects
        .into_iter()
        .flat_map(|project| project.files.parts.values())
        .any(|part| part.available && part.space.is_empty() && part.location == location && part.contains(path))
}

/// A folder of this org's location lent to another org's project part (kept
/// in the lending org's registry; the project does not hold it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lend {
    /// The project's org.
    pub org: String,
    pub project: ProjectId,
    pub part: PartId,
    /// The folder lent: a location of this org, and a path in it.
    pub location: String,
    pub path: String,
}

impl Lend {
    pub fn new(org: &str, project: ProjectId, part: PartId, location: &str, path: &str) -> Lend {
        Lend {
            org: org.to_string(),
            project,
            part,
            location: location.to_string(),
            path: path.trim_matches('/').to_string(),
        }
    }

    /// The key it is kept under: `org/project/part`.
    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.org, self.project, self.part)
    }

    /// Whether the part `part` of `project` in org `self.org` is the one this
    /// lends (`space` being the lending org): the same folder, both sides
    /// agreeing, so taking either back ends it.
    pub fn matches(&self, space: &str, project: &Project, part: &Part) -> bool {
        self.project == project.core.id
            && self.part == part.id
            && part.space == space
            && part.location == self.location
            && part.path == self.path
    }
}

// ── actions ─────────────────────────────────────────────────────────────

/// Everything either app does to a project. As JSON
/// `{"action": "rename", "id": "p1", "name": "Amazing Grace"}`. The section
/// each belongs to is [`ProjectAction::section`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectAction {
    // core: either app
    Create {
        id: ProjectId,
        name: String,
        #[serde(default)]
        kind: String,
        created: i64,
    },
    Rename {
        id: ProjectId,
        name: String,
    },
    SetKind {
        id: ProjectId,
        kind: String,
    },
    /// Someone the project is for or with (a contact key or a name).
    AddPerson {
        id: ProjectId,
        person: String,
    },
    RemovePerson {
        id: ProjectId,
        person: String,
    },
    /// Put an app document in the project, or take it out.
    LinkDoc {
        id: ProjectId,
        doc: String,
        on: bool,
    },
    /// Delete the project.
    Remove {
        id: ProjectId,
    },
    // work: Task
    SetState {
        id: ProjectId,
        state: State,
    },
    SetDates {
        id: ProjectId,
        #[serde(default)]
        start: Option<Date>,
        #[serde(default)]
        target: Option<Date>,
    },
    // files: Drive
    AddPart {
        id: ProjectId,
        part: Part,
    },
    RemovePart {
        id: ProjectId,
        part: PartId,
    },
    SetPartAvailable {
        id: ProjectId,
        part: PartId,
        on: bool,
    },
    /// Share with another org (their slug), or stop.
    ShareWith {
        id: ProjectId,
        org: String,
        on: bool,
    },
}

impl ProjectAction {
    /// The project it is about.
    pub fn project(&self) -> &ProjectId {
        match self {
            ProjectAction::Create { id, .. }
            | ProjectAction::Rename { id, .. }
            | ProjectAction::SetKind { id, .. }
            | ProjectAction::AddPerson { id, .. }
            | ProjectAction::RemovePerson { id, .. }
            | ProjectAction::LinkDoc { id, .. }
            | ProjectAction::Remove { id }
            | ProjectAction::SetState { id, .. }
            | ProjectAction::SetDates { id, .. }
            | ProjectAction::AddPart { id, .. }
            | ProjectAction::RemovePart { id, .. }
            | ProjectAction::SetPartAvailable { id, .. }
            | ProjectAction::ShareWith { id, .. } => id,
        }
    }

    /// The section it writes.
    pub fn section(&self) -> Section {
        match self {
            ProjectAction::Create { .. }
            | ProjectAction::Rename { .. }
            | ProjectAction::SetKind { .. }
            | ProjectAction::AddPerson { .. }
            | ProjectAction::RemovePerson { .. }
            | ProjectAction::LinkDoc { .. }
            | ProjectAction::Remove { .. } => Section::Core,
            ProjectAction::SetState { .. } | ProjectAction::SetDates { .. } => Section::Work,
            ProjectAction::AddPart { .. }
            | ProjectAction::RemovePart { .. }
            | ProjectAction::SetPartAvailable { .. }
            | ProjectAction::ShareWith { .. } => Section::Files,
        }
    }
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum ProjectError {
    #[error("no project {project}")]
    NoSuchProject { project: ProjectId },
    #[error("project {project} already exists")]
    Exists { project: ProjectId },
    #[error("a project needs a name")]
    NoName,
    #[error("a project needs an id")]
    NoId,
    #[error("project {project} has no part {part}")]
    NoSuchPart { project: ProjectId, part: PartId },
    #[error("project {project} already has a part {part}")]
    PartExists { project: ProjectId, part: PartId },
    #[error("a part needs a label and a location")]
    BadPart,
    #[error("the work can't end before it starts")]
    DatesBackwards,
    #[error("{app:?} doesn't write a project's {section:?} section")]
    NotYourSection { app: App, section: Section },
    #[error("an empty {what} is not one")]
    Empty { what: String },
}

/// Every project, under one org's registry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Portfolio {
    projects: BTreeMap<ProjectId, Project>,
}

impl Portfolio {
    pub fn new() -> Portfolio {
        Portfolio::default()
    }

    pub fn get(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.get(id)
    }

    /// By name, ignoring case, as Drive lists them (then by id).
    pub fn list(&self) -> Vec<&Project> {
        let mut all: Vec<&Project> = self.projects.values().collect();
        all.sort_by_key(|project| (project.core.name.to_lowercase(), project.core.id.clone()));
        all
    }

    pub fn len(&self) -> usize {
        self.projects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
    }

    /// Only those the default list shows ([`State::is_current`]).
    pub fn current(&self) -> Vec<&Project> {
        self.list().into_iter().filter(|project| project.work.state.is_current()).collect()
    }

    /// The projects new work can be filed under: every one that isn't done
    /// or cancelled, the active ones first, then those planned or paused,
    /// then the stale, each group by name. A picker and a reader of
    /// `+Album` both use it, so they know the same projects and agree on
    /// which of two with one name is meant (the first).
    pub fn open(&self) -> Vec<&Project> {
        let mut open: Vec<&Project> = self.list().into_iter().filter(|project| !project.work.state.is_closed()).collect();
        open.sort_by_key(|project| project.work.state.rank());
        open
    }

    /// The portfolio after `by` does `action`, or why it can't.
    ///
    /// # Errors
    ///
    /// [`ProjectError::NotYourSection`] when `by` doesn't write that
    /// section, and one for each way an action can be refused.
    pub fn apply(&self, by: App, action: &ProjectAction) -> Result<Portfolio, ProjectError> {
        let section = action.section();
        if !by.may_write(section) {
            return Err(ProjectError::NotYourSection { app: by, section });
        }
        let id = action.project();
        let mut next = self.clone();
        if let ProjectAction::Create { id, name, kind, created } = action {
            if id.0.trim().is_empty() {
                return Err(ProjectError::NoId);
            }
            if name.trim().is_empty() {
                return Err(ProjectError::NoName);
            }
            if self.projects.contains_key(id) {
                return Err(ProjectError::Exists { project: id.clone() });
            }
            next.projects
                .insert(id.clone(), Project::new(id.clone(), name.trim(), kind, *created));
            return Ok(next);
        }
        if let ProjectAction::Remove { id } = action {
            next.projects
                .remove(id)
                .ok_or_else(|| ProjectError::NoSuchProject { project: id.clone() })?;
            return Ok(next);
        }
        let project = next
            .projects
            .get_mut(id)
            .ok_or_else(|| ProjectError::NoSuchProject { project: id.clone() })?;
        project.change(action)?;
        Ok(next)
    }
}

impl Project {
    /// Do an action that changes this project (not [`ProjectAction::Create`]
    /// or [`ProjectAction::Remove`], which are the portfolio's).
    fn change(&mut self, action: &ProjectAction) -> Result<(), ProjectError> {
        let nonempty = |text: &str, what: &str| {
            if text.trim().is_empty() {
                Err(ProjectError::Empty { what: what.to_string() })
            } else {
                Ok(text.trim().to_string())
            }
        };
        match action {
            ProjectAction::Create { .. } | ProjectAction::Remove { .. } => {}
            ProjectAction::Rename { name, .. } => {
                if name.trim().is_empty() {
                    return Err(ProjectError::NoName);
                }
                self.core.name = name.trim().to_string();
            }
            ProjectAction::SetKind { kind, .. } => {
                self.core.kind = if kind.trim().is_empty() {
                    DEFAULT_KIND.to_string()
                } else {
                    kind.trim().to_string()
                };
            }
            ProjectAction::AddPerson { person, .. } => {
                self.core.people.insert(nonempty(person, "person")?);
            }
            ProjectAction::RemovePerson { person, .. } => {
                self.core.people.remove(person.trim());
            }
            ProjectAction::LinkDoc { doc, on, .. } => {
                let doc = nonempty(doc, "document")?;
                if *on {
                    self.core.docs.insert(doc);
                } else {
                    self.core.docs.remove(&doc);
                }
            }
            ProjectAction::SetState { state, .. } => self.work.state = *state,
            ProjectAction::SetDates { start, target, .. } => {
                if start.zip(*target).is_some_and(|(start, target)| target < start) {
                    return Err(ProjectError::DatesBackwards);
                }
                self.work.start = *start;
                self.work.target = *target;
            }
            ProjectAction::AddPart { part, .. } => {
                if part.label.trim().is_empty() || part.location.trim().is_empty() || part.id.0.trim().is_empty() {
                    return Err(ProjectError::BadPart);
                }
                if self.files.parts.contains_key(&part.id) {
                    return Err(ProjectError::PartExists {
                        project: self.core.id.clone(),
                        part: part.id.clone(),
                    });
                }
                let part = Part {
                    path: part.path.trim_matches('/').to_string(),
                    ..part.clone()
                };
                self.files.parts.insert(part.id.clone(), part);
            }
            ProjectAction::RemovePart { part, .. } => {
                self.files.parts.remove(part).ok_or_else(|| ProjectError::NoSuchPart {
                    project: self.core.id.clone(),
                    part: part.clone(),
                })?;
            }
            ProjectAction::SetPartAvailable { part, on, .. } => {
                let project = self.core.id.clone();
                let found = self.files.parts.get_mut(part).ok_or(ProjectError::NoSuchPart {
                    project,
                    part: part.clone(),
                })?;
                found.available = *on;
            }
            ProjectAction::ShareWith { org, on, .. } => {
                let org = nonempty(org, "org")?;
                if *on {
                    self.files.shared_with.insert(org);
                } else {
                    self.files.shared_with.remove(&org);
                }
            }
        }
        Ok(())
    }
}

// ── the service ─────────────────────────────────────────────────────────

/// Every project, kept somewhere (a Loro document per project, carried by
/// Drive; or a fake). Every answer is as of now.
#[architect::service(fake)]
pub trait Projects {
    /// Do an action as `by`, by [`Portfolio::apply`]'s rule. **Every** front
    /// end comes through here.
    #[traced(name = "project action", record(action))]
    fn execute(&self, by: App, action: ProjectAction) -> Result<(), ProjectError>;

    /// One project, as of now.
    fn get(&self, id: ProjectId) -> Option<Project>;

    /// Every project.
    #[traced(skip)]
    fn portfolio(&self) -> Portfolio;

    /// The portfolio now, then again each time any project changes, here or
    /// on another device.
    fn changes(&self) -> architect::Subscription<Portfolio>;
}

/// The JSON Schema of [`ProjectAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectAction)
}

#[cfg(test)]
mod tests;
