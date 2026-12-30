//! What a CalDAV server offers one account, as Task sees it: calendars, the
//! changes in one of them, and resources written back with the version they
//! are expected to be at. Everything is Task's [`Event`]s: how they are
//! written on the wire (iCalendar, XML, HTTP) is the implementation's.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use event::Event;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A calendar the server has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemoteCalendar {
    /// Its collection path.
    pub href: String,
    pub name: String,
    pub color: Option<String>,
    /// Its version now, if the server keeps one (`getctag`).
    pub ctag: Option<String>,
    /// Where its changes stand now, if the server can list them (RFC 6578).
    pub sync_token: Option<String>,
    /// Whether it can hold events and the account may write to it.
    pub writable: bool,
}

/// What the last sync of a calendar left: enough to ask for only what is new.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Since {
    /// Ask the server for changes since this, when it has one.
    pub sync_token: Option<String>,
    /// If the calendar still has this version, nothing changed.
    pub ctag: Option<String>,
    /// Each resource and the version it was at: to find what changed or went
    /// when the server can't list changes.
    pub known: BTreeMap<String, String>,
}

impl Since {
    /// Everything: the first sync.
    pub fn everything() -> Since {
        Since::default()
    }
}

/// One calendar object: what the server holds under one path. The series and
/// its changed meetings come together, with their [`event::Outside`] filled
/// in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Resource {
    pub href: String,
    pub etag: String,
    pub events: Vec<Event>,
}

/// What a pull found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Pulled {
    /// New or changed since [`Since`], whole.
    pub changed: Vec<Resource>,
    /// Paths that are gone.
    pub removed: Vec<String>,
    /// Where to continue from next time.
    pub sync_token: Option<String>,
    pub ctag: Option<String>,
    /// Resources that couldn't be read as events (a path, and why): left
    /// alone, not a failure of the sync.
    pub unreadable: Vec<(String, String)>,
}

/// An event, or a series, to put on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Outgoing {
    /// Where it is; none for a new one (the server's name for it is made
    /// from its `UID`).
    pub href: Option<String>,
    /// The version it replaces. None means it must not exist yet.
    pub etag: Option<String>,
    /// The series and its changed meetings, or the one event.
    pub events: Vec<Event>,
}

/// Where a write put it, and its new version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stored {
    pub href: String,
    pub etag: String,
    /// What the server keeps there now, when it didn't say that it kept what
    /// it was sent (it answers with no ETag then): read back from it, to be
    /// taken in like any other change of the server's.
    #[serde(default)]
    pub kept: Option<Resource>,
}

/// Why a server wouldn't do something.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum RemoteError {
    /// The server wouldn't take the credentials (401).
    #[error("the server refused the sign-in")]
    Unauthorized,
    /// The account may not do that (403).
    #[error("the account may not do that: {0}")]
    Forbidden(String),
    #[error("not on the server")]
    NotFound,
    /// The resource isn't at the version the write expected (412): someone
    /// else changed it first.
    #[error("changed on the server since it was read")]
    PreconditionFailed,
    /// The server couldn't be reached.
    #[error("the server couldn't be reached: {0}")]
    Unreachable(String),
    /// It answered with something that isn't CalDAV.
    #[error("the server's answer wasn't understood: {0}")]
    BadResponse(String),
    /// Another refusal, with its status.
    #[error("the server answered {status}: {message}")]
    Rejected { status: u16, message: String },
}

/// One account on its server. The credentials are the implementation's,
/// given when it is made; they are never part of a call, a value or a log.
#[architect::service(fake)]
pub trait Remote {
    /// The account's calendars, found from its server address.
    async fn calendars(&self) -> Result<Vec<RemoteCalendar>, RemoteError>;

    /// What changed in `calendar` since `since`.
    async fn pull(&self, calendar: String, since: Since) -> Result<Pulled, RemoteError>;

    /// One resource, or none if it isn't there.
    async fn fetch(&self, calendar: String, href: String) -> Result<Option<Resource>, RemoteError>;

    /// Write a resource, only if it is at the version `outgoing` says
    /// ([`RemoteError::PreconditionFailed`] if not).
    async fn push(&self, calendar: String, outgoing: Outgoing) -> Result<Stored, RemoteError>;

    /// Remove a resource, only if it is at `etag` when one is given.
    async fn remove(&self, calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError>;
}
