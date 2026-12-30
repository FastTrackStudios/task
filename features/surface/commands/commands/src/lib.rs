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

mod events;
pub mod mcp;
mod projects;
mod timers;
mod todos;
pub mod words;

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use capture::{Capture, CaptureAction, CaptureError, CaptureId, Captures, CapturesRef, Response, Source, Status as CaptureStatus};
use event::{Event, EventError, Events, EventsRef, Scope, Window};
use people::Creator;
use process::{Card, Outcome, ProcessError, Sink, Write, WriteError, carry_out, plan};
use project::{ProjectError, Projects, ProjectsRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, DateTime, Duration, Instant, Interval, Offset, TimeOfDay, Zone, Zones};
use timer::{EntryId, For, TimerAction, TimerError, Timers, TimersRef};
use todo::{Todo, TodoAction, TodoError, TodoId, Todos, TodosRef};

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
    /// The to-dos: the open ones, or every one with `all`; narrowed to a
    /// project, a status, a tag, a context or what is due by a day. `total`
    /// in the answer is how many match, however few are given.
    Todos(TodoQuery),
    /// Add a to-do from words, read the way quick-add reads them: `Call Sam
    /// tomorrow !high #phone @office +Album`.
    AddTodo { words: String },
    /// Complete a to-do (a repeating one moves on to its next date).
    Complete { id: String },
    /// Change a to-do: its title, notes, due and scheduled day, project,
    /// tags, contexts, parent, repeat, estimate, priority, who it waits on
    /// since when, or its status. Only what is given changes.
    EditTodo(Box<TodoEdit>),
    /// Today: what to do, what is late, who is waited on, what is running,
    /// and today's events.
    Today,
    /// Add an event. `start` and `end` are times (`2026-12-14T19:00:00Z`, or
    /// `friday 19:00` where the person is), or two days for an all-day one.
    AddEvent(NewEvent),
    /// The events from one day to another, inclusive. A meeting of a series
    /// has the id `series@2026-12-14`, which the other event tools take.
    Events { from: Date, to: Date },
    /// Change an event: its title, place, notes, time or repeat. Of a series,
    /// one meeting (`this`), that one and the rest (`this_and_following`) or
    /// `all` of them. Only what is given changes.
    EditEvent(EventEdit),
    /// Leave one meeting of a repeating event out, by its id
    /// (`series@2026-12-14`) or the series' id and the date.
    SkipEvent {
        id: String,
        #[serde(default)]
        date: Option<String>,
    },
    /// Put a meeting that was left out back (say its date), or bring back an
    /// event that is hidden because an outside calendar removed it.
    RestoreEvent {
        id: String,
        #[serde(default)]
        date: Option<String>,
    },
    /// The events hidden because an outside calendar removed them, the last
    /// to go first. `restore_event` brings one back.
    HiddenEvents,
    /// The events an outside system knows by a reference
    /// (`pco:plan_time:123`), as given when they were added; hidden ones too.
    /// None: it isn't here yet.
    FindEvent { reference: String },
    /// Start the timer (stopping what ran before), on a to-do if one is named.
    StartTimer {
        description: String,
        #[serde(default)]
        todo: Option<String>,
    },
    /// Stop the timer.
    StopTimer,
    /// The timer's entries, the latest first: 20 of them unless `limit` says
    /// otherwise, narrowed to a range of days, a project or a to-do. `total`
    /// and `total_seconds` count every one that matches.
    Timers(TimerQuery),
    /// Put a timer entry right: its words, its start, its end, or what it was
    /// for. Only what is given changes.
    EditEntry(EntryEdit),
    /// Time tracked from one day to another, inclusive: by day, by project
    /// and by the people the projects are for.
    Report { from: Date, to: Date },
    /// The projects in hand (active or on hold), or every one with `all`:
    /// where the work stands, when it began, when it should be done.
    Projects {
        #[serde(default)]
        all: bool,
    },
    /// Rename a project, say where its work stands (`active`, `on_hold`,
    /// `done`, `cancelled`, `stale`), or set its start or target day.
    EditProject(ProjectEdit),
}

/// Which to-dos to list. Every part narrows the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TodoQuery {
    /// Finished ones too.
    #[serde(default)]
    pub all: bool,
    /// Only those in this project: its name or id.
    #[serde(default)]
    pub project: Option<String>,
    /// Only those that are `open`, `waiting`, `done` or `cancelled`.
    #[serde(default)]
    pub status: Option<String>,
    /// Only those with this tag.
    #[serde(default)]
    pub tag: Option<String>,
    /// Only those in this context (`@phone`).
    #[serde(default)]
    pub context: Option<String>,
    /// Only those due or scheduled on this day or before: `2026-12-14`,
    /// `tomorrow`, `friday`.
    #[serde(default)]
    pub due_by: Option<String>,
    /// At most this many, the oldest first.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Leave this many out first, to page through them.
    #[serde(default)]
    pub skip: Option<usize>,
}

