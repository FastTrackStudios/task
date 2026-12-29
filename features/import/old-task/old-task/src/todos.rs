//! To-dos: every vault page that says it is a task, into [`TodoAction`]s.
//!
//! Old Task: `features/task/task-proto/src/doc.rs:68-95, 112-190` (which
//! pages are tasks, and the keys), `task/src/backend.rs:128-150` (the whole
//! vault is scanned, not just `Task/`), `crates/ui/src/process.rs:975-990`
//! (what "waiting on someone" wrote).
//!
//! What a to-do keeps: title, notes, status, priority, due, scheduled,
//! estimate, tags, contexts, project, parent, repeat, the dates completed,
//! its creator and when it was made. What it gains from the old words:
//! **who it waits on** (old Task wrote `Waiting on X.` as the first line of
//! the details and set the status), and **subtasks** (`workflow.parent`).
//! The in-progress status is not stored in the new Task: it was a running
//! clock, so it comes across as open and its inline time entries become
//! timer entries (see `timers`).

use std::collections::{BTreeMap, BTreeSet};

use people::Person;
use serde_yaml::Value;
use time::{Date, Duration, Instant, Zones};
use todo::{Anchor, Priority, Repeat, Status, Todo, TodoAction, TodoId};

use crate::{
    clock::Clock,
    common,
    front::{self, Front},
    org::Page,
    plan::Item,
    projects::ProjectIndex,
    report::{Kind, Note, Reason, Report},
};

/// Keys read into the new to-do (or into its time entries), or that carry
/// nothing: every other key with a value is a loss.
const KEPT: &[&str] = &[
    "type",
    "id",
    "title",
    "status",
    "priority",
    "due",
    "scheduled",
    "tags",
    "contexts",
    "projects",
    "projectId",
    "timeEstimate",
    "timeEntries",
    "recurrence",
    "recurrence_anchor",
    "complete_instances",
    "completedDate",
    "dateCreated",
    "dateModified",
    "createdBy",
    "createdByName",
    "workflow",
];

/// Keys old Task wrote that the new to-do has no place for.
const LOST: &[&str] = &[
    "milestoneId",
    "agentProfile",
    "dispatchedAgentTasks",
    "onBehalfOf",
    "onBehalfOfName",
];

/// A running or finished stretch inside a to-do's frontmatter.
pub(crate) struct Row {
    pub todo: String,
    pub origin: String,
    /// Where in `timeEntries` it was, for an id that survives a re-run.
    pub start: Result<Instant, String>,
    /// None while it runs.
    pub end: Result<Option<Instant>, String>,
    /// Whether the to-do it sits in is finished.
    pub todo_finished: bool,
}

pub(crate) struct Todos {
    pub items: Vec<Item<TodoAction>>,
    /// The vault path of each imported to-do, and its id.
    pub by_path: BTreeMap<String, String>,
    /// The project of each imported to-do that is in one, by the to-do's id.
    pub projects: BTreeMap<String, String>,
    pub rows: Vec<Row>,
}

/// Whether the page says it is a task: `type: task`, or `task` among its tags.
/// Exactly old Task's probe (`doc.rs:60-70`): no trimming, no case folding.
pub(crate) fn is_task(front: &Front) -> bool {
    front.map.get("type").and_then(Value::as_str) == Some("task")
        || front
            .map
            .get("tags")
            .and_then(Value::as_sequence)
            .is_some_and(|tags| tags.iter().any(|tag| tag.as_str() == Some("task")))
}

/// A to-do read but not yet ordered.
struct Draft {
    todo: Todo,
    parent: Option<String>,
    origin: String,
    path: String,
}

