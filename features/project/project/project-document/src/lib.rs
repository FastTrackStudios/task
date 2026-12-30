//! The shared project as Loro documents, one per project.
//!
//! A project is a piece of work that both Task and Drive have a stake in.
//! **One Loro document per project**, named `project:<id>` (carried as
//! `<org>/project:<id>`), laid out as three root maps, one per section of
//! [`project::Project`]:
//!
//! ```text
//! core                          written by either app, only through ProjectAction
//!   id, name, kind, created     values
//!   people, docs                sets: a map of element → true
//!   removed                     true once the project is deleted
//! work                          written by Task
//!   state, start, target        values
//!   planned                     true beside `state: on_hold`: a planned project
//! files                         written by Drive
//!   parts                       a map of part id → a map of its fields
//!   shared_with                 a set of org slugs
//! ```
//!
//! Each app writes only its own section and leaves the other's alone
//! ([`project::App::may_write`]), so one app's upgrade never rewrites the
//! other's data, and a section nobody has written reads as its default: a
//! project Drive made (core and files) is one Task, installed later, finds
//! with a `work` of `active` and no dates, and Task adds the work.
//!
//! **Read by older apps.** An app that has no word for a state reads none of
//! the project, so a state newer than the first five is never written as
//! `state`: a planned project is `on_hold` with `planned` beside it, which an
//! older Task or Drive shows as on hold. A word this version doesn't know is
//! read as active, for the same reason.
//!
//! Why one document per project and not one for all of them: a project is
//! shared with other orgs one by one (Drive lends exactly the documents of the
//! projects it shares), a part list can be long, and a person opens one
//! project at a time. Sets are sets and parts are maps of maps, so two
//! devices adding different people, or toggling different parts, both keep
//! their change.
//!
//! **Writing** is by diffing: [`ProjectDocuments`] asks
//! [`project::Portfolio::apply`] what the portfolio becomes and [`write`]s the
//! difference of the one project the action is about. Storage names no
//! action. **Deleting** a project sets `core.removed`: a document cannot be
//! un-synced, so the mark is what says it is gone, on every device.
//!
//! This crate depends on the `project` contract and Loro (and the async
//! plumbing of a feed), and on nothing else of Task's. Where documents come
//! from is a [`ProjectSource`]: Drive's own, a test's, or Task's assembly's.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError, Weak},
};

use architect::Subscription;
use futures_util::StreamExt;
use loro::{LoroDoc, LoroMap, LoroValue};
use project::{App, Portfolio, Project, ProjectAction, ProjectError, ProjectId, Projects, State};
use serde_json::{Map, Value, json};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// What a project document's name starts with; its id follows.
pub const PREFIX: &str = "project:";

/// The name of project `id`'s document within its org: `project:<id>`.
pub fn document_name(id: &ProjectId) -> String {
    format!("{PREFIX}{id}")
}

/// The project a document name is for, when it is a project's.
pub fn project_of(name: &str) -> Option<ProjectId> {
    name.strip_prefix(PREFIX)
        .filter(|id| !id.is_empty())
        .map(|id| ProjectId(id.to_string()))
}

/// How a document commits what was written to it: it commits the document,
/// then tells wherever it is carried to send the change and keep a copy.
pub type Commit = Arc<dyn Fn() + Send + Sync>;

/// One project's Loro document, and how to flush it. Every clone is the
/// same document.
#[derive(Clone)]
pub struct Handle {
    pub doc: LoroDoc,
    commit: Commit,
}

impl Handle {
    pub fn new(doc: LoroDoc, commit: Commit) -> Handle {
        Handle { doc, commit }
    }

    fn commit(&self) {
        (self.commit)();
    }
}

/// Where project documents come from.
pub trait ProjectSource: Send + Sync + 'static {
    /// The id of every project document that exists now.
    fn ids(&self) -> Vec<ProjectId>;

    /// Project `id`'s document, opened (empty until what is kept of it
    /// arrives) if it wasn't yet. The same id is the same document.
    fn open(&self, id: &ProjectId) -> Handle;

    /// Call `changed` whenever a project document appears (here or on
    /// another device).
    fn watch(&self, changed: Arc<dyn Fn() + Send + Sync>);
}

