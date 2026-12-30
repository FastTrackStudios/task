//! Which entries the timer has, narrowed to days, a project or a to-do, and
//! putting one right afterwards.

use project::Projects;
use time::{Duration, Interval};
use time_report::Directory;
use timer::{Entry, EntryChange, EntryId, Filter, For, TimerAction, Timers};
use todo::{TodoId, Todos};

use crate::{EntryEdit, EntryRow, Env, Failure, Reply, Services, TimerQuery, days, entry_row, projects, todos, words};

/// How many entries are listed when nobody says.
const A_SCREENFUL: usize = 20;

/// The entries that match, the latest first; how many match in all, and how
/// long they are together.
pub(crate) fn query(services: &Services, env: &Env, query: &TimerQuery) -> Result<Reply, Failure> {
    let log = services.timers.log().settled();
    let filter = Filter {
        within: within(env, query)?,
        on: query.todo.as_ref().map(|id| For::Todo(id.trim().to_string())),
        ..Filter::default()
    };
    let project = query.project.as_deref().map(|name| projects::find(services, name)).transpose()?;
    let directory = directory(services);
    let mut found: Vec<&Entry> = log.list(&filter, env.now);
    if let Some(project) = &project {
        found.retain(|entry| directory.project_of(&entry.on).as_ref() == Some(&project.core.id.0));
    }
    found.reverse();
    // Of an entry over the edge of the days asked for, the part inside them,
    // as a report counts it.
    let inside = |entry: &Entry| match &filter.within {
        Some(within) => entry
            .interval(env.now)
            .clipped_to(within)
            .map_or(Duration::ZERO, |part| part.length()),
        None => entry.length(env.now),
    };
    let together = found.iter().fold(Duration::ZERO, |sum, entry| sum.plus(inside(entry)));
    let portfolio = services.projects.portfolio();
    let row = |entry: &Entry| EntryRow {
        project: directory.project_of(&entry.on).map(|id| projects::name_of(&portfolio, &id)),
        ..entry_row(entry, env.now)
    };
    let shown = found.iter().copied().take(query.limit.unwrap_or(A_SCREENFUL));
    Ok(Reply::Timers {
        running: log.running().map(|entry| row(&entry)),
        entries: shown.map(row).collect(),
        total: found.len(),
        total_seconds: together.as_seconds(),
    })
}

/// The days asked for: from one to another (to today when no one says), or
/// all of them.
fn within(env: &Env, query: &TimerQuery) -> Result<Option<Interval>, Failure> {
    let today = env.today();
    let day = |text: Option<&str>| text.map(|text| words::day_back(text, today)).transpose();
    let (from, to) = match (day(query.from.as_deref())?, day(query.to.as_deref())?) {
        (None, None) => return Ok(None),
        (Some(from), to) => (from, to.unwrap_or(today.max(from))),
        (None, Some(_)) => return Err(Failure::Input("say from which day, too".into())),
    };
    let window = days(env, from, to)?;
    Ok(Interval::new(window.from, window.to))
}

/// Which project each to-do is in, and who each project is for: what turns
/// an entry on a to-do into time on a project.
pub(crate) fn directory(services: &Services) -> Directory {
    let mut directory = Directory::default();
    for todo in services.todos.list().iter() {
        if let Some(project) = &todo.project {
            directory.todo_project.insert(todo.id.0.clone(), project.0.clone());
        }
    }
    for project in services.projects.portfolio().list() {
        directory
            .project_people
            .insert(project.core.id.0.clone(), project.core.people.clone());
    }
    directory
}

/// Put an entry right: its words, when it started and ended, what it was for.
pub(crate) fn edit(services: &Services, env: &Env, edit: &EntryEdit) -> Result<Reply, Failure> {
    let id = EntryId(edit.id.trim().to_string());
    let entry = services.timers.get(id.clone()).ok_or_else(|| Failure::NotFound {
        what: "entry",
        id: id.0.clone(),
    })?;
    // A clock alone is on the day the entry started; its end's, on the day it
    // starts now.
    let day = words::day_of(env, entry.start);
    let start = edit.start.as_deref().map(|text| words::moment(env, text, day)).transpose()?;
    let day = start.map_or(day, |start| words::day_of(env, start));
    let end = edit.end.as_deref().map(|text| words::moment(env, text, day)).transpose()?;
    let change = EntryChange {
        description: edit.description.clone(),
        on: spent_on(services, edit)?,
        start,
        end: end.map(Some),
        ..EntryChange::default()
    };
    services.timers.execute(TimerAction::Edit { id: id.clone(), change })?;
    Ok(Reply::Done { id: Some(id.0) })
}

/// What the entry is for now: one to-do, one project, or (`none`) nothing yet.
fn spent_on(services: &Services, edit: &EntryEdit) -> Result<Option<For>, Failure> {
    match (&edit.todo, &edit.project) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(Failure::Input(
            "an entry is for one thing: a to-do, or a project (a to-do's project is known by the to-do)".into(),
        )),
        (Some(id), None) => {
            let known = words::or_none(id, |id| {
                let id = TodoId(id.to_string());
                services
                    .todos
                    .get(id.clone())
                    .map(|todo| For::Todo(todo.id.0))
                    .ok_or_else(|| todos::missing(&id))
            })?;
            Ok(Some(known.unwrap_or(For::None)))
        }
        (None, Some(name)) => {
            let known = words::or_none(name, |name| projects::find(services, name))?;
            Ok(Some(known.map_or(For::None, |project| For::Project(project.core.id.0))))
        }
    }
}
