//! What an import did, so the swap can check "counts match" and read what
//! didn't come across.
//!
//! Nothing is dropped silently. Everything old Task held is in one of
//! four places:
//!
//! - **counted**: each kind has `read`, `imported`, `already_there` and
//!   `skipped`, and [`Counts::is_accounted`] says they add up (`read` is
//!   `imported + already_there + skipped.len()`), so a file can't go
//!   missing between reading and writing;
//! - **skipped, with a [`Reason`]**: the whole thing didn't come across;
//! - **lost, with a [`Loss`]**: the thing came across but a field of it had
//!   nowhere to go (a to-do's `agentProfile`, a project's `lead`);
//! - **a [`Caveat`]**: it came across, changed or guessed (a date it
//!   didn't have, a status word it didn't know, a rule the to-do rules
//!   adjusted).

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

use crate::org::Missing;

/// What an old record is, for counting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Project,
    Todo,
    Capture,
    Event,
    /// A row of `timer_work_sessions` (the timer screen's time).
    TimerSession,
    /// A `timeEntries` row inside a to-do's frontmatter ("do it now").
    InlineTime,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Project,
        Kind::Todo,
        Kind::Capture,
        Kind::Event,
        Kind::TimerSession,
        Kind::InlineTime,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Project => "projects",
            Kind::Todo => "to-dos",
            Kind::Capture => "captures",
            Kind::Event => "events",
            Kind::TimerSession => "timer sessions",
            Kind::InlineTime => "inline time entries",
        }
    }
}

/// Why a whole record did not come across.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    #[error("the file could not be read: {0}")]
    Unreadable(String),
    #[error("the file has no frontmatter (old Task skipped it too)")]
    NoFrontmatter,
    #[error("the frontmatter is not YAML: {0}")]
    BadFrontmatter(String),
    #[error("it has no words")]
    NoWords,
    #[error("it has no title")]
    EmptyTitle,
    #[error("it has no id")]
    NoId,
    #[error("it has no {0}")]
    MissingTime(String),
    #[error("{field} \"{text}\" is not a time")]
    BadTime { field: String, text: String },
    #[error("it ends before it starts")]
    EndsBeforeStart,
    #[error("a merged-away project: an alias of {of} (old Task lists only the project it points to)")]
    Alias { of: String },
    #[error("a project page in the vault: old Task lists only the projects/ folder")]
    LegacyProjectPage,
    #[error("another record already has this id ({first})")]
    DuplicateId { first: String },
    #[error("it is a running clock on a to-do that is finished (old Task closes those)")]
    OpenOnFinishedTodo,
    #[error("the to-do it was in was not imported")]
    TodoSkipped,
    #[error("the same time as timer session {session}, which is imported")]
    DuplicateOfSession { session: String },
    #[error("all of it is time {by} has too, which is imported: every minute is counted once")]
    AlreadyCounted { by: String },
    #[error(
        "a clock left running for {hours} hours from {from}: nobody works that long, so it is not counted \
         (put the real end in the copy and import again, or log the time by hand)"
    )]
    LeftRunning { from: String, hours: i64 },
    #[error("the new store refused it: {0}")]
    Refused(String),
}

/// A record that did not come across.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// Its id, or its file name when it has none.
    pub id: String,
    /// The file (or `timer.sqlite`) it was read from.
    pub origin: String,
    pub reason: Reason,
}

/// A field with a value in the old data that has no place in the new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loss {
    pub kind: Kind,
    pub id: String,
    /// The old name: `agentProfile`, `workflow.assignees`.
    pub field: String,
}