/// What to change about a to-do. What is left out stays as it is; `none`
/// takes away a date, a project, a parent, a repeat, an estimate or a wait.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TodoEdit {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// The deadline: `2026-12-24`, `tomorrow`, `friday`, `next friday`, or
    /// `none`.
    #[serde(default)]
    pub due: Option<String>,
    /// The day it is planned for, read as `due` is.
    #[serde(default)]
    pub scheduled: Option<String>,
    /// The project's name or id, or `none`.
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    /// Where or with what it is done: `@phone`.
    #[serde(default)]
    pub add_contexts: Vec<String>,
    #[serde(default)]
    pub remove_contexts: Vec<String>,
    /// The id of the to-do it is a part of, or `none`.
    #[serde(default)]
    pub parent: Option<String>,
    /// `every monday`, `every 2 weeks`, `daily`, an RRULE, or `none` to stop.
    #[serde(default)]
    pub repeat: Option<String>,
    /// Who it waits on, or `none` when they answered.
    #[serde(default)]
    pub waiting_on: Option<String>,
    /// The day they were asked: `2026-12-04`, `yesterday`, `last friday`.
    /// Today unless said.
    #[serde(default)]
    pub asked_on: Option<String>,
    /// How long it should take: `30m`, `1h30m`, or `none`.
    #[serde(default)]
    pub estimate: Option<String>,
    /// `none`, `low`, `normal`, `high` or `critical`.
    #[serde(default)]
    pub priority: Option<String>,
    /// `open`, `done` or `cancelled`.
    #[serde(default)]
    pub status: Option<String>,
}

/// An event to add.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct NewEvent {
    pub title: String,
    /// `2026-12-14T19:00:00Z`, `2026-12-14 19:00` or `friday 19:00` where the
    /// person is, or a day alone.
    pub start: String,
    /// Read as `start` is; a clock alone (`21:00`) is on the day it starts.
    pub end: String,
    #[serde(default)]
    pub place: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// `every sunday`, `every 2 weeks`, or an RRULE.
    #[serde(default)]
    pub repeat: Option<String>,
    /// What an outside system calls it (`pco:plan_time:123`), so
    /// `find_event` finds it again and it is never added twice.
    #[serde(default)]
    pub reference: Option<String>,
}

/// What to change about an event. What is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct EventEdit {
    /// The event's id, or one meeting's (`series@2026-12-14`).
    pub id: String,
    /// Which meeting of the series, when the id doesn't say.
    #[serde(default)]
    pub date: Option<String>,
    /// Which meetings change: `this` when one is named, else `all`.
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub title: Option<String>,
    /// Empty takes it away.
    #[serde(default)]
    pub place: Option<String>,
    /// Empty takes them away.
    #[serde(default)]
    pub notes: Option<String>,
    /// When it starts now: a time, a day alone (it keeps its hour) or a clock
    /// alone (it keeps its day). It lasts as long as it did.
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    /// `every sunday`, `every 2 weeks`, an RRULE, or `none` to stop.
    #[serde(default)]
    pub repeat: Option<String>,
}

/// Which timer entries to list. Every part narrows the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct TimerQuery {
    /// At most this many, the latest first.
    #[serde(default)]
    pub limit: Option<usize>,
    /// From this day: `2026-11-01`, `yesterday`, `last monday`.
    #[serde(default)]
    pub from: Option<String>,
    /// To this day, in it. Today unless said.
    #[serde(default)]
    pub to: Option<String>,
    /// Only time on this project (its name or id) or on a to-do in it.
    #[serde(default)]
    pub project: Option<String>,
    /// Only time on this to-do, by its id.
    #[serde(default)]
    pub todo: Option<String>,
}

/// What to put right about a timer entry. What is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct EntryEdit {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `17:30` on the day it started, `yesterday 17:30`, or
    /// `2026-12-14T17:30:00Z`.
    #[serde(default)]
    pub start: Option<String>,
    /// Read as `start` is.
    #[serde(default)]
    pub end: Option<String>,
    /// The to-do it was for, by its id, or `none`.
    #[serde(default)]
    pub todo: Option<String>,
    /// The project it was for, by name or id, or `none`.
    #[serde(default)]
    pub project: Option<String>,
}