pub(crate) fn plan<Z: Zones>(tasks: Vec<(&Page, Front)>, projects: &ProjectIndex, clock: &Clock<'_, Z>, report: &mut Report) -> Todos {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    let mut firsts: BTreeMap<String, String> = BTreeMap::new();
    for (page, front) in tasks {
        report.read(Kind::Todo);
        let read = read_todo(page, &front, projects, clock, report);
        let Some(mut read) = read else {
            lose_rows(&front.map, &page.path, report);
            continue;
        };
        let id = read.draft.todo.id.0.clone();
        if let Some(first) = firsts.get(&id) {
            report.skip(Kind::Todo, &id, &page.path, Reason::DuplicateId { first: first.clone() });
            lose_rows(&front.map, &page.path, report);
            continue;
        }
        firsts.insert(id, page.path.clone());
        rows.append(&mut read.rows);
        drafts.push(read.draft);
    }

    let by_path = drafts.iter().map(|draft| (draft.path.clone(), draft.todo.id.0.clone())).collect();
    let projects = drafts
        .iter()
        .filter_map(|draft| Some((draft.todo.id.0.clone(), draft.todo.project.as_ref()?.0.clone())))
        .collect();
    let items = parents_first(drafts, report);
    Todos {
        items,
        by_path,
        projects,
        rows,
    }
}

/// The time entries of a to-do that was not imported: read, and left out with it.
fn lose_rows(map: &serde_yaml::Mapping, path: &str, report: &mut Report) {
    let count = map.get("timeEntries").and_then(Value::as_sequence).map_or(0, Vec::len);
    for at in 1..=count {
        report.read(Kind::InlineTime);
        report.skip(Kind::InlineTime, &format!("{path}#{at}"), path, Reason::TodoSkipped);
    }
}

struct Read {
    draft: Draft,
    rows: Vec<Row>,
}

fn read_todo<Z: Zones>(page: &Page, front: &Front, projects: &ProjectIndex, clock: &Clock<'_, Z>, report: &mut Report) -> Option<Read> {
    let map = &front.map;
    let (id, id_note) = common::uuid_id(map, &page.path);
    if let Some(note) = id_note {
        report.note(Kind::Todo, &id, note);
    }

    let title = match front::str_at(map, "title") {
        Some(title) => title,
        None => {
            report.note(Kind::Todo, &id, Note::TitleFromFile);
            front::file_stem(&page.path).to_string()
        }
    };
    if title.trim().is_empty() {
        report.skip(Kind::Todo, &id, &page.path, Reason::EmptyTitle);
        return None;
    }

    let (created, created_notes) = common::created(map, &["dateCreated", "dateModified"], page.modified, clock);
    for note in created_notes {
        report.note(Kind::Todo, &id, note);
    }

    let mut todo = Todo::new(&id, &title, created);
    // The writer sets the details off with one blank line (`doc.rs:337-340`).
    todo.notes = front.body.strip_prefix('\n').unwrap_or(&front.body).to_string();
    todo.creator = common::creator(map, "createdBy", "createdByName");

    set_status(&mut todo, map, page, clock, report);
    set_priority(&mut todo, map, report);
    todo.due = day(map, "due", &id, clock, report);
    todo.scheduled = day(map, "scheduled", &id, clock, report);
    todo.completed_on = day(map, "completedDate", &id, clock, report);
    todo.completed = completed_days(map, &id, clock, report);
    todo.estimate = front::int_at(map, "timeEstimate")
        .filter(|minutes| *minutes > 0)
        .map(Duration::minutes);
    if todo.estimate.is_none() && front::has(map, "timeEstimate") {
        report.lose(Kind::Todo, &id, "timeEstimate");
    }
    todo.tags = front::list_at(map, "tags")
        .into_iter()
        .map(|tag| tag.trim_start_matches('#').to_string())
        // `task` marked a page as a to-do in the vault; a to-do needs no marker.
        .filter(|tag| !tag.is_empty() && tag != "task")
        .collect();
    todo.contexts = front::list_at(map, "contexts")
        .into_iter()
        .map(|context| context.trim_start_matches('@').to_string())
        .filter(|word| !word.is_empty())
        .map(|word| format!("@{word}"))
        .collect();
    set_repeat(&mut todo, map, report);
    todo.project = project_of(map, &id, projects, report);

    let parent = parent_of(map, &id, report);
    for key in LOST {
        if front::has(map, key) {
            report.lose(Kind::Todo, &id, key);
        }
    }
    lose_workflow(map, &id, report);
    for key in front::unknown_keys(map, &KEPT.iter().chain(LOST).copied().collect::<Vec<_>>()) {
        report.lose(Kind::Todo, &id, &key);
    }

    let rows = time_rows(map, &id, &page.path, todo.status.is_terminal(), clock);
    if rows.is_empty() && front::has(map, "timeEntries") {
        report.lose(Kind::Todo, &id, "timeEntries");
    }
    Some(Read {
        draft: Draft {
            todo,
            parent,
            origin: page.path.clone(),
            path: page.path.clone(),
        },
        rows,
    })
}

