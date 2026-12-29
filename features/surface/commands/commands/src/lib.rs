//! Task's commands, as one action.
//!
//! Every command a person types, and every tool an assistant calls over MCP,
//! is one [`Command`] value sent to [`execute`], which answers one [`Reply`]
//! or one [`Failure`]. The terminal (`task-cli`) turns arguments into a
//! `Command` and a `Reply` into words; MCP, over stdio (`task mcp`) or HTTP
//! (the always-on peer's `/mcp`), turns a tool call into the same `Command`
//! ([`mcp`]). Nothing else decides what a command does, so they cannot
//! disagree.
//!
//! Commands read and write through [`Services`]: the five services of the
//! assembly that built them, so they see the same documents the apps do, live.

pub mod mcp;

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use capture::{Capture, CaptureAction, CaptureError, CaptureId, Captures, CapturesRef, Response, Source, Status as CaptureStatus};
use event::{Event, EventAction, EventError, Events, EventsRef, Window};
use people::Creator;
use process::{Card, Outcome, ProcessError, Sink, Write, WriteError, carry_out, plan};
use project::{ProjectId, Projects, ProjectsRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Instant, Interval, Offset, Zone, Zones};
use timer::{EntryId, For, TimerAction, TimerError, Timers, TimersRef};
use todo::{Status as TodoStatus, Todo, TodoAction, TodoError, TodoId, Todos, TodosRef};

/// The five services commands read and write: captures, to-dos, events,
/// projects and timers. Cheap to clone: every clone is the same services.
#[derive(Clone)]
pub struct Services {
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub projects: ProjectsRef,
    pub timers: TimersRef,
}

/// Where a processed capture's writes go: each to the service it is for,
/// through that service's one `execute`.
impl Sink for Services {
    fn write(&mut self, write: &Write) -> Result<(), WriteError> {
        match write {
            Write::Capture { action } => self.captures.execute(action.clone())?,
            Write::Todo { action } => self.todos.execute(action.clone())?,
            Write::Event { action } => self.events.execute(action.clone())?,
            Write::Project { by, action } => self.projects.execute(*by, action.clone())?,
            Write::Timer { action } => self.timers.execute(action.clone())?,
        }
        Ok(())
    }
}

/// What a person can ask `task` to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    /// Put words in the inbox, as they are: a thought to decide about later.
    Capture { words: String },
    /// The captures waiting to be processed.
    Inbox,
    /// Decide what a capture is: a to-do (read from its words), already
    /// done, later, kept (a suggestion), or deleted.
    Process { id: String, decision: Decision },
    /// The to-dos: the open ones, or every one with `all`.
    Todos {
        #[serde(default)]
        all: bool,
    },
    /// Add a to-do from words, read the way quick-add reads them: `Call Sam
    /// tomorrow !high #phone @office +Album`.
    AddTodo { words: String },
    /// Complete a to-do (a repeating one moves on to its next date).
    Complete { id: String },
    /// Today: what to do, what is late, who is waited on, what is running,
    /// and today's events.
    Today,
    /// Add an event. `start` and `end` are RFC 3339 (`2026-12-14T19:00:00Z`).
    AddEvent { title: String, start: String, end: String },
    /// The events from one day to another, inclusive.
    Events { from: Date, to: Date },
    /// Start the timer (stopping what ran before), on a to-do if one is named.
    StartTimer {
        description: String,
        #[serde(default)]
        todo: Option<String>,
    },
    /// Stop the timer.
    StopTimer,
    /// The timer's entries, the latest first.
    Timers {
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Time tracked from one day to another, inclusive: by day and by project.
    Report { from: Date, to: Date },
}

impl Command {
    /// Whether it changes nothing.
    pub fn reads(&self) -> bool {
        matches!(
            self,
            Command::Inbox
                | Command::Todos { .. }
                | Command::Today
                | Command::Events { .. }
                | Command::Timers { .. }
                | Command::Report { .. }
        )
    }
}

/// What a capture is decided to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// A to-do, read from the capture's words.
    Task,
    /// Already handled.
    Done,
    /// Soon (it comes back sooner).
    Soon,
    /// Maybe.
    Maybe,
    /// Someday (it comes back much later).
    Someday,
    /// A suggestion kept in the inbox.
    Keep,
    /// Removed.
    Delete,
}