// ── one project's document ──────────────────────────────────────────────

/// The project in `doc`, if there is one: its core is written and it isn't
/// removed. A section nobody wrote reads as its default, and dates two
/// devices moved past each other as [`project::Work::settled`] says.
pub fn read(doc: &LoroDoc) -> Option<Project> {
    let Sections { mut core, mut work, files } = current(doc);
    if core.get("removed") == Some(&Value::Bool(true)) || !core.contains_key("id") {
        return None;
    }
    core.remove("removed");
    state_from_kept(&mut work);
    let mut project: Project = serde_json::from_value(json!({ "core": core, "work": work, "files": files })).ok()?;
    project.work = project.work.settled();
    Some(project)
}

/// The key beside `state` that tells a planned project from one on hold.
const PLANNED: &str = "planned";

/// The state as an older app can read it: planned is on hold, with
/// [`PLANNED`] beside it.
fn state_to_keep(work: &mut Map<String, Value>) {
    let planned = work.get("state").and_then(Value::as_str) == Some(State::Planned.as_str());
    if planned {
        work.insert("state".into(), State::OnHold.as_str().into());
    }
    work.insert(PLANNED.into(), planned.into());
}

/// The state [`state_to_keep`] wrote. An older app that has since moved the
/// project on wrote `state` alone, so `planned` counts only beside `on_hold`.
/// A word this version doesn't know (a newer app's) is left out, so the
/// project reads as active and is not lost.
fn state_from_kept(work: &mut Map<String, Value>) {
    let planned = work.remove(PLANNED) == Some(Value::Bool(true));
    let Some(kept) = work.get("state").cloned() else { return };
    if planned && kept.as_str() == Some(State::OnHold.as_str()) {
        work.insert("state".into(), State::Planned.as_str().into());
    } else if serde_json::from_value::<State>(kept).is_err() {
        work.remove("state");
    }
}

/// The three sections as the document holds them now, as the JSON a
/// [`Project`] is made from (a set read back as an array).
fn current(doc: &LoroDoc) -> Sections {
    let section = |name: &str, sets: &[&str]| {
        let mut fields = match Value::from(doc.get_map(name).get_deep_value()) {
            Value::Object(fields) => fields,
            _ => Map::new(),
        };
        sets_to_arrays(&mut fields, sets);
        fields
    };
    Sections {
        core: section("core", &["people", "docs"]),
        work: section("work", &[]),
        files: section("files", &["shared_with"]),
    }
}

/// A set is a map of element → true: read it as the array the contract's
/// value is made from.
fn sets_to_arrays(fields: &mut Map<String, Value>, sets: &[&str]) {
    for set in sets {
        if let Some(Value::Object(members)) = fields.get(*set) {
            let elements = members
                .iter()
                .filter(|(_, on)| **on == Value::Bool(true))
                .map(|(element, _)| Value::String(element.clone()))
                .collect();
            fields.insert((*set).to_string(), Value::Array(elements));
        }
    }
}

/// Write what differs between `before` and `after` into `doc`, section by
/// section, without committing. `None` before is a project that isn't there
/// yet; `None` after is one that is deleted. A section is written only where
/// it changed, so an app that changed its own section never touches
/// another's.
pub fn write(doc: &LoroDoc, before: Option<&Project>, after: Option<&Project>) {
    let Some(after) = after else {
        if before.is_some() {
            doc.get_map("core").insert("removed", true).expect("a root map takes a value");
        }
        return;
    };
    let now = sections(after);
    let was = match before {
        Some(before) => as_held(sections(before), &now, doc),
        None => {
            // A project made here: against what the document holds (a
            // project deleted and made again leaves its old fields), and a
            // section nobody wrote is the default one, so making a project
            // writes only its core.
            let mut held = current(doc);
            let fresh = sections(&Project::new(
                after.core.id.clone(),
                &after.core.name,
                &after.core.kind,
                after.core.created,
            ));
            if held.work.is_empty() {
                held.work = fresh.work;
            }
            if held.files.is_empty() {
                held.files = fresh.files;
            }
            held
        }
    };
    // A project made again after it was deleted is not removed any more.
    let core = doc.get_map("core");
    if core.get("removed").is_some() {
        core.insert("removed", false).expect("a root map takes a value");
    }
    write_fields(&core, &was.core, &now.core, &["people", "docs"], &[]);
    write_fields(&doc.get_map("work"), &was.work, &now.work, &[], &[]);
    write_fields(&doc.get_map("files"), &was.files, &now.files, &["shared_with"], &["parts"]);
}

