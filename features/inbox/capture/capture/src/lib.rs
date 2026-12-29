//! Captures: the one way anything enters Task.
//!
//! Every capture (the button, quick-add, the CLI, an assistant, an email)
//! lands in the inbox as a [`Capture`] first. Then it is processed into
//! something (a to-do, an event, a project) or put off, handled or
//! removed. This contract is the first half: the capture, its actions, the
//! rule for each, the due queue, the marks in its words, and the
//! spaced-repetition snooze. What processing writes elsewhere is `process`.
//!
//! - **The words are kept exactly.** No action rewrites them but an edit by
//!   a person, and only while the capture is still waiting
//!   (`process.capture.verbatim`).
//! - **The creator is written once.** A stale copy, an upsert or a merge
//!   never changes who made it (`attribution.created-by`).
//! - **One due rule**: open and (never snoozed or snoozed to a day that has
//!   come), or suggested. The list, the badge and the deck all use it
//!   (`process.due`).
//! - **Snooze is SM-2** ([`schedule`]), in integer arithmetic so every
//!   device gets the same day.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod list;
mod marks;
mod sm2;

use alloc::string::{String, ToString};

use people::Creator;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Date, Instant};

pub use list::{CaptureAction, CaptureError, CaptureList};
pub use marks::{Mark, marks};
pub use sm2::{BASE_EASE, MAX_INTERVAL, MIN_EASE, Response, schedule};

/// A capture's id: any string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct CaptureId(pub String);

impl core::fmt::Display for CaptureId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// Where a capture is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Waiting to be processed.
    #[default]
    Open,
    /// Became something, or was handled.
    Processed,
    /// Put away without being processed.
    Archived,
    /// Offered by an assistant: out of the trusted queue until kept or
    /// dismissed.
    Suggested,
}

impl Status {
    /// Still waiting for a decision (a suggestion included).
    pub fn is_waiting(self) -> bool {
        matches!(self, Status::Open | Status::Suggested)
    }

    fn rank(self) -> u8 {
        match self {
            Status::Suggested => 0,
            Status::Open => 1,
            Status::Archived => 2,
            Status::Processed => 3,
        }
    }
}

/// What kind of note it is, for the notes it may become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Fleeting,
    Literature,
    Lecture,
}

/// The surface a capture came from. An assistant says `mcp`, never `agent`,
/// and never `cli`, whatever program carries its words: it is how the inbox
/// tells an assistant's capture from the person's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(from = "String", into = "String")]
#[schemars(with = "String")]
pub enum Source {
    Ui,
    Cli,
    Watch,
    Mcp,
    Email,
    /// Any other surface, lower case.
    Other(String),
}

impl Source {
    pub fn parse(text: &str) -> Source {
        let word = text.trim().to_lowercase();
        match word.as_str() {
            "ui" | "app" | "web" => Source::Ui,
            "cli" => Source::Cli,
            "watch" => Source::Watch,
            "mcp" | "agent" | "assistant" => Source::Mcp,
            "email" => Source::Email,
            _ => Source::Other(word),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Source::Ui => "ui",
            Source::Cli => "cli",
            Source::Watch => "watch",
            Source::Mcp => "mcp",
            Source::Email => "email",
            Source::Other(word) => word,
        }
    }
}

impl From<String> for Source {
    fn from(text: String) -> Source {
        Source::parse(&text)
    }
}

impl From<Source> for String {
    fn from(source: Source) -> String {
        source.as_str().to_string()
    }
}

/// What a processed capture became: the walk back from the thing to its
/// words. Written `todo:<id>`, `event:<id>`, `project:<id>`, `note:<path>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(from = "String", into = "String")]
#[schemars(with = "String")]
pub enum Became {
    Todo(String),
    Event(String),
    Project(String),
    Note(String),
    /// A reference the writer made that this version doesn't know the
    /// kind of: kept as written.
    Other(String),
}

impl Became {
    pub fn parse(text: &str) -> Became {
        match text.split_once(':') {
            Some(("todo", id)) => Became::Todo(id.to_string()),
            Some(("event", id)) => Became::Event(id.to_string()),
            Some(("project", id)) => Became::Project(id.to_string()),
            Some(("note", path)) => Became::Note(path.to_string()),
            _ => Became::Other(text.to_string()),
        }
    }
}

impl core::fmt::Display for Became {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Became::Todo(id) => write!(f, "todo:{id}"),
            Became::Event(id) => write!(f, "event:{id}"),
            Became::Project(id) => write!(f, "project:{id}"),
            Became::Note(path) => write!(f, "note:{path}"),
            Became::Other(text) => f.write_str(text),
        }
    }
}

