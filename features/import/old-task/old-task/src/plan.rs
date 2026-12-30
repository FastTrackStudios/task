//! From an [`OldOrg`] to a [`Plan`]: the contracts' actions to replay, in
//! the order they must be replayed, and the first half of the [`Report`].
//!
//! Pure: it reads the values it is given and answers with values. Nothing
//! here touches a store, a clock or a disk, so the same org always plans
//! the same.

use capture::CaptureAction;
use event::EventAction;
use project::ProjectAction;
use time::{Instant, Zone, Zones};
use timer::TimerAction;
use todo::TodoAction;

use crate::{
    captures::{self, Becomes},
    clock::Clock,
    events,
    front::{self, Front},
    org::{Area, OldOrg, Page, Unreadable},
    projects,
    report::{Kind, Reason, Report},
    timers::{self, Targets},
    todos,
};

/// What the import needs to know that the old files don't say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The owner's time zone: old Task read a bare day, and expanded a
    /// repeat, in its server's zone, and nothing was written down. A zone
    /// that is wrong moves a weekly event a day for part of the year.
    pub zone: Zone,
    /// Read the stores and say what would happen; write nothing.
    pub dry_run: bool,
    /// The moment of the import: how long a clock still running has run.
    pub now: Instant,
}

/// One old record and the actions that bring it across. The first action
/// makes the thing; anything after it adjusts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item<A> {
    pub kind: Kind,
    /// The id it will have in the new store.
    pub id: String,
    /// The file or table it was read from.
    pub origin: String,
    pub actions: Vec<A>,
}

/// Everything to replay, in an order that works: projects, then the to-dos
/// that point at them (parents first), then captures, events and time.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub projects: Vec<Item<ProjectAction>>,
    pub todos: Vec<Item<TodoAction>>,
    pub captures: Vec<Item<CaptureAction>>,
    pub events: Vec<Item<EventAction>>,
    /// Finished stretches first, oldest first, then the one still running.
    pub timers: Vec<Item<TimerAction>>,
    /// What reading found: counts read, records skipped, fields lost,
    /// guesses. The replay adds what was imported.
    pub report: Report,
}

/// Plan the import of `org`. `zones` says what the owner's zone means on a
/// day.
pub fn plan<Z: Zones>(org: &OldOrg, options: &Options, zones: &Z) -> Plan {
    let mut report = Report::new(options.zone.name(), options.dry_run);
    report.missing.clone_from(&org.missing);
    let clock = Clock {
        zone: &options.zone,
        zones,
    };

    fn sorted(pages: &[Page]) -> Vec<&Page> {
        let mut pages: Vec<&Page> = pages.iter().collect();
        pages.sort_by(|a, b| a.path.cmp(&b.path));
        pages
    }
    let vault = sorted(&org.vault);
    let tier = sorted(&org.projects);

    // Sort the vault: a capture, an event, a to-do, a project from before the
    // projects folder, or a note that is none of Task's.
    let mut capture_pages: Vec<&Page> = Vec::new();
    let mut event_pages: Vec<&Page> = Vec::new();
    let mut tasks: Vec<(&Page, Front)> = Vec::new();
    let mut legacy: Vec<&Page> = Vec::new();
    for page in vault {
        if captures::is_capture_path(&page.path) {
            capture_pages.push(page);
        } else if events::is_event_path(&page.path) {
            event_pages.push(page);
        } else {
            match front::read(&page.text) {
                Ok(front) if todos::is_task(&front) => tasks.push((page, front)),
                Ok(front) if projects::looks_like_project(&front) => legacy.push(page),
                Err(front::NoFront::NotYaml(why)) => report
                    .unread_pages
                    .push((page.path.clone(), format!("the frontmatter is not YAML: {why}"))),
                _ => report.other_pages += 1,
            }
        }
    }
    let mut capture_files: Vec<&Unreadable> = Vec::new();
    let mut event_files: Vec<&Unreadable> = Vec::new();
    let mut project_files: Vec<&Unreadable> = Vec::new();
    for file in &org.unreadable {
        match file.area {
            Area::Projects => project_files.push(file),
            Area::Timer => {
                report.read(Kind::TimerSession);
                report.skip(Kind::TimerSession, &file.path, "timer.sqlite", Reason::Unreadable(file.why.clone()));
            }
            Area::Vault if captures::is_capture_path(&file.path) => capture_files.push(file),
            Area::Vault if events::is_event_path(&file.path) => event_files.push(file),
            Area::Vault => report.unread_pages.push((file.path.clone(), file.why.clone())),
        }
    }

    let projects = projects::plan(&tier, &legacy, &project_files, &clock, &mut report);
    let todos = todos::plan(tasks, &projects.index, &clock, &mut report);
    let captures = captures::plan(
        &capture_pages,
        &capture_files,
        &Becomes {
            todos_by_path: &todos.by_path,
            projects: &projects.index,
        },
        &clock,
        &mut report,
    );
    let events = events::plan(&event_pages, &event_files, &clock, &mut report);
    let timers = timers::plan(
        &org.sessions,
        &todos.rows,
        &Targets {
            todos_by_path: &todos.by_path,
            todo_projects: &todos.projects,
            projects: &projects.index,
        },
        options.now,
        &mut report,
    );

    Plan {
        projects: projects.items,
        todos: todos.items,
        captures,
        events,
        timers,
        report,
    }
}