/// A date at `key`, or none (with a note when there was text that wasn't one).
fn day<Z: Zones>(map: &serde_yaml::Mapping, key: &str, id: &str, clock: &Clock<'_, Z>, report: &mut Report) -> Option<Date> {
    let text = front::str_at(map, key)?;
    match clock.day(&text) {
        Some(day) => {
            if day.dropped_time && key != "completedDate" {
                report.note(
                    Kind::Todo,
                    id,
                    Note::TimeOfDayDropped {
                        field: key.into(),
                        text: text.clone(),
                    },
                );
            }
            Some(day.date)
        }
        None => {
            report.note(Kind::Todo, id, Note::BadDate { field: key.into(), text });
            None
        }
    }
}

/// The occurrences of a repeating to-do already done.
fn completed_days<Z: Zones>(map: &serde_yaml::Mapping, id: &str, clock: &Clock<'_, Z>, report: &mut Report) -> BTreeSet<Date> {
    let mut days = BTreeSet::new();
    for text in front::list_at(map, "complete_instances") {
        match clock.day(&text) {
            Some(day) => {
                days.insert(day.date);
            }
            None => {
                let field = "complete_instances".into();
                report.note(Kind::Todo, id, Note::BadDate { field, text });
            }
        }
    }
    days
}

fn set_status<Z: Zones>(todo: &mut Todo, map: &serde_yaml::Mapping, page: &Page, clock: &Clock<'_, Z>, report: &mut Report) {
    let word = front::str_at(map, "status").unwrap_or_default();
    todo.status = Status::parse(&word).unwrap_or_else(|| {
        report.note(Kind::Todo, &todo.id.0, Note::UnknownStatus(word.clone()));
        Status::Open
    });
    if todo.status != Status::Waiting {
        return;
    }
    // Old Task wrote "Waiting on X." as the first line of the details.
    let who = todo.notes.lines().find(|line| !line.trim().is_empty()).and_then(waiting_on);
    let person = who.and_then(|name| Person::named(&name).ok()).unwrap_or_else(|| {
        report.note(Kind::Todo, &todo.id.0, Note::WaitingPersonUnknown);
        Person::named("Someone").expect("\"Someone\" is a name")
    });
    // When it was asked: when it was made as a waiting item, which is what the
    // old Process screen did (it wrote the to-do and the words in one go).
    let asked = ["dateCreated", "dateModified"]
        .iter()
        .find_map(|key| front::str_at(map, key).and_then(|text| clock.day(&text)).map(|day| day.date))
        .or_else(|| page.modified.and_then(crate::clock::utc_date));
    let asked_on = asked.unwrap_or_else(|| {
        let epoch = Date::new(1970, 1, 1).expect("1970-01-01 is a date");
        report.note(Kind::Todo, &todo.id.0, Note::WaitingDateGuessed(epoch.to_string()));
        epoch
    });
    todo.waiting = Some(todo::Waiting { person, asked_on });
}