/// What to change about a project. What is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ProjectEdit {
    /// Which project: its name or id.
    pub project: String,
    /// Its new name.
    #[serde(default)]
    pub name: Option<String>,
    /// `active`, `on_hold`, `done`, `cancelled` or `stale`.
    #[serde(default)]
    pub state: Option<String>,
    /// The day work began, or `none`.
    #[serde(default)]
    pub start: Option<String>,
    /// The day it should be done, or `none`.
    #[serde(default)]
    pub target: Option<String>,
}

impl Command {
    /// Whether it changes nothing.
    pub fn reads(&self) -> bool {
        matches!(
            self,
            Command::Inbox
                | Command::Todos(_)
                | Command::Today
                | Command::Events { .. }
                | Command::HiddenEvents
                | Command::FindEvent { .. }
                | Command::Timers(_)
                | Command::Report { .. }
                | Command::Projects { .. }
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
        /// How many match, however few of them are given.
        total: usize,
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
        /// How many match, however few of them are given.
        total: usize,
        /// How long those that match are together.
        total_seconds: i64,
    },
    Report {
        total_seconds: i64,
        by_day: Vec<(String, i64)>,
        by_project: Vec<(Option<String>, i64)>,
        /// For each person a project is for or with, all the time spent on it.
        by_person: Vec<(String, i64)>,
    },
    Projects {
        projects: Vec<ProjectRow>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled: Option<String>,
    /// The project's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// With the `@`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<String>,
    /// The id of the to-do it is a part of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Its repeat, as an RRULE.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventRow {
    pub id: String,
    pub title: String,
    /// A time, or a day for an all-day event.
    pub start: String,
    /// A time, or the last day of an all-day event that lasts several.
    pub end: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The series it is a meeting of, and that meeting's date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// A series' repeat, as an RRULE, and the dates left out of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// What an outside system calls it: `pco:plan_time:123`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// When it was hidden, because an outside calendar removed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntryRow {
    pub id: String,
    pub description: String,
    pub start: String,
    /// `None` while it runs.
    pub end: Option<String>,
    pub seconds: i64,
    /// What it was for: `todo:<id>`, `event:<id>` or `project:<id>`.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// The name of the project it counts towards, in a list of entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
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
    Project(#[from] ProjectError),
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

/// Do `command` with `services`, for a person at a terminal
/// ([`execute_from`] is for any other surface).
///
/// # Errors
///
/// A [`Failure`] naming what refused it.
pub fn execute(services: &Services, env: &Env, command: Command) -> Result<Reply, Failure> {
    execute_from(services, env, Source::Cli, command)
}

/// The one place every command goes: do `command`, asked for through
/// `source`, which a capture keeps.
///
/// # Errors
///
/// A [`Failure`] naming what refused it.
pub fn execute_from(services: &Services, env: &Env, source: Source, command: Command) -> Result<Reply, Failure> {
    match command {
        Command::Capture { words } => {
            let id = fresh("c", env);
            let capture = Capture::new(&id, &words, source, env.now, env.creator.clone());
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
        Command::Todos(query) => todos::query(services, env, &query).map(|reply| with_project_names(services, reply)),
        Command::EditTodo(edit) => todos::edit(services, env, &edit),
        Command::AddTodo { words } => {
            let id = fresh("t", env);
            let todo = draft(services, env, &id, &words, env.now);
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
        Command::Today => Ok(with_project_names(services, today(services, env))),
        Command::AddEvent(new) => events::add(services, env, &new),
        Command::EditEvent(edit) => events::edit(services, env, &edit),
        Command::SkipEvent { id, date } => events::skip(services, env, &id, date.as_deref()),
        Command::RestoreEvent { id, date } => events::restore(services, env, &id, date.as_deref()),
        Command::HiddenEvents => Ok(events::hidden(services)),
        Command::FindEvent { reference } => events::find(services, &reference),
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
            services.timers.execute(TimerAction::Stop {
                at: env.now,
                id: None,
                on: None,
            })?;
            Ok(Reply::Done { id: None })
        }
        Command::Timers(query) => timers::query(services, env, &query),
        Command::EditEntry(edit) => timers::edit(services, env, &edit),
        Command::Projects { all } => Ok(projects::list(services, all)),
        Command::EditProject(edit) => projects::edit(services, env, &edit),
        Command::Report { from, to } => report(services, env, from, to),
    }
}

fn process(services: &Services, env: &Env, id: &str, decision: Decision) -> Result<Reply, Failure> {
    let capture = services.captures.get(CaptureId(id.to_string())).ok_or_else(|| Failure::NotFound {
        what: "capture",
        id: id.to_string(),
    })?;
    let outcome = match decision {
        // `tomorrow` is the day after it was captured, whenever it is processed.
        Decision::Task => {
            // As the card does: the first line is the to-do, the rest its notes.
            let first = capture.words.trim().lines().next().unwrap_or_default();
            let mut todo = draft(services, env, &fresh("t", env), first, capture.created);
            todo.notes = capture.beyond_first_line().into();
            Outcome::Task { todo }
        }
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

/// The to-do `words` describe, said at `said`, in the project they name when
/// one is known.
fn draft(services: &Services, env: &Env, id: &str, words: &str, said: Instant) -> Todo {
    let known = projects::open_names(services);
    let said = env
        .zoned(&env.zone, said)
        .map_or_else(|| DateTime::new(words::day_of(env, said), TimeOfDay::MIDNIGHT), |said| said.local());
    let draft = capture_parser::parse_known(words, said, &known);
    let mut todo = draft.todo(id, env.now, env.creator.clone(), &known);
    draft.place(&mut todo, words, said.date, &env.zone, env);
    todo
}

/// `reply` with each to-do's project called what a person calls it.
fn with_project_names(services: &Services, mut reply: Reply) -> Reply {
    let portfolio = services.projects.portfolio();
    let name = |rows: &mut Vec<TodoRow>| {
        for project in rows.iter_mut().filter_map(|row| row.project.as_mut()) {
            *project = projects::name_of(&portfolio, project);
        }
    };
    match &mut reply {
        Reply::Todos { todos, .. } => name(todos),
        Reply::Today { todos, waiting, .. } => {
            name(todos);
            name(waiting);
        }
        _ => {}
    }
    reply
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
    let directory = timers::directory(services);
    // Finished projects keep their names here: the time was spent on them.
    let portfolio = services.projects.portfolio();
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
            .map(|(project, time)| (project.map(|id| projects::name_of(&portfolio, id)), time.as_seconds()))
            .collect(),
        by_person: report
            .people_ranked()
            .into_iter()
            .map(|(person, time)| (person.to_string(), time.as_seconds()))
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

/// A to-do as a row, its project by its id.
fn todo_row(todo: &Todo) -> TodoRow {
    let waiting = todo.waiting.as_ref();
    TodoRow {
        id: todo.id.0.clone(),
        title: todo.title.clone(),
        status: todo.status.as_str().to_string(),
        priority: format!("{:?}", todo.priority).to_lowercase(),
        due: todo.due.map(|due| due.to_string()),
        scheduled: todo.scheduled.map(|day| day.to_string()),
        project: todo.project.as_ref().map(|project| project.0.clone()),
        tags: todo.tags.iter().cloned().collect(),
        contexts: todo
            .contexts
            .iter()
            .map(|context| format!("@{}", context.trim_start_matches('@')))
            .collect(),
        parent: todo.parent.as_ref().map(|parent| parent.0.clone()),
        repeat: todo.repeat.as_ref().map(|repeat| repeat.rule_text().to_string()),
        waiting_on: waiting.map(|waiting| waiting.person.name().to_string()),
        asked_on: waiting.map(|waiting| waiting.asked_on.to_string()),
        estimate: todo.estimate.map(|estimate| estimate.to_string()),
        notes: todo.notes.clone(),
    }
}

fn event_row(event: &Event) -> EventRow {
    let (start, end) = match &event.when {
        time::When::Timed { start, end } => (start.instant.to_string(), Some(end.instant.to_string())),
        time::When::AllDay { first, days } => {
            let last = first.plus_days(i64::from(*days) - 1).filter(|last| last > first);
            (first.to_string(), last.map(|last| last.to_string()))
        }
    };
    EventRow {
        id: event.id.0.clone(),
        title: event.title.clone(),
        start,
        end,
        place: event.place.clone(),
        notes: event.notes.clone(),
        series: event.of.as_ref().map(|of| of.series.0.clone()),
        date: event.of.as_ref().map(|of| of.occurrence.to_string()),
        repeat: event.recurrence.as_ref().map(|recurrence| recurrence.raw().to_string()),
        skipped: event.except.iter().map(ToString::to_string).collect(),
        reference: event
            .outside
            .as_ref()
            .map(|outside| format!("{}:{}", outside.integration, outside.uid)),
        hidden: event.tombstone.map(|at| at.to_string()),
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
        on: Some(String::from(entry.on.clone())).filter(|on| !on.is_empty()),
        project: None,
    }
}

#[cfg(test)]
mod tests;