impl From<String> for Became {
    fn from(text: String) -> Became {
        Became::parse(&text)
    }
}

impl From<Became> for String {
    fn from(became: Became) -> String {
        alloc::format!("{became}")
    }
}

/// A capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Capture {
    pub id: CaptureId,
    /// The words, exactly as they were captured.
    pub words: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub status: Status,
    pub source: Source,
    /// Who made it: stamped by the writer, never from the words, and
    /// written once.
    #[serde(default)]
    pub creator: Creator,
    pub created: Instant,
    /// Snoozed until this day.
    #[serde(default)]
    pub resurface_on: Option<Date>,
    /// What it became.
    #[serde(default)]
    pub into: Option<Became>,
    /// SM-2 ease, times 100 (0 reads as [`BASE_EASE`]).
    #[serde(default)]
    pub ease: i64,
    /// SM-2 interval in days; 0 is new.
    #[serde(default)]
    pub interval: i64,
    #[serde(default)]
    pub reviews: i64,
}

impl Capture {
    /// A new, open capture.
    pub fn new(id: &str, words: &str, source: Source, created: Instant, creator: Creator) -> Capture {
        Capture {
            id: CaptureId(id.to_string()),
            words: words.to_string(),
            kind: Kind::default(),
            status: Status::Open,
            source,
            creator,
            created,
            resurface_on: None,
            into: None,
            ease: 0,
            interval: 0,
            reviews: 0,
        }
    }

    /// The same capture offered for a yes or a no instead of taken as read:
    /// what an assistant adds when it suggests something.
    pub fn suggested(self) -> Capture {
        Capture {
            status: Status::Suggested,
            ..self
        }
    }

    pub fn is_open(&self) -> bool {
        self.status == Status::Open
    }

    /// What was written beyond the first line: the first names the thing,
    /// and this is the rest of what the person had to say about it. Empty
    /// when there is one line.
    pub fn beyond_first_line(&self) -> &str {
        self.words.trim().split_once('\n').map_or("", |(_, rest)| rest.trim())
    }

    /// In the review queue on `today`: open, and never snoozed or snoozed to
    /// a day that has come.
    pub fn in_review_queue(&self, today: Date) -> bool {
        self.is_open() && self.resurface_on.is_none_or(|day| day <= today)
    }

    /// Due for processing on `today`: in the review queue, or a suggestion
    /// awaiting a yes or no (`process.due`).
    pub fn is_due(&self, today: Date) -> bool {
        self.status == Status::Suggested || self.in_review_queue(today)
    }

    /// After a review on `today`: the next interval, ease and day, and one
    /// more review. A suggestion put off is accepted in passing.
    pub fn reviewed(&self, response: Response, today: Date) -> Capture {
        let late = self.resurface_on.map_or(0, |due| today.days_after(due).max(0));
        let (interval, ease) = schedule(response, self.interval, self.ease, late);
        Capture {
            status: Status::Open,
            interval,
            ease,
            resurface_on: today.plus_days(interval).or(self.resurface_on),
            reviews: self.reviews + 1,
            ..self.clone()
        }
    }

    /// What two copies of one capture become when two devices meet: the
    /// same whichever is `self`, so a merge converges. The further-along
    /// copy wins (more reviews, then a later status, then a later snooze);
    /// the creator is written once, the earliest `created` is kept.
    pub fn merged_with(&self, other: &Capture) -> Capture {
        let key = |capture: &Capture| {
            (
                capture.reviews,
                capture.status.rank(),
                capture.resurface_on,
                capture.into.clone(),
                capture.words.clone(),
            )
        };
        let (winner, loser) = if key(self) >= key(other) { (self, other) } else { (other, self) };
        Capture {
            creator: winner.creator.merged_with(&loser.creator),
            created: self.created.min(other.created),
            ..winner.clone()
        }
    }
}

/// The captures, kept somewhere (a Loro document carried by Drive; or a
/// fake). Every answer is as of now.
#[architect::service(fake)]
pub trait Captures {
    /// Do an action, by [`CaptureList::apply`]'s rule. **Every** front end
    /// comes through here.
    #[traced(name = "capture action", record(action))]
    fn execute(&self, action: CaptureAction) -> Result<(), CaptureError>;

    /// One capture, as of now.
    fn get(&self, id: CaptureId) -> Option<Capture>;

    /// Every capture.
    #[traced(skip)]
    fn list(&self) -> CaptureList;

    /// The list now, then again each time it changes, here or on another
    /// device.
    fn changes(&self) -> architect::Subscription<CaptureList>;
}

/// The JSON Schema of [`CaptureAction`], for the CLI and MCP.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(CaptureAction)
}

#[cfg(test)]
mod tests;