/// `Waiting on Sam.` is `Sam`.
fn waiting_on(line: &str) -> Option<String> {
    let name = line.trim().strip_prefix("Waiting on ")?.strip_suffix('.')?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn set_priority(todo: &mut Todo, map: &serde_yaml::Mapping, report: &mut Report) {
    if let Some(word) = front::str_at(map, "priority") {
        todo.priority = Priority::parse(&word).unwrap_or_else(|| {
            report.note(Kind::Todo, &todo.id.0, Note::UnknownPriority(word));
            Priority::Normal
        });
    }
}

fn set_repeat(todo: &mut Todo, map: &serde_yaml::Mapping, report: &mut Report) {
    let Some(rule) = front::str_at(map, "recurrence") else { return };
    let anchor = match front::str_at(map, "recurrence_anchor").as_deref() {
        None | Some("scheduled") => Anchor::Scheduled,
        Some("completion") => Anchor::Completion,
        Some(other) => {
            report.note(Kind::Todo, &todo.id.0, Note::UnknownAnchor(other.to_string()));
            Anchor::Scheduled
        }
    };
    match Repeat::new(&rule, anchor) {
        Ok(repeat) => todo.repeat = Some(repeat),
        Err(_) => report.note(Kind::Todo, &todo.id.0, Note::RepeatUnreadable(rule)),
    }
}

/// `projectId` is authoritative; the `projects:` links are a hint, used only
/// when there is no id. A to-do is in one project, so every link that names
/// another, or none, is in the report.
fn project_of(map: &serde_yaml::Mapping, id: &str, projects: &ProjectIndex, report: &mut Report) -> Option<project::ProjectId> {
    let links = front::list_at(map, "projects");
    if links.is_empty() && front::has(map, "projects") {
        report.lose(Kind::Todo, id, "projects");
    }
    let named = front::str_at(map, "projectId");
    let found = match &named {
        Some(text) => {
            let found = projects.resolve(text);
            if found.is_none() {
                report.note(Kind::Todo, id, Note::ProjectMissing(text.clone()));
            }
            found
        }
        None => links.iter().find_map(|link| {
            let found = projects.by_link(link)?;
            report.note(Kind::Todo, id, Note::ProjectFromLink(link.clone()));
            Some(found)
        }),
    };
    for link in links {
        if found.is_some() && projects.by_link(&link) == found {
            continue;
        }
        let note = if found.is_none() && named.is_none() {
            Note::ProjectLinkUnresolved(link)
        } else {
            Note::ProjectLinkUnused(link)
        };
        report.note(Kind::Todo, id, note);
    }
    found.map(project::ProjectId)
}

/// `workflow.parent`: the to-do this is a subtask of.
fn parent_of(map: &serde_yaml::Mapping, id: &str, report: &mut Report) -> Option<String> {
    let workflow = map.get("workflow")?.as_mapping()?;
    let text = front::str_at(workflow, "parent")?;
    match uuid::Uuid::parse_str(&text) {
        Ok(parent) => Some(parent.to_string()),
        Err(_) => {
            report.note(Kind::Todo, id, Note::ParentUnreadable(text));
            None
        }
    }
}

/// Everything else in `workflow:` (cycle, estimate, assignees…) belongs to
/// the issue tracker the new Task is not.
fn lose_workflow(map: &serde_yaml::Mapping, id: &str, report: &mut Report) {
    let Some(workflow) = map.get("workflow").and_then(Value::as_mapping) else {
        if front::has(map, "workflow") {
            report.lose(Kind::Todo, id, "workflow");
        }
        return;
    };
    if front::has(workflow, "parent") && front::str_at(workflow, "parent").is_none() {
        report.lose(Kind::Todo, id, "workflow.parent");
    }
    for key in front::unknown_keys(workflow, &["parent"]) {
        report.lose(Kind::Todo, id, &format!("workflow.{key}"));
    }
}

/// The `timeEntries` rows of a to-do (old Task read `startTime` and
/// `endTime`, and dropped a row with no readable start).
fn time_rows<Z: Zones>(map: &serde_yaml::Mapping, id: &str, path: &str, finished: bool, clock: &Clock<'_, Z>) -> Vec<Row> {
    let Some(entries) = map.get("timeEntries").and_then(Value::as_sequence) else {
        return Vec::new();
    };
    entries
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            let row = entry.as_mapping();
            let start = row
                .and_then(|row| front::str_at(row, "startTime"))
                .ok_or_else(|| format!("row {}: no startTime", at + 1))
                .and_then(|text| clock.instant(&text).ok_or_else(|| format!("row {}: startTime {text}", at + 1)));
            // Without one it still runs; one nobody can read is not running.
            let end = match row.and_then(|row| front::str_at(row, "endTime")) {
                None => Ok(None),
                Some(text) => clock
                    .instant(&text)
                    .map(Some)
                    .ok_or_else(|| format!("row {}: endTime {text}", at + 1)),
            };
            Row {
                todo: id.to_string(),
                origin: path.to_string(),
                start,
                end,
                todo_finished: finished,
            }
        })
        .collect()
}

