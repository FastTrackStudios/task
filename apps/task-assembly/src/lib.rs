//! Task's services, built.
//!
//! [`Services`] holds the services (captures, to-dos, events, projects,
//! timers, reminders) a front end needs, and what other apps have scheduled
//! (Season's meals, read-only from `<org>/season:home`). Each is a Loro document implementation over a
//! [`DocumentSource`], wrapped in [`Traced`] here and nowhere else, so every
//! call has a span.
//!
//! - [`live`] connects to a Drive node and builds them over Drive: what an
//!   app or the CLI calls. Edits go out, other devices' edits arrive and
//!   fire each service's `changes()`.
//! - [`in_memory`] builds them over documents kept in memory: tests, and an
//!   offline demo.
//! - [`build`] builds them over any source, for a test with a fake node.
//!
//! Also here, for the always-on peer and the command line:
//!
//! - [`build_with_zones`]: the same, with a time zone database for the
//!   calendar ([`build`] knows UTC and fixed offsets).
//! - [`PersonZones`]: that database for one person, whose own zone is also the
//!   one called `local`: what [`live`] is handed, and a screen's clock or a
//!   command asks. [`computer_zone`] says which zone a computer is in.
//! - [`Live::source`]: the documents themselves, so another assembly can open
//!   `task:caldav` through the same connection.
//! - `From<&Services>` for `commands::Services`: what a command runs on.
//!
//! Two pieces of glue: [`Projects`'s source](ProjectDocumentSource), project
//! documents being `project:<id>` names of the same source; and the one place
//! that sees both the to-dos and the timer, where finishing a to-do stops the
//! clock on it (`finishing.rs`).

pub mod copies;
mod finishing;
#[cfg(feature = "import")]
pub mod import;
#[cfg(feature = "peer")]
pub mod peer;

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use app_items::AppItemsRef;
use architect::Traced;
use capture::CapturesRef;
use capture_document::CaptureDocument;
use document_items::{Document, DocumentSource, MemoryDocuments};
use drive_documents::{DriveDocuments, Named};
use event::EventsRef;
use event_document::EventDocument;
use process_sink::Stores;
use project::{ProjectId, ProjectsRef};
use project_document::{Handle, PREFIX, ProjectDocuments, ProjectSource, document_name, project_of};
use reminder::RemindersRef;
use reminder_document::ReminderDocument;
use season_items::Season;
use time::{FixedZones, Instant, Zones};
use timer::TimersRef;
use timer_document::TimerDocument;
use todo::TodosRef;
use todo_document::TodoDocument;

#[cfg(not(target_arch = "wasm32"))]
// layout:allow(re-export) an app may not depend on an implementation, and needs the person's zones to hand to live()
pub use zone_database::computer_zone;
// layout:allow(re-export) an app may not depend on an implementation, and needs the person's zones to hand to live()
pub use zone_database::{LOCAL, PersonZones};

use crate::finishing::StopsClock;

/// The services, and what other apps have scheduled. Cheap to clone: every
/// clone is the same services.
#[derive(Clone)]
pub struct Services {
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub projects: ProjectsRef,
    pub timers: TimersRef,
    /// What came due and what a person dismissed, on any device. A screen
    /// shows `reminder::standing` of it, which needs no peer to have written
    /// anything.
    pub reminders: RemindersRef,
    /// Other apps' items for the calendar (Season's meals), read-only.
    pub app_items: AppItemsRef,
}

impl Services {
    /// The services as the sink a processed capture's writes go to.
    pub fn stores(&self) -> Stores {
        Stores {
            captures: self.captures.clone(),
            todos: self.todos.clone(),
            events: self.events.clone(),
            projects: self.projects.clone(),
            timers: self.timers.clone(),
        }
    }
}

impl From<&Services> for commands::Services {
    fn from(services: &Services) -> commands::Services {
        commands::Services {
            captures: services.captures.clone(),
            todos: services.todos.clone(),
            events: services.events.clone(),
            projects: services.projects.clone(),
            timers: services.timers.clone(),
        }
    }
}

