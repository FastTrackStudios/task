//! The captures, and the rule for each action.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::{Became, Capture, CaptureId, Response, Status};

/// Everything a person (or a program) does to the captures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CaptureAction {
    /// A new capture: open (or suggested, from an assistant), the words as
    /// given. Every entry point comes through here.
    Add {
        capture: Capture,
    },
    /// Put this capture there exactly as it is: an undo writing a capture
    /// back (recreating it if it was deleted), or a sync. The creator is
    /// still written once.
    Put {
        capture: Capture,
    },
    /// Change the words of one still waiting.
    Edit {
        id: CaptureId,
        words: String,
    },
    /// Snooze: the next day by SM-2, on `today`. A suggestion put off is
    /// accepted in passing.
    Later {
        id: CaptureId,
        response: Response,
        today: Date,
    },
    /// Change nothing, and be refused unless it is still waiting. What a
    /// decision sends first, so a capture already decided on another device
    /// (or in a list opened earlier) stops it before anything is made.
    StillWaiting {
        id: CaptureId,
    },
    /// A suggestion kept: open, in the trusted queue, an ordinary capture
    /// from here on. Keeping an ordinary one leaves it as it is.
    Keep {
        id: CaptureId,
    },
    /// Processed: it became `into`, or was handled and became nothing.
    Process {
        id: CaptureId,
        into: Option<Became>,
    },
    Archive {
        id: CaptureId,
    },
    /// Remove it (a suggestion dismissed, too).
    Delete {
        id: CaptureId,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum CaptureError {
    #[error("this capture is not here any more")]
    NoSuchCapture { id: CaptureId },
    #[error("capture {id} already exists")]
    Exists { id: CaptureId },
    #[error("a capture needs words")]
    EmptyWords,
    #[error("a capture needs an id")]
    NoId,
    #[error("a new capture is open or suggested, not {status:?}")]
    NotNew { status: Status },
    #[error("this capture was already {}", what_happened(.status))]
    NotWaiting { id: CaptureId, status: Status },
}

/// What was done to a capture that no longer waits, as a person would say it.
fn what_happened(status: &Status) -> &'static str {
    match status {
        Status::Processed => "processed",
        Status::Archived => "put away",
        Status::Open | Status::Suggested => "decided",
    }
}

/// Every capture, by id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct CaptureList {
    captures: BTreeMap<CaptureId, Capture>,
}

impl CaptureList {
    pub fn new() -> CaptureList {
        CaptureList::default()
    }

    pub fn get(&self, id: &CaptureId) -> Option<&Capture> {
        self.captures.get(id)
    }

    pub fn len(&self) -> usize {
        self.captures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.captures.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Capture> {
        self.captures.values()
    }

    /// Build from captures already as they should be (a document loading).
    pub fn from_captures(captures: impl IntoIterator<Item = Capture>) -> CaptureList {
        CaptureList {
            captures: captures.into_iter().map(|capture| (capture.id.clone(), capture)).collect(),
        }
    }

    /// What is due for processing on `today`, oldest capture first, ties by
    /// id: the one queue behind the deck, the tab badge, Today's count and
    /// the brief, so a count and the list under it cannot disagree
    /// (`process.due`).
    pub fn due_queue(&self, today: Date) -> Vec<&Capture> {
        let mut due: Vec<&Capture> = self.captures.values().filter(|capture| capture.is_due(today)).collect();
        due.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
        due
    }

    /// The capture that became `what`, if one did (the walk back).
    pub fn origin_of(&self, what: &Became) -> Option<&Capture> {
        self.captures
            .values()
            .find(|capture| capture.status == Status::Processed && capture.into.as_ref() == Some(what))
    }

    /// The union of two devices' lists: each capture present on one side is
    /// kept, each on both side merged ([`Capture::merged_with`]). The same
    /// whichever list is `self`, and the same however often it is repeated.
    pub fn merged_with(&self, other: &CaptureList) -> CaptureList {
        let mut captures = self.captures.clone();
        for (id, theirs) in &other.captures {
            let merged = captures.get(id).map_or_else(|| theirs.clone(), |mine| mine.merged_with(theirs));
            captures.insert(id.clone(), merged);
        }
        CaptureList { captures }
    }

    fn waiting(&self, id: &CaptureId) -> Result<&Capture, CaptureError> {
        let capture = self
            .captures
            .get(id)
            .ok_or_else(|| CaptureError::NoSuchCapture { id: id.clone() })?;
        if capture.status.is_waiting() {
            Ok(capture)
        } else {
            Err(CaptureError::NotWaiting {
                id: id.clone(),
                status: capture.status,
            })
        }
    }

    /// The list after `action`, or why it can't be done. Pure.
    ///
    /// # Errors
    ///
    /// One [`CaptureError`] for each way an action can be refused.
    pub fn apply(&self, action: &CaptureAction) -> Result<CaptureList, CaptureError> {
        let mut next = self.clone();
        match action {
            CaptureAction::Add { capture } => {
                if capture.id.0.trim().is_empty() {
                    return Err(CaptureError::NoId);
                }
                if capture.words.trim().is_empty() {
                    return Err(CaptureError::EmptyWords);
                }
                if !capture.status.is_waiting() {
                    return Err(CaptureError::NotNew { status: capture.status });
                }
                if self.captures.contains_key(&capture.id) {
                    return Err(CaptureError::Exists { id: capture.id.clone() });
                }
                next.captures.insert(capture.id.clone(), capture.clone());
            }
            CaptureAction::Put { capture } => {
                if capture.words.trim().is_empty() {
                    return Err(CaptureError::EmptyWords);
                }
                let mut capture = capture.clone();
                if let Some(before) = self.captures.get(&capture.id) {
                    capture.creator = before.creator.written_once(&capture.creator);
                }
                next.captures.insert(capture.id.clone(), capture);
            }
            CaptureAction::Edit { id, words } => {
                self.waiting(id)?;
                if words.trim().is_empty() {
                    return Err(CaptureError::EmptyWords);
                }
                next.change(id, |capture| capture.words.clone_from(words));
            }
            CaptureAction::Later { id, response, today } => {
                let later = self.waiting(id)?.reviewed(*response, *today);
                next.captures.insert(id.clone(), later);
            }
            CaptureAction::StillWaiting { id } => {
                self.waiting(id)?;
            }
            CaptureAction::Keep { id } => {
                self.waiting(id)?;
                next.change(id, |capture| capture.status = Status::Open);
            }
            CaptureAction::Process { id, into } => {
                self.waiting(id)?;
                next.change(id, |capture| {
                    capture.status = Status::Processed;
                    capture.into.clone_from(into);
                });
            }
            CaptureAction::Archive { id } => {
                self.waiting(id)?;
                next.change(id, |capture| capture.status = Status::Archived);
            }
            CaptureAction::Delete { id } => {
                next.captures
                    .remove(id)
                    .ok_or_else(|| CaptureError::NoSuchCapture { id: id.clone() })?;
            }
        }
        Ok(next)
    }

    fn change(&mut self, id: &CaptureId, change: impl FnOnce(&mut Capture)) {
        if let Some(capture) = self.captures.get_mut(id) {
            change(capture);
        }
    }
}