/// When, where and who: what a command needs from the world, given by the
/// caller so a test can say what time it is.
#[derive(Clone)]
pub struct Env {
    pub now: Instant,
    /// The zone days are read in, by its name (`America/New_York`): what an
    /// event added here is stored in.
    pub zone: Zone,
    /// What a zone's clock says on any day: today's offset is not the one a
    /// report of last month, or a meeting since October, needs.
    pub zones: Arc<dyn Zones + Send + Sync>,
    pub creator: Creator,
}

impl Zones for Env {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        self.zones.offset_at(zone, at)
    }
}

impl Env {
    /// The day it is, where `zone` is.
    pub fn today(&self) -> Date {
        self.zoned(&self.zone, self.now).map_or_else(
            || Date::from_days(self.now.0.div_euclid(86_400)).expect("a date"),
            |zoned| zoned.date(),
        )
    }
}

/// What a command answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    /// It was done; `id` is what it made, if it made something.
    Done {
        #[serde(default)]
        id: Option<String>,
    },
    Inbox {
        captures: Vec<CaptureRow>,
    },
    Todos {
        todos: Vec<TodoRow>,
    },
    Today {
        inbox: usize,
        overdue: usize,
        todos: Vec<TodoRow>,
        waiting: Vec<TodoRow>,
        running: Option<EntryRow>,
        events: Vec<EventRow>,
    },
    Events {
        events: Vec<EventRow>,
    },
    Timers {
        running: Option<EntryRow>,
        entries: Vec<EntryRow>,
    },
    Report {
        total_seconds: i64,
        by_day: Vec<(String, i64)>,
        by_project: Vec<(Option<String>, i64)>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaptureRow {
    pub id: String,
    pub words: String,
    pub status: String,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TodoRow {
    pub id: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub due: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventRow {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntryRow {
    pub id: String,
    pub description: String,
    pub start: String,
    /// `None` while it runs.
    pub end: Option<String>,
    pub seconds: i64,
}

/// Why a command did not happen.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize)]
pub enum Failure {
    /// The command's own words are wrong.
    #[error("{0}")]
    Input(String),
    #[error("there is no {what} {id}")]
    NotFound { what: &'static str, id: String },
    #[error(transparent)]
    Capture(#[from] CaptureError),
    #[error(transparent)]
    Todo(#[from] TodoError),
    #[error(transparent)]
    Event(#[from] EventError),
    #[error(transparent)]
    Timer(#[from] TimerError),
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error(transparent)]
    Write(#[from] process::Failed),
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A new id: the time it was made and a count, so two made in one moment
/// (or on two devices) are never the same.
fn fresh(prefix: &str, env: &Env) -> String {
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!("{prefix}-{}-{nanos:x}-{count:x}-{:x}", env.now.0, std::process::id())
}

/// The one place every command goes: do `command` with `services`.
///
/// # Errors
///
/// A [`Failure`] naming what refused it.
pub fn execute(services: &Services, env: &Env, command: Command) -> Result<Reply, Failure> {
    match command {
        Command::Capture { words } => {
            let id = fresh("c", env);
            let capture = Capture::new(&id, &words, Source::Cli, env.now, env.creator.clone());
            services.captures.execute(CaptureAction::Add { capture })?;
            Ok(Reply::Done { id: Some(id) })
        }
        Command::Inbox => {
            let captures = services.captures.list();
            let rows = captures
                .iter()
                .filter(|capture| capture.status == CaptureStatus::Open)
                .map(|capture| CaptureRow {
                    id: capture.id.0.clone(),
                    words: capture.words.clone(),
                    status: format!("{:?}", capture.status).to_lowercase(),
                    created: capture.created.to_string(),
                })
                .collect();
            Ok(Reply::Inbox { captures: rows })
        }
        Command::Process { id, decision } => process(services, env, &id, decision),
        Command::Todos { all } => {
            let list = services.todos.list();
            let todos = list.iter().filter(|todo| all || !todo.status.is_terminal()).map(todo_row).collect();
            Ok(Reply::Todos { todos })
        }
        Command::AddTodo { words } => {
            let id = fresh("t", env);
            let todo = draft(services, env, &id, &words);
            services.todos.execute(TodoAction::Add { todo })?;
            Ok(Reply::Done { id: Some(id) })
        }
        Command::Complete { id } => {
            let id = TodoId(id);
            if services.todos.get(id.clone()).is_none() {
                return Err(Failure::NotFound { what: "to-do", id: id.0 });
            }
            services.todos.execute(TodoAction::Complete {
                id: id.clone(),
                on: env.today(),
            })?;
            Ok(Reply::Done { id: Some(id.0) })
        }
        Command::Today => Ok(today(services, env)),
        Command::AddEvent { title, start, end } => {
            let when = when(env, &start, &end)?;
            let id = fresh("ev", env);
            services.events.execute(EventAction::Add {
                event: Event::new(&id, &title, when),
            })?;
            Ok(Reply::Done { id: Some(id) })
        }
        Command::Events { from, to } => {
            let window = days(env, from, to)?;
            let events = services.events.range(window).iter().map(|shown| event_row(&shown.event)).collect();
            Ok(Reply::Events { events })
        }
        Command::StartTimer { description, todo } => {
            let on = match todo {
                Some(id) if services.todos.get(TodoId(id.clone())).is_none() => {
                    return Err(Failure::NotFound { what: "to-do", id });
                }
                Some(id) => For::Todo(id),
                None => For::None,
            };
            let id = fresh("e", env);
            services.timers.execute(TimerAction::Switch {
                id: EntryId(id.clone()),
                at: env.now,
                description,
                on,
            })?;
            Ok(Reply::Done { id: Some(id) })
        }
        Command::StopTimer => {
            services.timers.execute(TimerAction::Stop { at: env.now })?;
            Ok(Reply::Done { id: None })
        }
        Command::Timers { limit } => {
            let log = services.timers.log().settled();
            let mut entries: Vec<_> = log.iter().collect();
            entries.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| b.id.cmp(&a.id)));
            let rows = entries
                .into_iter()
                .take(limit.unwrap_or(20))
                .map(|entry| entry_row(entry, env.now))
                .collect();
            Ok(Reply::Timers {
                running: log.running().map(|entry| entry_row(&entry, env.now)),
                entries: rows,
            })
        }
        Command::Report { from, to } => report(services, env, from, to),
    }
}

fn process(services: &Services, env: &Env, id: &str, decision: Decision) -> Result<Reply, Failure> {
    let capture = services.captures.get(CaptureId(id.to_string())).ok_or_else(|| Failure::NotFound {
        what: "capture",
        id: id.to_string(),
    })?;
    let outcome = match decision {
        Decision::Task => Outcome::Task {
            todo: draft(services, env, &fresh("t", env), &capture.words),
        },
        Decision::Done => Outcome::Done,
        Decision::Soon => Outcome::Later { response: Response::Hard },
        Decision::Maybe => Outcome::Later { response: Response::Good },
        Decision::Someday => Outcome::Later { response: Response::Easy },
        Decision::Keep => Outcome::Keep,
        Decision::Delete => Outcome::Delete,
    };
    let plan = plan(&Card { capture, stored: true }, &outcome, env.today())?;
    carry_out(&plan.writes, &mut services.clone())?;
    Ok(Reply::Done { id: None })
}

/// The to-do `words` describe, in the project they name when one is known.
fn draft(services: &Services, env: &Env, id: &str, words: &str) -> Todo {
    let known: Vec<(ProjectId, String)> = services
        .projects
        .portfolio()
        .current()
        .into_iter()
        .map(|project| (project.core.id.clone(), project.core.name.clone()))
        .collect();
    capture_parser::parse(words, env.today()).todo(id, env.now, env.creator.clone(), &known)
}

fn today(services: &Services, env: &Env) -> Reply {
    let todos = services.todos.list();
    let captures = services.captures.list();
    let timers = services.timers.log().settled();
    let calendar = services.events.calendar();
    let clock = today::Clock {
        today: env.today(),
        now: env.now,
        zone: env.zone.clone(),
        zones: env,
    };
    let shown = today::today(&todos, &captures, &timers, &calendar, &clock);
    Reply::Today {
        inbox: shown.badge,
        overdue: shown.overdue,
        todos: shown.queue.iter().map(|todo| todo_row(todo)).collect(),
        waiting: shown.waiting.iter().map(|(todo, _)| todo_row(todo)).collect(),
        running: shown.running.as_ref().map(|entry| entry_row(entry, env.now)),
        events: shown.events.iter().map(|shown| event_row(&shown.event)).collect(),
    }
}

fn report(services: &Services, env: &Env, from: Date, to: Date) -> Result<Reply, Failure> {
    let window = days(env, from, to)?;
    let interval = Interval::new(window.from, window.to).ok_or_else(|| Failure::Input("the range runs backwards".into()))?;
    let todos = services.todos.list();
    let names: Vec<(String, String)> = services
        .projects
        .portfolio()
        .current()
        .into_iter()
        .map(|project| (project.core.id.0.clone(), project.core.name.clone()))
        .collect();
    let mut directory = time_report::Directory::default();
    for todo in todos.iter() {
        if let Some(project) = &todo.project {
            directory.todo_project.insert(todo.id.0.clone(), project.0.clone());
        }
    }
    let log = services.timers.log().settled();
    let report = time_report::report(&log, interval, env.now, &env.zone, env, &directory);
    Ok(Reply::Report {
        total_seconds: report.total.as_seconds(),
        by_day: report
            .by_day
            .iter()
            .map(|(day, time)| (day.to_string(), time.as_seconds()))
            .collect(),
        by_project: report
            .projects_ranked()
            .into_iter()
            .map(|(project, time)| {
                let name = project.map(|id| {
                    names
                        .iter()
                        .find(|(known, _)| known == id)
                        .map_or_else(|| id.to_string(), |(_, name)| name.clone())
                });
                (name, time.as_seconds())
            })
            .collect(),
    })
}

/// From the start of `from`'s day to the end of `to`'s, in the zone.
fn days(env: &Env, from: Date, to: Date) -> Result<Window, Failure> {
    if to < from {
        return Err(Failure::Input("the range runs backwards".into()));
    }
    let first = today::day_window(from, &env.zone, env);
    let last = today::day_window(to, &env.zone, env);
    Ok(Window::new(first.from, last.to, env.zone.clone()))
}

fn when(env: &Env, start: &str, end: &str) -> Result<time::When, Failure> {
    let read = |text: &str| {
        Instant::parse_rfc3339(text).map_err(|why| Failure::Input(format!("{text:?} is not a time like 2026-12-14T19:00:00Z: {why}")))
    };
    let (start, end) = (read(start)?, read(end)?);
    if end < start {
        return Err(Failure::Input("the event ends before it starts".into()));
    }
    let zoned = |at: Instant| env.zoned(&env.zone, at).unwrap_or_else(|| time::Zoned::utc(at));
    Ok(time::When::Timed {
        start: zoned(start),
        end: zoned(end),
    })
}

fn todo_row(todo: &Todo) -> TodoRow {
    TodoRow {
        id: todo.id.0.clone(),
        title: todo.title.clone(),
        status: match todo.status {
            TodoStatus::Open => "open",
            TodoStatus::Waiting => "waiting",
            TodoStatus::Done => "done",
            TodoStatus::Cancelled => "cancelled",
        }
        .to_string(),
        priority: format!("{:?}", todo.priority).to_lowercase(),
        due: todo.due.map(|due| due.to_string()),
    }
}

fn event_row(event: &Event) -> EventRow {
    let (start, end) = match &event.when {
        time::When::Timed { start, end } => (start.instant.to_string(), Some(end.instant.to_string())),
        other => (format!("{other:?}"), None),
    };
    EventRow {
        id: event.id.0.clone(),
        title: event.title.clone(),
        start,
        end,
    }
}

fn entry_row(entry: &timer::Entry, now: Instant) -> EntryRow {
    let end = entry.end.unwrap_or(now);
    EntryRow {
        id: entry.id.0.clone(),
        description: entry.description.clone(),
        start: entry.start.to_string(),
        end: entry.end.map(|end| end.to_string()),
        seconds: Duration::seconds(end.0 - entry.start.0).clamped().as_seconds(),
    }
}

#[cfg(test)]
mod tests;
