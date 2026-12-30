//! An outside calendar account, as Task keeps it: where it is, which of its
//! calendars are synced, and how far the sync has come. The record is small
//! and is saved in Task's own documents; it never holds a secret.

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::fmt;

use event::{Event, EventId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Instant;

use crate::{
    merge::{Marks, part_of},
    sync::fingerprint,
};

/// An account's id: any string, unique among Task's accounts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct AccountId(pub String);

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How to prove who we are to the server. Passed in for each sync, from
/// wherever secrets are kept: never stored in a record, never written to a
/// log (its `Debug` hides it), and not serializable.
#[derive(Clone, PartialEq, Eq)]
pub enum Credentials {
    /// A user name and password, or an app password (iCloud, Fastmail,
    /// Nextcloud).
    Basic { user: String, password: String },
    /// An OAuth access token (Google).
    Bearer { token: String },
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credentials::Basic { user, .. } => write!(f, "Basic({user}, ****)"),
            Credentials::Bearer { .. } => f.write_str("Bearer(****)"),
        }
    }
}

/// What a calendar remembers of one resource since the last sync: the
/// version the server had, and a fingerprint of the content that version
/// became here. A resource whose fingerprint has moved was edited here.
///
/// `id` and `parts` came later: a record without them is one an earlier
/// version wrote. It is brought up to date the next time its events are seen
/// here, and until then nothing is concluded from their absence.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Synced {
    pub etag: String,
    pub fingerprint: String,
    /// The event here that leads it (the series, or the one-off): the one to
    /// ask about when it isn't here any more.
    #[serde(default)]
    pub id: Option<EventId>,
    /// What each part of each of its events said, as short hashes: `series`,
    /// or the date of a changed meeting. So an edit here and one there are
    /// put together part by part.
    #[serde(default)]
    pub parts: BTreeMap<String, String>,
}

impl Synced {
    /// The record of `events`, which the server has at version `etag` and
    /// which `id` leads here.
    pub fn new<'a>(etag: &str, id: &EventId, events: impl IntoIterator<Item = &'a Event>) -> Synced {
        let events: Vec<&Event> = events.into_iter().collect();
        Synced {
            etag: etag.into(),
            fingerprint: fingerprint(events.iter().copied()),
            id: Some(id.clone()),
            parts: events
                .into_iter()
                .map(|event| (part_of(event), Marks::of(event).written()))
                .collect(),
        }
    }

    /// What its events said when they last matched the server; none for a
    /// record that doesn't say.
    pub(crate) fn marks(&self) -> Option<BTreeMap<String, Marks>> {
        if self.parts.is_empty() {
            return None;
        }
        self.parts
            .iter()
            .map(|(part, marks)| Some((part.clone(), Marks::read(marks)?)))
            .collect()
    }
}

/// One calendar of an account, and how far it is synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CalendarState {
    /// Where it is on the server: its collection path, which is also what
    /// each of its events says in [`event::Outside::calendar`].
    pub href: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    /// Whether its events are synced. A calendar found on the server starts
    /// off, until a person picks it.
    #[serde(default)]
    pub enabled: bool,
    /// Whether the account may write to it. A calendar shared read-only is
    /// pulled and never pushed.
    #[serde(default = "yes")]
    pub writable: bool,
    /// The calendar's version as of the last sync (its `getctag`).
    #[serde(default)]
    pub ctag: Option<String>,
    /// Where the server's changes had got to (RFC 6578).
    #[serde(default)]
    pub sync_token: Option<String>,
    #[serde(default)]
    pub last_synced: Option<Instant>,
    /// Each resource's path, with what was synced of it.
    #[serde(default)]
    pub synced: BTreeMap<String, Synced>,
}

fn yes() -> bool {
    true
}

impl CalendarState {
    pub fn new(href: &str, name: &str) -> CalendarState {
        CalendarState {
            href: href.into(),
            name: name.into(),
            color: None,
            enabled: false,
            writable: true,
            ctag: None,
            sync_token: None,
            last_synced: None,
            synced: BTreeMap::new(),
        }
    }
}

/// An outside calendar account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub id: AccountId,
    /// What a person calls it: "Church (Google)".
    pub name: String,
    /// `caldav`, `google`, `icloud`: lower case, no `:`. Written into each
    /// event's [`event::Outside::integration`].
    pub integration: String,
    /// Where discovery starts: `https://caldav.fastmail.com/`.
    pub server: String,
    pub username: String,
    /// Which credential to use: the name the secrets store knows it by.
    /// Never the secret itself.
    pub secret_ref: String,
    /// By collection path.
    #[serde(default)]
    pub calendars: BTreeMap<String, CalendarState>,
}

/// Why an account couldn't be kept or found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum AccountError {
    #[error("no account {id}")]
    NoSuchAccount { id: AccountId },
    #[error("an account needs a name, a server and an integration with no ':' in it")]
    Invalid,
    #[error("the accounts couldn't be kept: {0}")]
    Storage(String),
}

impl Account {
    /// Whether it is as an account should be.
    pub fn check(&self) -> Result<(), AccountError> {
        let ok = !self.id.0.is_empty()
            && !self.name.trim().is_empty()
            && !self.server.trim().is_empty()
            && !self.integration.is_empty()
            && !self.integration.contains(':')
            && !self.integration.chars().any(char::is_uppercase);
        if ok { Ok(()) } else { Err(AccountError::Invalid) }
    }
}

/// Where the account records are kept: Task's documents, in the app; a map,
/// in tests. One record per account, replaced whole (the sync writes a
/// record after each calendar).
#[architect::service(fake)]
pub trait Accounts {
    fn list(&self) -> Vec<Account>;

    fn get(&self, id: AccountId) -> Option<Account>;

    /// Keep this record, replacing the account's last.
    ///
    /// # Errors
    ///
    /// [`AccountError::Invalid`] for a record [`Account::check`] refuses.
    fn put(&self, account: Account) -> Result<(), AccountError>;

    /// Forget an account. Its events stay, as Task's.
    fn remove(&self, id: AccountId) -> Result<(), AccountError>;
}
