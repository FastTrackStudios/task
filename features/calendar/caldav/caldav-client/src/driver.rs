//! The sync itself: `caldav::sync`'s rules, in the order its docs give,
//! against a [`Remote`], the [`Events`] and the [`Accounts`] records.
//!
//! A sync never stops for one thing that went wrong with one event: the
//! problem is written in the [`Report`] and the rest goes on. It stops when
//! the server can't be talked to (sign-in refused, unreachable), after
//! saving how far it got.

use std::collections::BTreeMap;

use caldav::{
    Account, AccountError, AccountId, Accounts, CalendarState, Remote, RemoteError, Since,
    sync::{Planned, Report, Step, after_delete, after_push, merge_calendars, plan_pull, plan_push, plan_refused, resource_href, uid_of},
};
use event::{EventAction, Events};
use time::Instant;

/// What went wrong with a whole account sync.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("no account {0}")]
    NoSuchAccount(AccountId),
    #[error("the server's calendars couldn't be listed: {0}")]
    Calendars(RemoteError),
    #[error("the account record couldn't be kept: {0}")]
    Record(AccountError),
}

/// One calendar's sync: its record after, what it did, and what stopped it.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncOutcome {
    pub state: CalendarState,
    pub report: Report,
    /// Why it stopped before it was done: the server couldn't be talked to.
    pub stopped: Option<RemoteError>,
}

/// An account's sync, calendar by calendar.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AccountReport {
    pub calendars: BTreeMap<String, Report>,
    pub stopped: Option<RemoteError>,
}

/// Do the actions, in order; a refusal is a problem, not the end.
fn apply(events: &impl Events, actions: Vec<EventAction>, report: &mut Report) {
    for action in actions {
        if let Err(why) = events.execute(action) {
            report.problems.push(format!("an event wasn't kept: {why}"));
        }
    }
}

/// What a refused write comes to, folded into the sync's own.
fn merge(report: &mut Report, planned: Report) {
    report.created += planned.created;
    report.updated += planned.updated;
    report.tombstoned += planned.tombstoned;
    report.conflicts.extend(planned.conflicts);
    report.problems.extend(planned.problems);
}

fn fatal(why: &RemoteError) -> bool {
    matches!(why, RemoteError::Unauthorized | RemoteError::Unreachable(_))
}

/// Sync one calendar of an account: pull what changed, then push what
/// changed here. `integration` is the account's.
pub async fn sync_calendar(
    remote: &impl Remote,
    events: &impl Events,
    integration: &str,
    state: CalendarState,
    now: Instant,
) -> SyncOutcome {
    let mut report = Report::default();
    let since = Since {
        sync_token: state.sync_token.clone(),
        ctag: state.ctag.clone(),
        known: state
            .synced
            .iter()
            .map(|(href, synced)| (href.clone(), synced.etag.clone()))
            .collect(),
    };
    let pulled = match remote.pull(state.href.clone(), since).await {
        Ok(pulled) => pulled,
        Err(why) => {
            report.problems.push(format!("{}: {why}", state.href));
            let stopped = fatal(&why).then_some(why);
            return SyncOutcome { state, report, stopped };
        }
    };
    let Planned {
        actions,
        state,
        report: pulled_report,
    } = plan_pull(&events.calendar(), integration, &state, &pulled, now);
    let mut state = state;
    report = pulled_report;
    apply(events, actions, &mut report);

    if !state.writable {
        return SyncOutcome {
            state,
            report,
            stopped: None,
        };
    }
    let mut stopped = None;
    for step in plan_push(&events.calendar(), integration, &state) {
        let result = match step {
            Step::Put(outgoing) => {
                let uid = uid_of(&outgoing.events).unwrap_or_default();
                let href = outgoing.href.clone().unwrap_or_else(|| resource_href(&state.href, &uid));
                match remote.push(state.href.clone(), outgoing).await {
                    Ok(stored) => {
                        let (actions, after) = after_push(&events.calendar(), integration, &state, &uid, &stored);
                        state = after;
                        apply(events, actions, &mut report);
                        report.pushed += 1;
                        Ok(())
                    }
                    Err(RemoteError::PreconditionFailed) => {
                        refetch(remote, events, integration, &mut state, &mut report, &href, Some(&uid), now).await
                    }
                    Err(why) => Err((href, why)),
                }
            }
            Step::Delete { href, etag } => match remote.remove(state.href.clone(), href.clone(), etag).await {
                Ok(()) | Err(RemoteError::NotFound) => {
                    state = after_delete(&state, &href);
                    report.deleted += 1;
                    Ok(())
                }
                Err(RemoteError::PreconditionFailed) => {
                    refetch(remote, events, integration, &mut state, &mut report, &href, None, now).await
                }
                Err(why) => Err((href, why)),
            },
        };
        if let Err((href, why)) = result {
            report.problems.push(format!("{href}: {why}"));
            if fatal(&why) {
                stopped = Some(why);
                break;
            }
        }
    }
    SyncOutcome { state, report, stopped }
}

/// The server wouldn't take a write: take what it has, and keep what lost.
#[allow(clippy::too_many_arguments)]
async fn refetch(
    remote: &impl Remote,
    events: &impl Events,
    integration: &str,
    state: &mut CalendarState,
    report: &mut Report,
    href: &str,
    uid: Option<&str>,
    now: Instant,
) -> Result<(), (String, RemoteError)> {
    let fetched = remote
        .fetch(state.href.clone(), href.to_string())
        .await
        .map_err(|why| (href.to_string(), why))?;
    let uid = uid
        .map(str::to_string)
        .or_else(|| fetched.as_ref().and_then(|resource| uid_of(&resource.events)));
    let Some(uid) = uid else {
        // Removed here, and gone there too: nothing is left to settle.
        *state = after_delete(state, href);
        return Ok(());
    };
    let planned = plan_refused(&events.calendar(), integration, state, &uid, fetched.as_ref(), now);
    *state = planned.state;
    apply(events, planned.actions, report);
    merge(report, planned.report);
    Ok(())
}

/// Sync every enabled calendar of an account, saving its record after each.
///
/// # Errors
///
/// [`SyncError`] when the account isn't known, or the server's calendars
/// can't be listed, or the record can't be kept. A calendar that fails
/// goes in its [`Report`].
pub async fn sync_account(
    remote: &impl Remote,
    events: &impl Events,
    accounts: &impl Accounts,
    id: &AccountId,
    now: Instant,
) -> Result<AccountReport, SyncError> {
    let mut account: Account = accounts.get(id.clone()).ok_or_else(|| SyncError::NoSuchAccount(id.clone()))?;
    let found = remote.calendars().await.map_err(SyncError::Calendars)?;
    account.calendars = merge_calendars(&account.calendars, &found);
    accounts.put(account.clone()).map_err(SyncError::Record)?;

    let mut done = AccountReport::default();
    let enabled: Vec<String> = account
        .calendars
        .values()
        .filter(|state| state.enabled)
        .map(|state| state.href.clone())
        .collect();
    for href in enabled {
        let state = account.calendars[&href].clone();
        let outcome = sync_calendar(remote, events, &account.integration, state, now).await;
        account.calendars.insert(href.clone(), outcome.state);
        accounts.put(account.clone()).map_err(SyncError::Record)?;
        done.calendars.insert(href, outcome.report);
        if outcome.stopped.is_some() {
            done.stopped = outcome.stopped;
            break;
        }
    }
    Ok(done)
}