/// What was changed or guessed to bring a record across.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Note {
    #[error("no id in the file: made from its path, so moving the file changes it")]
    IdFromPath,
    #[error("the id in the file is not a UUID: made from its path")]
    IdNotAUuid,
    #[error("it is waiting but names nobody: waiting on \"Someone\"")]
    WaitingPersonUnknown,
    #[error("no date for when it was asked: guessed {0}")]
    WaitingDateGuessed(String),
    #[error("its parent {0} was not imported: now a to-do of its own")]
    ParentMissing(String),
    #[error("its parent \"{0}\" is not an id: now a to-do of its own")]
    ParentUnreadable(String),
    #[error("its parent {0} is already finished in the new Task: now a to-do of its own")]
    ParentFinished(String),
    #[error("it would be its own ancestor: now a to-do of its own")]
    ParentCycle,
    #[error("its project {0} was not imported: no project")]
    ProjectMissing(String),
    #[error("its project was found by the link {0}")]
    ProjectFromLink(String),
    #[error("the project link {0} names no project: no project")]
    ProjectLinkUnresolved(String),
    #[error("it also links to project {0}: a to-do is in one project, so that link is left out")]
    ProjectLinkUnused(String),
    #[error("status \"{0}\" is not one Task knows: open")]
    UnknownStatus(String),
    #[error("priority \"{0}\" is not one Task knows: normal")]
    UnknownPriority(String),
    #[error("{field} \"{text}\" is not a date: left out")]
    BadDate { field: String, text: String },
    #[error("{field} \"{text}\" had a time of day: kept the day only")]
    TimeOfDayDropped { field: String, text: String },
    #[error("the repeat \"{0}\" is not one Task can expand: not repeating")]
    RepeatUnreadable(String),
    #[error("repeat anchor \"{0}\" is not scheduled or completion: scheduled")]
    UnknownAnchor(String),
    #[error("color \"{0}\" is not one Task knows: primary")]
    UnknownColor(String),
    #[error("kind \"{0}\" is not fleeting, literature or lecture: fleeting")]
    UnknownKind(String),
    #[error("no creation time: its last change instead")]
    CreatedFromLastChange,
    #[error("no creation time and no last change: the start of 1970")]
    CreatedUnknown,
    #[error("it had no title: the file's name")]
    TitleFromFile,
    #[error("it ended before it started: it now ends when it starts")]
    EndClamped,
    #[error("a day or more starting at midnight UTC: an all-day event, as old Task showed it")]
    TreatedAsAllDay,
    #[error("the zone {0} is not known here: times kept at their own offset")]
    ZoneUnknown(String),
    #[error("made by the seed (type: event), not by the calendar: imported, check it is real")]
    SeededEvent,
    #[error("removed on the outside calendar: imported hidden")]
    Tombstoned,
    #[error("the repeat \"{0}\" is kept as written but Task can't expand it")]
    RuleNotExpandable(String),
    #[error("link \"{relation}\" is not a relation Task accepts: linked with no relation")]
    LinkRelationChanged { relation: String },
    #[error("it became \"{0}\", which is no imported project: kept as a note path")]
    ProcessedIntoNotFound(String),
    #[error("a timer was running when the copy was made (since {0})")]
    RunningTimer(String),
    #[error("the to-do rules changed {0} when it was added")]
    AdjustedByRules(String),
    #[error("the outside identity is only the old reference: no calendar or address")]
    OutsideIdentityPartial,
    #[error("it is for to-do {todo}, which is not imported: for the project, or nothing")]
    TimeTodoMissing { todo: String },
    #[error("it was logged to project {0}, and its to-do is not in that project: the time counts where the to-do is")]
    TimeProjectDropped(String),
    #[error("it was still running when {0} started: it ends there, as the new timer ends one when the next starts")]
    EndedByNext(String),
    #[error("some of it is time {0} has too: that part is cut out, so every minute is counted once")]
    SharedTimeCutOut(String),
}

/// A change or guess, on the record it was made to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caveat {
    pub kind: Kind,
    pub id: String,
    pub note: Note,
}

/// How one kind of record went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// How many old records of this kind were found.
    pub read: usize,
    /// Written to the new store by this run (a dry run: would be).
    pub imported: usize,
    /// Already in the new store with this id: left exactly as it is.
    pub already_there: usize,
    pub skipped: Vec<Skipped>,
}

impl Counts {
    /// How many of this kind the new store holds after the import: what
    /// "counts match" compares to.
    pub fn expected_in_new(&self) -> usize {
        self.imported + self.already_there
    }

    /// Every record read went somewhere.
    pub fn is_accounted(&self) -> bool {
        self.read == self.imported + self.already_there + self.skipped.len()
    }
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Nothing was written: these are the numbers a real run would give.
    pub dry_run: bool,
    /// The owner's zone the times were read in.
    pub zone: String,
    pub counts: BTreeMap<Kind, Counts>,
    pub losses: Vec<Loss>,
    pub caveats: Vec<Caveat>,
    /// Markdown pages in the vault that are none of the kinds above (notes,
    /// day plans, wiki pages): left where they are, not Task's to move.
    pub other_pages: usize,
    /// Pages of the vault that could not be read, and why. (Those in the
    /// inbox, events and projects folders are counted as skipped of their
    /// kind; a page elsewhere might have been a to-do.)
    pub unread_pages: Vec<(String, String)>,
    /// Parts of the folder that weren't there.
    pub missing: Vec<Missing>,
    /// The Drive node hadn't said what is already there, so records counted
    /// as imported may be there already. Only ever on a dry run: a real one
    /// stops instead.
    #[serde(default)]
    pub unsure: bool,
}