/// The drafts as `Add` actions, every to-do after its parent. A parent that
/// wasn't imported, or that would make a loop, leaves the child a to-do of
/// its own (and says so).
fn parents_first(mut drafts: Vec<Draft>, report: &mut Report) -> Vec<Item<TodoAction>> {
    drafts.sort_by(|a, b| a.path.cmp(&b.path));
    let known: BTreeSet<String> = drafts.iter().map(|draft| draft.todo.id.0.clone()).collect();
    for draft in &mut drafts {
        if let Some(parent) = draft.parent.clone() {
            if parent == draft.todo.id.0 {
                draft.parent = None;
                report.note(Kind::Todo, &draft.todo.id.0, Note::ParentCycle);
            } else if !known.contains(&parent) {
                draft.parent = None;
                report.note(Kind::Todo, &draft.todo.id.0, Note::ParentMissing(parent));
            }
        }
    }
    // Break loops: follow each chain up; a chain that comes back to where it started is cut there.
    let parents: BTreeMap<String, Option<String>> = drafts.iter().map(|draft| (draft.todo.id.0.clone(), draft.parent.clone())).collect();
    for draft in &mut drafts {
        let mut up = draft.parent.clone();
        let mut steps = 0;
        while let Some(parent) = up {
            if parent == draft.todo.id.0 || steps > parents.len() {
                draft.parent = None;
                report.note(Kind::Todo, &draft.todo.id.0, Note::ParentCycle);
                break;
            }
            up = parents.get(&parent).cloned().flatten();
            steps += 1;
        }
    }

    let mut ordered: Vec<Item<TodoAction>> = Vec::with_capacity(drafts.len());
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let mut waiting: Vec<Draft> = Vec::new();
    // Roots first, then each generation under them, in path order throughout.
    let mut remaining = drafts;
    loop {
        let before = remaining.len();
        for draft in remaining {
            if draft.parent.as_ref().is_none_or(|parent| placed.contains(parent)) {
                ordered.push(item_of(draft));
            } else {
                waiting.push(draft);
            }
        }
        // Whoever was placed this round is a parent for the next.
        placed.extend(ordered.iter().map(|item| item.id.clone()));
        if waiting.is_empty() || waiting.len() == before {
            // Anything left can't be placed (a chain through a cut link): added as roots.
            ordered.extend(waiting.into_iter().map(|mut draft| {
                draft.todo.parent = None;
                item_of(draft)
            }));
            break;
        }
        remaining = std::mem::take(&mut waiting);
    }
    ordered
}

fn item_of(mut draft: Draft) -> Item<TodoAction> {
    draft.todo.parent = draft.parent.map(TodoId);
    Item {
        kind: Kind::Todo,
        id: draft.todo.id.0.clone(),
        origin: draft.origin,
        actions: vec![TodoAction::Add { todo: draft.todo }],
    }
}

/// The to-do `path` names, in the `task_note_path` spellings old Task wrote.
pub(crate) fn find_by_path<'a>(by_path: &'a BTreeMap<String, String>, path: &str) -> Option<&'a String> {
    let path = path.trim();
    by_path.get(path).or_else(|| by_path.get(&format!("{path}.md")))
}
