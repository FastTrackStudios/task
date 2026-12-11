//! Task's services, built.
//!
//! [`Services`] holds the five services (captures, to-dos, events, projects,
//! timers) a front end needs, and what other apps have scheduled (Season's
//! meals, read-only from `<org>/season:home`). Each is a Loro document implementation over a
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
//! The one piece of glue is [`Projects`'s source](ProjectDocumentSource):
//! project documents are `project:<id>` names of the same source.

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use app_items::AppItemsRef;
use architect::Traced;
use capture::CapturesRef;
use capture_document::CaptureDocument;
use document_items::{Document, DocumentSource, MemoryDocuments};
use drive_documents::DriveDocuments;
use event::EventsRef;
use event_document::EventDocument;
use process_sink::Stores;
use project::{ProjectId, ProjectsRef};
use project_document::{Handle, PREFIX, ProjectDocuments, ProjectSource, document_name, project_of};
use season_items::Season;
use timer::TimersRef;
use timer_document::TimerDocument;
use todo::TodosRef;
use todo_document::TodoDocument;

/// The five services, and what other apps have scheduled. Cheap to clone:
/// every clone is the same services.
#[derive(Clone)]
pub struct Services {
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub projects: ProjectsRef,
    pub timers: TimersRef,
    /// Other apps' items for the calendar (Season's meals), read-only.
    pub app_items: AppItemsRef,
}

impl Services {
    /// The five as the sink a processed capture's writes go to.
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

/// Build the services over `source`: the documents are opened by name
/// (`task:capture`, `task:todo`, `task:event`, `task:timer`) and each
/// project's as `project:<id>`.
pub fn build(source: Arc<dyn DocumentSource>) -> Services {
    Services {
        captures: Arc::new(Traced(CaptureDocument::new(source.open(capture_document::NAME)))),
        todos: Arc::new(Traced(TodoDocument::new(source.open(todo_document::NAME)))),
        events: Arc::new(Traced(EventDocument::new(source.open(event_document::NAME)))),
        projects: Arc::new(Traced(ProjectDocuments::new(ProjectDocumentSource(source.clone())))),
        timers: Arc::new(Traced(TimerDocument::new(source.open(timer_document::NAME)))),
        app_items: Arc::new(Traced(Season::new(source.open(season_items::NAME)))),
    }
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
pub fn live(options: Options) -> Live {
    let drive = DriveDocuments::connect(&options.org, options.node, options.token);
    drive.follow_events();
    let services = build(Arc::new(drive.clone()));
    Live { services, drive }
}

impl Live {
    /// Whether the connection to the node is open now.
    pub fn online(&self) -> bool {
        self.drive.online()
    }

    /// Use this access token from the next handshake on: call it each time
    /// the sign-in's token is refreshed. What was edited meanwhile is kept
    /// and sent.
    pub fn set_token(&self, token: Option<String>) {
        self.drive.set_token(token);
    }

    /// Wait for this device's copies to be read and the node to have
    /// answered for each: before reading, in a program that runs once.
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