/// `was`, with the dates or the state taken from the document wherever `now`
/// changes one of them. What is read is not always what is held: a start put
/// on the day it is due ([`project::Work::settled`]), or a `planned` left
/// beside another state. Fields read together are written together.
fn as_held(mut was: Sections, now: &Sections, doc: &LoroDoc) -> Sections {
    let held = current(doc).work;
    for keys in [["start", "target"], ["state", PLANNED]] {
        if keys.iter().all(|key| was.work.get(*key) == now.work.get(*key)) {
            continue;
        }
        for key in keys {
            if let Some(value) = held.get(key) {
                was.work.insert(key.into(), value.clone());
            }
        }
    }
    was
}

/// The three sections, as the document keeps them.
struct Sections {
    core: Map<String, Value>,
    work: Map<String, Value>,
    files: Map<String, Value>,
}

fn sections(project: &Project) -> Sections {
    let Value::Object(mut all) = serde_json::to_value(project).expect("a project is JSON") else {
        unreachable!("a project is an object");
    };
    let mut take = |name: &str| match all.remove(name) {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    let mut kept = Sections {
        core: take("core"),
        work: take("work"),
        files: take("files"),
    };
    state_to_keep(&mut kept.work);
    kept
}

/// Bring `map` from what `was` held to what `now` holds. `sets` are fields
/// that are sets of strings; `keyed` are fields that are maps of id to an
/// object of values. Every other field is a value. A field that did not
/// change is not written, so what another device wrote there stays.
fn write_fields(map: &LoroMap, was: &Map<String, Value>, now: &Map<String, Value>, sets: &[&str], keyed: &[&str]) {
    for (name, value) in now {
        let before = was.get(name);
        if before == Some(value) {
            continue;
        }
        if sets.contains(&name.as_str()) {
            write_set(map, name, before, value);
        } else if keyed.contains(&name.as_str()) {
            write_keyed(map, name, before, value);
        } else {
            map.insert(name, LoroValue::from(value.clone()))
                .expect("a map of an open document takes a value");
        }
    }
}

/// The mergeable map at `key`; one that isn't (a plain value was there) is
/// replaced.
fn ensure_map(parent: &LoroMap, key: &str) -> LoroMap {
    parent.ensure_mergeable_map(key).unwrap_or_else(|_| {
        parent.delete(key).expect("a map of an open document takes a delete");
        parent
            .ensure_mergeable_map(key)
            .expect("a key with nothing at it takes a mergeable map")
    })
}

fn strings(value: Option<&Value>) -> BTreeSet<&str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn write_set(map: &LoroMap, name: &str, was: Option<&Value>, now: &Value) {
    let (was, now) = (strings(was), strings(Some(now)));
    if was == now {
        return;
    }
    let set = ensure_map(map, name);
    for removed in was.difference(&now) {
        set.delete(removed).expect("a map of an open document takes a delete");
    }
    for added in now.difference(&was) {
        set.insert(added, true).expect("a map of an open document takes a value");
    }
}

fn write_keyed(map: &LoroMap, name: &str, was: Option<&Value>, now: &Value) {
    let empty = Map::new();
    let was = was.and_then(Value::as_object).unwrap_or(&empty);
    let Some(now) = now.as_object() else { return };
    let keyed = ensure_map(map, name);
    for gone in was.keys().filter(|key| !now.contains_key(*key)) {
        keyed.delete(gone).expect("a map of an open document takes a delete");
    }
    for (key, item) in now {
        let before = was.get(key);
        if before == Some(item) {
            continue;
        }
        if let Some(fields) = item.as_object() {
            write_fields(
                &ensure_map(&keyed, key),
                before.and_then(Value::as_object).unwrap_or(&empty),
                fields,
                &[],
                &[],
            );
        }
    }
}

// ── the service over every project ──────────────────────────────────────

struct Opened {
    handle: Handle,
    _subscription: loro::Subscription,
}

struct Shared {
    source: Box<dyn ProjectSource>,
    open: Mutex<BTreeMap<ProjectId, Opened>>,
    ticks: Arc<watch::Sender<u64>>,
}

impl Shared {
    /// Open every project document the source has that isn't open yet.
    fn refresh(&self) {
        let missing: Vec<ProjectId> = {
            let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            self.source.ids().into_iter().filter(|id| !open.contains_key(id)).collect()
        };
        for id in missing {
            self.open_one(&id);
        }
    }

    /// `id`'s document, opened if it wasn't. Opened outside the lock: a
    /// source may tell of a new document while it opens one.
    fn open_one(&self, id: &ProjectId) -> Handle {
        if let Some(opened) = self.open.lock().unwrap_or_else(PoisonError::into_inner).get(id) {
            return opened.handle.clone();
        }
        let handle = self.source.open(id);
        let ticks = self.ticks.clone();
        let subscription = handle.doc.subscribe_root(Arc::new(move |_| {
            ticks.send_modify(|count| *count += 1);
        }));
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let handle = open
            .entry(id.clone())
            .or_insert(Opened {
                handle,
                _subscription: subscription,
            })
            .handle
            .clone();
        drop(open);
        self.ticks.send_modify(|count| *count += 1);
        handle
    }

    fn portfolio(&self) -> Portfolio {
        self.refresh();
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let projects: Map<String, Value> = open
            .iter()
            .filter_map(|(id, opened)| {
                let project = read(&opened.handle.doc)?;
                Some((id.0.clone(), serde_json::to_value(project).ok()?))
            })
            .collect();
        // `Portfolio` is built from its serialized form: the contract has no
        // constructor from projects, and its one field is the map.
        serde_json::from_value(json!({ "projects": projects })).expect("projects read from documents make a portfolio")
    }
}

/// Every project, one Loro document each.
pub struct ProjectDocuments {
    shared: Arc<Shared>,
    writing: Mutex<()>,
}

impl ProjectDocuments {
    /// The projects `source` has, now and as they appear.
    pub fn new(source: impl ProjectSource) -> ProjectDocuments {
        let shared = Arc::new(Shared {
            source: Box::new(source),
            open: Mutex::new(BTreeMap::new()),
            ticks: Arc::new(watch::Sender::new(0)),
        });
        let weak: Weak<Shared> = Arc::downgrade(&shared);
        shared.source.watch(Arc::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared.refresh();
            }
        }));
        shared.refresh();
        ProjectDocuments {
            shared,
            writing: Mutex::new(()),
        }
    }
}

impl Projects for ProjectDocuments {
    fn execute(&self, by: App, action: ProjectAction) -> Result<(), ProjectError> {
        // One writer at a time: the portfolio read is the one written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.shared.portfolio();
        let after = before.apply(by, &action)?;
        let id = action.project();
        let handle = self.shared.open_one(id);
        write(&handle.doc, before.get(id), after.get(id));
        handle.commit();
        Ok(())
    }

    fn get(&self, id: ProjectId) -> Option<Project> {
        self.shared.refresh();
        let handle = self
            .shared
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)?
            .handle
            .clone();
        read(&handle.doc)
    }

    fn portfolio(&self) -> Portfolio {
        self.shared.portfolio()
    }

    fn changes(&self) -> Subscription<Portfolio> {
        let shared = self.shared.clone();
        let mut last: Option<Portfolio> = None;
        Box::pin(WatchStream::new(self.shared.ticks.subscribe()).filter_map(move |_| {
            let now = shared.portfolio();
            let fresh = last.as_ref() != Some(&now);
            if fresh {
                last = Some(now.clone());
            }
            std::future::ready(fresh.then_some(now))
        }))
    }
}

#[cfg(test)]
mod tests;