/// Build the services over `source`: the documents are opened by name
/// (`task:capture`, `task:todo`, `task:event`, `task:timer`, `task:reminder`)
/// and each project's as `project:<id>`.
pub fn build(source: Arc<dyn DocumentSource>) -> Services {
    build_with_zones(source, FixedZones)
}

/// [`build`], with `zones` saying what a wall-clock time means in a named
/// zone (`Europe/London`), so a weekly event keeps its hour across a change
/// of clocks. Without them only UTC and fixed offsets are known.
pub fn build_with_zones(source: Arc<dyn DocumentSource>, zones: impl Zones + Send + Sync + 'static) -> Services {
    build_with_clock(source, zones, this_moment)
}

/// [`build_with_zones`], with what says when a to-do was finished.
fn build_with_clock(source: Arc<dyn DocumentSource>, zones: impl Zones + Send + Sync + 'static, now: fn() -> Instant) -> Services {
    let timers: TimersRef = Arc::new(Traced(TimerDocument::new(source.open(timer_document::NAME))));
    Services {
        captures: Arc::new(Traced(CaptureDocument::new(source.open(capture_document::NAME)))),
        todos: Arc::new(Traced(StopsClock {
            todos: TodoDocument::new(source.open(todo_document::NAME)),
            timers: timers.clone(),
            now,
        })),
        events: Arc::new(Traced(EventDocument::with_zones(source.open(event_document::NAME), zones))),
        projects: Arc::new(Traced(ProjectDocuments::new(ProjectDocumentSource(source.clone())))),
        timers,
        reminders: Arc::new(Traced(ReminderDocument::new(source.open(reminder_document::NAME)))),
        app_items: Arc::new(Traced(Season::new(source.open(season_items::NAME)))),
    }
}

/// The time now, in a browser too (where the standard library has no clock).
fn this_moment() -> Instant {
    let seconds = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    Instant(i64::try_from(seconds).unwrap_or(i64::MAX))
}

/// The services over documents kept in memory.
pub fn in_memory() -> Services {
    build(Arc::new(MemoryDocuments::new()))
}

/// Keep this device's copies of the documents in `dir`: call it before the
/// first [`live`] (the client's folder is one for the whole process).
#[cfg(not(target_arch = "wasm32"))]
pub fn keep_copies_in(dir: &std::path::Path) {
    drive_documents::keep_copies_in(dir);
}

/// Where this device's copies are: a program keeps what it remembers about
/// them beside them.
#[cfg(not(target_arch = "wasm32"))]
pub fn copies_folder() -> Option<std::path::PathBuf> {
    drive_documents::copies_folder()
}

/// The node used when none is named: `DRIVE_NODE`, else this computer's own.
#[cfg(not(target_arch = "wasm32"))]
pub fn own_node() -> String {
    drive_documents::own_node()
}

/// Where the live services connect.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The org the documents belong to (`<org>/task:capture`).
    pub org: String,
    /// The Drive node's websocket (`ws://127.0.0.1:8096/sync`); `None` is
    /// `DRIVE_NODE`, else this computer's own node.
    pub node: Option<String>,
    /// An access token, when the node asks for one.
    pub token: Option<String>,
}

// layout:allow(re-export) an app may not depend on an implementation, and says whose copies to open
pub use drive_documents::{Account, Difference, Owner, Which, server_of};

/// The names Task's documents start with: a device's copies may hold other
/// apps' too.
const TASKS_OWN: [Named<'static>; 3] = [
    Named::Collections("task:"),
    Named::Single(PREFIX),
    Named::Collections(season_items::NAME),
];

/// The services over Drive, and what keeps them live.
#[derive(Clone)]
pub struct Live {
    pub services: Services,
    drive: DriveDocuments,
}