impl Report {
    pub fn new(zone: &str, dry_run: bool) -> Report {
        Report {
            dry_run,
            zone: zone.to_string(),
            counts: Kind::ALL.iter().map(|kind| (*kind, Counts::default())).collect(),
            ..Report::default()
        }
    }

    pub fn of(&self, kind: Kind) -> Counts {
        self.counts.get(&kind).cloned().unwrap_or_default()
    }

    pub(crate) fn counts_mut(&mut self, kind: Kind) -> &mut Counts {
        self.counts.entry(kind).or_default()
    }

    pub(crate) fn read(&mut self, kind: Kind) {
        self.counts_mut(kind).read += 1;
    }

    pub(crate) fn skip(&mut self, kind: Kind, id: &str, origin: &str, reason: Reason) {
        self.counts_mut(kind).skipped.push(Skipped {
            id: id.to_string(),
            origin: origin.to_string(),
            reason,
        });
    }

    pub(crate) fn lose(&mut self, kind: Kind, id: &str, field: &str) {
        self.losses.push(Loss {
            kind,
            id: id.to_string(),
            field: field.to_string(),
        });
    }

    pub(crate) fn note(&mut self, kind: Kind, id: &str, note: Note) {
        self.caveats.push(Caveat {
            kind,
            id: id.to_string(),
            note,
        });
    }

    /// Every kind adds up (`read = imported + already there + skipped`).
    pub fn is_accounted(&self) -> bool {
        self.counts.values().all(Counts::is_accounted)
    }

    /// How many records the old data had, over every kind.
    pub fn total_read(&self) -> usize {
        self.counts.values().map(|counts| counts.read).sum()
    }

    /// How many records were left out, over every kind.
    pub fn total_skipped(&self) -> usize {
        self.counts.values().map(|counts| counts.skipped.len()).sum()
    }

    /// Fields lost, by kind and old name, with how many records each hit.
    pub fn losses_by_field(&self) -> BTreeMap<(Kind, String), usize> {
        let mut by_field: BTreeMap<(Kind, String), usize> = BTreeMap::new();
        for loss in &self.losses {
            *by_field.entry((loss.kind, loss.field.clone())).or_default() += 1;
        }
        by_field
    }

    /// Whether every record was written, none refused or skipped, and
    /// nothing was changed or lost on the way.
    pub fn is_clean(&self) -> bool {
        self.total_skipped() == 0
            && self.unread_pages.is_empty()
            && self.losses.is_empty()
            && self.caveats.is_empty()
            && self.missing.is_empty()
            && !self.unsure
            && self.is_accounted()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = if self.dry_run { "dry run, nothing written" } else { "written" };
        writeln!(f, "old Task import ({mode}; times read in {})", self.zone)?;
        if self.unsure {
            writeln!(
                f,
                "  The Drive node did not answer: this compares with what this device has, and what other devices have \
                 may be counted as new. A real import waits until the node answers."
            )?;
        }
        for kind in Kind::ALL {
            let counts = self.of(kind);
            writeln!(
                f,
                "  {:<20} read {:>5}  imported {:>5}  already there {:>5}  skipped {:>5}",
                kind.name(),
                counts.read,
                counts.imported,
                counts.already_there,
                counts.skipped.len()
            )?;
        }
        for (kind, counts) in &self.counts {
            for skipped in &counts.skipped {
                writeln!(
                    f,
                    "  skipped {} {} ({}): {}",
                    kind.name(),
                    skipped.id,
                    skipped.origin,
                    skipped.reason
                )?;
            }
        }
        for ((kind, field), count) in self.losses_by_field() {
            writeln!(f, "  no place for {field} on {count} of {}", kind.name())?;
        }
        for caveat in &self.caveats {
            writeln!(f, "  {} {}: {}", caveat.kind.name(), caveat.id, caveat.note)?;
        }
        for (path, why) in &self.unread_pages {
            writeln!(f, "  could not read {path}: {why}")?;
        }
        for missing in &self.missing {
            writeln!(f, "  missing: {missing}")?;
        }
        if self.other_pages > 0 {
            writeln!(f, "  {} other pages in the vault were left where they are", self.other_pages)?;
        }
        if !self.is_accounted() {
            writeln!(f, "  THE COUNTS DO NOT ADD UP")?;
        }
        Ok(())
    }
}
