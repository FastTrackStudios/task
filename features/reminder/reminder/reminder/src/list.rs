//! The reminders, and the rule for each action.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Instant;

use crate::{Reminder, ReminderId};

/// Everything that is done to the reminders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReminderAction {
    /// Write a reminder that came due. One that is already there (the same
    /// id) is left exactly as it is: a clock that ran twice, or a reminder
    /// already dismissed, changes nothing.
    Raise { reminder: Reminder },
    /// A person has seen it. Seen once stays the first time.
    Dismiss { id: ReminderId, at: Instant },
    /// A person has seen this one, which their device worked out itself: the
    /// same as [`ReminderAction::Dismiss`], and one that nobody wrote yet is
    /// written as dismissed, so no peer raises it later.
    DismissShown { reminder: Reminder, at: Instant },
    /// Take back one nobody has seen, because what it is about moved, is gone
    /// or is done. One that a person dismissed stays dismissed, and one that
    /// isn't there is already taken back.
    Withdraw { id: ReminderId },
    /// Forget the reminders dismissed before `before`, so the list stays
    /// short. An unseen one is never forgotten, and neither is one in `keep`:
    /// what is still due would be raised again.
    Prune {
        before: Instant,
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        keep: BTreeSet<ReminderId>,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
pub enum ReminderError {
    #[error("no reminder {id}")]
    NoSuchReminder { id: ReminderId },
    #[error("a reminder needs an id")]
    NoId,
    #[error("a reminder is raised unseen, not already seen")]
    RaisedSeen { id: ReminderId },
}

/// Every reminder, by id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ReminderList {
    reminders: BTreeMap<ReminderId, Reminder>,
}

impl ReminderList {
    pub fn new() -> ReminderList {
        ReminderList::default()
    }

    /// Build from reminders already as they should be (a document loading).
    pub fn from_reminders(reminders: impl IntoIterator<Item = Reminder>) -> ReminderList {
        ReminderList {
            reminders: reminders.into_iter().map(|reminder| (reminder.id.clone(), reminder)).collect(),
        }
    }

    pub fn get(&self, id: &ReminderId) -> Option<&Reminder> {
        self.reminders.get(id)
    }

    pub fn len(&self) -> usize {
        self.reminders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.reminders.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Reminder> {
        self.reminders.values()
    }

    /// The ones written down that nobody has dismissed, the latest due first.
    /// What a screen shows is [`crate::standing`]: it also leaves out what is
    /// no longer so, and adds what no peer has written yet.
    pub fn unseen(&self) -> Vec<&Reminder> {
        let mut unseen: Vec<&Reminder> = self.iter().filter(|reminder| !reminder.is_seen()).collect();
        unseen.sort_by(|a, b| b.due.cmp(&a.due).then_with(|| a.id.cmp(&b.id)));
        unseen
    }

    /// What the list becomes when `action` is done.
    ///
    /// # Errors
    ///
    /// [`ReminderError`] when the action is refused; nothing changes.
    pub fn apply(&self, action: &ReminderAction) -> Result<ReminderList, ReminderError> {
        let mut next = self.clone();
        match action {
            ReminderAction::Raise { reminder } => {
                if reminder.id.0.is_empty() {
                    return Err(ReminderError::NoId);
                }
                if reminder.is_seen() {
                    return Err(ReminderError::RaisedSeen { id: reminder.id.clone() });
                }
                next.reminders.entry(reminder.id.clone()).or_insert_with(|| reminder.clone());
            }
            ReminderAction::Dismiss { id, at } => {
                let reminder = next
                    .reminders
                    .get_mut(id)
                    .ok_or_else(|| ReminderError::NoSuchReminder { id: id.clone() })?;
                reminder.seen.get_or_insert(*at);
            }
            ReminderAction::DismissShown { reminder, at } => {
                if reminder.id.0.is_empty() {
                    return Err(ReminderError::NoId);
                }
                let written = next.reminders.entry(reminder.id.clone()).or_insert_with(|| Reminder {
                    seen: None,
                    ..reminder.clone()
                });
                written.seen.get_or_insert(*at);
            }
            ReminderAction::Withdraw { id } => {
                next.reminders.retain(|have, reminder| have != id || reminder.is_seen());
            }
            ReminderAction::Prune { before, keep } => {
                next.reminders
                    .retain(|id, reminder| reminder.seen.is_none_or(|seen| seen >= *before) || keep.contains(id));
            }
        }
        Ok(next)
    }
}