/// Connect to Drive and build the services over it. The node's events are
/// read on a thread of their own for as long as the process runs. Returns at
/// once, with this device's own copies; the node's changes arrive as they
/// come, offline too.
///
/// `zones` are the person's ([`PersonZones`]: the IANA database, compiled in,
/// on wasm too), so a weekly event keeps its wall time across a change of
/// clocks on every device, whichever app wrote it.
pub fn live(options: Options, zones: impl Zones + Send + Sync + 'static) -> Live {
    follow(DriveDocuments::connect(&options.org, options.node, options.token), zones)
}

/// [`live`], for `owner`: their copies are kept apart from anybody
/// else's on this device, and only their server and token are connected to.
pub fn live_for(options: Options, owner: Owner, zones: impl Zones + Send + Sync + 'static) -> Live {
    follow(DriveDocuments::connect_for(&options.org, options.node, options.token, owner), zones)
}

fn follow(drive: DriveDocuments, zones: impl Zones + Send + Sync + 'static) -> Live {
    drive.follow_events();
    let services = build_with_zones(Arc::new(drive.clone()), zones);
    Live { services, drive }
}

impl Live {
    /// The org's documents, by name, through this connection.
    pub fn source(&self) -> Arc<dyn DocumentSource> {
        Arc::new(self.drive.clone())
    }

    /// Whether the connection to the node is open now.
    pub fn online(&self) -> bool {
        self.drive.online()
    }

    /// Whether everything opened so far is read here and answered for by the
    /// node: what is missing then is really not there.
    pub fn synced(&self) -> bool {
        self.drive.synced()
    }

    /// Why nothing is sent or taken in, for the person ([`live_for`]).
    pub fn held_back(&self) -> Option<String> {
        self.drive.held_back()
    }

    /// Why what changes here is not kept on this device: to be said where
    /// nobody misses it, for it is gone when the app closes.
    pub fn not_kept(&self) -> Option<String> {
        self.drive.not_kept()
    }

    /// Be done with this connection: what changed is kept here, and nothing
    /// more is sent. For when another takes its place.
    pub fn retire(&self) {
        self.drive.retire();
    }

    /// What the copies of `from` on this device (`None`: the one set from
    /// before they were kept apart) have, in this org, that is not here.
    ///
    /// # Errors
    ///
    /// When it can't be said now.
    pub async fn compare_earlier(&self, from: Option<&Owner>) -> Result<Difference, String> {
        self.drive.compare(from, &TASKS_OWN).await
    }

    /// Add the copies of `from` to the ones here, and send them. They stay
    /// where they are, too.
    ///
    /// # Errors
    ///
    /// When some could not be added: try again.
    pub async fn add_earlier(&self, from: Option<&Owner>, which: Which) -> Result<(), String> {
        self.drive.take_in(from, &TASKS_OWN, which).await
    }

    /// Use this access token from the next handshake on: call it each time
    /// the sign-in's token is refreshed. What was edited meanwhile is kept
    /// and sent.
    pub fn set_token(&self, token: Option<String>) {
        self.drive.set_token(token);
    }

    /// Wait for this device's copies to be read, and for the node to have
    /// said which documents there are and answered for each: before reading,
    /// in a program that runs once.
    /// `false` if `timeout` passed first (offline).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_synced(&self, timeout: Duration) -> bool {
        self.drive.wait_synced(timeout)
    }

    /// Wait for the node to have every change made here: before exiting.
    /// `false` if `timeout` passed first (offline: it is sent on the next
    /// connection, and kept on this device until then).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn flush(&self, timeout: Duration) -> bool {
        self.drive.flush(timeout)
    }
}

/// Project documents are the source's `project:<id>` documents.
struct ProjectDocumentSource(Arc<dyn DocumentSource>);

impl ProjectSource for ProjectDocumentSource {
    fn ids(&self) -> Vec<ProjectId> {
        self.0.names(PREFIX).iter().filter_map(|name| project_of(name)).collect()
    }

    fn open(&self, id: &ProjectId) -> Handle {
        let document: Document = self.0.open(&document_name(id));
        Handle::new(document.doc.clone(), Arc::new(move || document.commit()))
    }

    fn watch(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        self.0.watch_names(PREFIX, changed);
    }
}

#[cfg(test)]
mod tests;
