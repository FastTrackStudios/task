//! Syncing the outside calendar accounts, on a schedule.
//!
//! One peer talks to each outside account: two devices syncing one Google
//! calendar would each send the same change and fight over its ETag. A
//! [`Syncer`] says which accounts there are and syncs one (the assembly makes
//! it out of the CalDAV client and the account document); [`round`] syncs them
//! all, one after another, a failed account never stopping the next; [`run`] is
//! a round every so often.

use std::{future::Future, sync::Arc, time::Duration};

use caldav::AccountId;
use time::Instant;

use crate::clock::Clock;

/// What one account's sync came to, in numbers a log can hold: no event's
/// words, no address. `said` alone isn't for the log.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// Calendars synced.
    pub calendars: usize,
    pub created: usize,
    pub updated: usize,
    pub pushed: usize,
    pub deleted: usize,
    /// Local versions that lost to the outside one (written in the event's history).
    pub conflicts: usize,
    /// Things that couldn't be done.
    pub problems: usize,
    /// The same, in words, for the person who asks for a sync in a terminal.
    /// They name paths and ids.
    pub said: Vec<String>,
    /// Why it stopped early (sign-in refused, unreachable), if it did.
    pub stopped: Option<String>,
}

/// What syncs the accounts.
pub trait Syncer: Send + Sync + 'static {
    /// The accounts there are now.
    fn accounts(&self) -> Vec<AccountId>;

    /// Sync one account, at `now`.
    fn sync(&self, id: &AccountId, now: Instant) -> impl Future<Output = Result<Summary, String>> + Send;
}

/// Sync every account once.
pub async fn round<S: Syncer>(syncer: &S, clock: &dyn Clock) -> Vec<(AccountId, Result<Summary, String>)> {
    let mut done = Vec::new();
    for id in syncer.accounts() {
        let result = syncer.sync(&id, clock.now()).await;
        match &result {
            Ok(summary) => tracing::info!(
                sync.account = %id,
                sync.calendars = summary.calendars,
                sync.created = summary.created,
                sync.updated = summary.updated,
                sync.pushed = summary.pushed,
                sync.deleted = summary.deleted,
                sync.conflicts = summary.conflicts,
                sync.problems = summary.problems,
                sync.stopped = summary.stopped.as_deref().unwrap_or(""),
                "synced an outside calendar account"
            ),
            Err(why) => tracing::warn!(sync.account = %id, sync.why = %why, "an outside calendar account couldn't be synced"),
        }
        done.push((id, result));
    }
    done
}

/// What a round came to, one line to an account, for a person's terminal.
pub fn describe(done: &[(AccountId, Result<Summary, String>)]) -> String {
    if done.is_empty() {
        return "no outside calendar accounts\n".to_string();
    }
    let mut out = String::new();
    for (id, result) in done {
        match result {
            Ok(done) => {
                out.push_str(&format!(
                    "{id}: {} calendars, {} new, {} changed, {} sent, {} removed, {} conflicts, {} problems{}\n",
                    done.calendars,
                    done.created,
                    done.updated,
                    done.pushed,
                    done.deleted,
                    done.conflicts,
                    done.problems,
                    done.stopped.as_ref().map_or(String::new(), |why| format!("; stopped: {why}")),
                ));
                for problem in &done.said {
                    out.push_str(&format!("  {problem}\n"));
                }
            }
            Err(why) => out.push_str(&format!("{id}: not synced: {why}\n")),
        }
    }
    out
}

/// A round every `every`, the first at once, for as long as the program runs.
pub async fn run<S: Syncer>(syncer: Arc<S>, clock: Arc<dyn Clock>, every: Duration) {
    let mut interval = tokio::time::interval(every);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        round(&*syncer, &*clock).await;
    }
}

#[cfg(test)]
mod tests;
