//! What was read from an old org folder, as plain values.
//!
//! The reader (`old-task-folder`) turns files and a SQLite file into an
//! [`OldOrg`]; everything in this crate works from that, so planning an
//! import touches no disk and a test builds an org in memory.

use time::Instant;

/// A markdown page: where it was, what it said, and when its file last
/// changed (the last resort for a date the page doesn't carry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Relative to the folder it was found in (`vault/` for the vault,
    /// `projects/` for a project page), with `/` separators:
    /// `Task/mix-the-single.md`, `crescendum/project.md`.
    pub path: String,
    pub text: String,
    pub modified: Option<Instant>,
}

/// Which folder of an org a page was found in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    Vault,
    Projects,
    /// A row of `timer.sqlite` that could not be read (its time is not a time).
    Timer,
}

/// A file that was there and could not be read (not text, no permission).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub area: Area,
    /// As [`Page::path`].
    pub path: String,
    pub why: String,
}

/// One row of old Task's `timer_work_sessions` table, as it was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The row's id, as text (old Task stored a UUID).
    pub id: String,
    /// Who tracked it. Old Task had many people to an org; the new one has one.
    pub user_id: String,
    /// The project it was logged against (a project page's id).
    pub project_id: Option<String>,
    pub description: String,
    pub start: Instant,
    /// None while it was running.
    pub end: Option<Instant>,
    pub billable: bool,
    pub rate_cents: i64,
    pub currency: String,
    /// The to-do it was for, by vault path (empty: none).
    pub task_note_path: String,
    pub invoice_id: Option<String>,
    /// The names of the tags it carried.
    pub tags: Vec<String>,
}

/// A part of an org folder that was looked for and isn't there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    #[error("no vault/ folder: no to-dos, captures or events were read")]
    Vault,
    #[error("no projects/ folder: no projects were read")]
    Projects,
    #[error("no timer.sqlite: no billable time was read")]
    TimerDatabase,
    #[error("timer.sqlite has no timer_work_sessions table: no billable time was read")]
    SessionsTable,
}

/// An old org folder, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OldOrg {
    /// Every markdown page of `vault/`, as old Task's vault walk sees them.
    pub vault: Vec<Page>,
    /// Every `projects/**/project.md`.
    pub projects: Vec<Page>,
    /// Every row of `timer_work_sessions`.
    pub sessions: Vec<Session>,
    pub unreadable: Vec<Unreadable>,
    pub missing: Vec<Missing>,
}
