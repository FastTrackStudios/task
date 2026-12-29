//! The sync itself: `caldav::sync`'s rules, in the order its docs give,
//! against a [`Remote`], the [`Events`] and the [`Accounts`] records.
//!
//! A sync never stops for one thing that went wrong with one event: the
//! problem is written in the [`Report`] and the rest goes on. It stops when
//! the server can't be talked to (sign-in refused, unreachable), after
//! saving how far it got. It doesn't start until Task's own events are all
//! here ([`Kept`]): a calendar still loading looks like one a person emptied.

use std::collections::BTreeMap;

use caldav::{
    Account, AccountError, AccountId, Accounts, CalendarState, Outgoing, Remote, RemoteCalendar, RemoteError, Since,
    sync::{
        Absent, Planned, Report, Step, after_delete, after_push, merge_calendars, plan_kept, plan_pull, plan_push, plan_refused,
        resource_href, settle, uid_of,
    },
};
use event::{EventId, Events};
use time::Instant;

/// What the place Task's events are kept can tell, beside the events
/// themselves: what a sync asks before it takes an absence for a deletion.
#[derive(Clone, Copy)]
pub struct Kept<'a> {
    /// Whether all of the events are here: this device's copy was read, and
    /// the other devices' changes have come in.
    pub loaded: bool,
    /// Why an event that isn't among them isn't.
    pub absent: &'a (dyn Fn(&EventId) -> Absent + Sync),
}

/// What went wrong with a whole account sync.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("no account {0}")]
    NoSuchAccount(AccountId),
    #[error("the server's calendars couldn't be listed: {0}")]
    Calendars(RemoteError),
    #[error("the account record couldn't be kept: {0}")]
    Record(AccountError),
    #[error("Task's own events aren't all loaded yet, so nothing was synced")]
    NotLoaded,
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

/// Do a plan's actions, in order, and keep its record. An action that is
/// refused is a problem, not the end; the resource it was for is then left
/// alone ([`settle`]).
fn take_in(events: &impl Events, integration: &str, planned: Planned, report: &mut Report) -> CalendarState {
    merge(report, planned.report);
    for action in planned.actions {
        if let Err(why) = events.execute(action) {
            report.problems.push(format!("an event wasn't kept: {why}"));
        }
    }
    let (state, problems) = settle(&events.calendar(), integration, &planned.state, &planned.whole);
    report.problems.extend(problems);
    state
}

/// What a plan did, added to what the sync did so far.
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

fn since(state: &CalendarState) -> Since {
    Since {
        sync_token: state.sync_token.clone(),
        ctag: state.ctag.clone(),
        known: state
            .synced
            .iter()
            .map(|(href, synced)| (href.clone(), synced.etag.clone()))
            .collect(),
    }
}

/// Sync one calendar of an account: pull what changed, then push what
/// changed here. `integration` is the account's. The events must be loaded
/// ([`Kept::loaded`], which [`sync_account`] checks).
pub async fn sync_calendar(
    remote: &impl Remote,
    events: &impl Events,
    integration: &str,
    state: CalendarState,
    now: Instant,
    absent: &(dyn Fn(&EventId) -> Absent + Sync),
) -> SyncOutcome {
    let mut report = Report::default();
    let pulled = match remote.pull(state.href.clone(), since(&state)).await {
        Ok(pulled) => pulled,
        Err(why) => {
            report.problems.push(format!("{}: {why}", state.href));
            let stopped = fatal(&why).then_some(why);
            return SyncOutcome { state, report, stopped };
        }
    };
    let planned = plan_pull(&events.calendar(), integration, &state, &pulled, now);
    let state = take_in(events, integration, planned, &mut report);
    if !state.writable {
        return SyncOutcome {
            state,
            report,
            stopped: None,
        };
    }

    let (sending, state) = plan_push(&events.calendar(), integration, &state, absent);
    report.problems.extend(sending.problems);
    let mut push = Push {
        remote,
        events,
        integration,
        now,
        state,
        report,
    };
    let mut stopped = None;
    for step in sending.steps {
        let result = match step {
            Step::Put(outgoing) => push.put(outgoing).await,
            Step::Delete { href, etag } => push.delete(href, etag).await,
        };
        if let Err((href, why)) = result {
            push.report.problems.push(format!("{href}: {why}"));
            if fatal(&why) {
                stopped = Some(why);
                break;
            }
        }
    }
    SyncOutcome {
        state: push.state,
        report: push.report,
        stopped,
    }
}

/// One calendar's push, on its way.
struct Push<'a, R, E> {
    remote: &'a R,
    events: &'a E,
    integration: &'a str,
    now: Instant,
    state: CalendarState,
    report: Report,
}

/// What went wrong with one step, and at which path.
type StepError = (String, RemoteError);

impl<R: Remote, E: Events> Push<'_, R, E> {
    async fn put(&mut self, outgoing: Outgoing) -> Result<(), StepError> {
        let uid = uid_of(&outgoing.events).unwrap_or_default();
        let href = outgoing.href.clone().unwrap_or_else(|| resource_href(&self.state.href, &uid));
        let sent = outgoing.events.clone();
        let stored = match self.remote.push(self.state.href.clone(), outgoing).await {
            Ok(stored) => stored,
            Err(RemoteError::PreconditionFailed) => return self.settle_refused(&href, Some(&uid)).await,
            Err(why) => return Err((href, why)),
        };
        let (actions, state) = after_push(&self.events.calendar(), &self.state, &sent, &stored);
        self.state = state;
        for action in actions {
            if let Err(why) = self.events.execute(action) {
                self.report
                    .problems
                    .push(format!("{href}: where it is on the server wasn't kept: {why}"));
            }
        }
        self.report.pushed += 1;
        if let Some(kept) = &stored.kept {
            let planned = plan_kept(&self.events.calendar(), self.integration, &self.state, &uid, kept, self.now);
            self.take_in(planned);
        }
        Ok(())
    }

    async fn delete(&mut self, href: String, etag: Option<String>) -> Result<(), StepError> {
        match self.remote.remove(self.state.href.clone(), href.clone(), etag).await {
            Ok(()) | Err(RemoteError::NotFound) => {
                self.state = after_delete(&self.state, &href);
                self.report.deleted += 1;
                Ok(())
            }
            Err(RemoteError::PreconditionFailed) => self.settle_refused(&href, None).await,
            Err(why) => Err((href, why)),
        }
    }

    /// The server wouldn't take a write: put what it has and what is here
    /// together.
    async fn settle_refused(&mut self, href: &str, uid: Option<&str>) -> Result<(), StepError> {
        let fetched = self
            .remote
            .fetch(self.state.href.clone(), href.to_string())
            .await
            .map_err(|why| (href.to_string(), why))?;
        let uid = uid
            .map(str::to_string)
            .or_else(|| fetched.as_ref().and_then(|resource| uid_of(&resource.events)));
        let Some(uid) = uid else {
            // Removed here, and gone there too: nothing is left to settle.
            self.state = after_delete(&self.state, href);
            return Ok(());
        };
        let planned = plan_refused(
            &self.events.calendar(),
            self.integration,
            &self.state,
            &uid,
            fetched.as_ref(),
            self.now,
        );
        self.take_in(planned);
        Ok(())
    }

    fn take_in(&mut self, planned: Planned) {
        self.state = take_in(self.events, self.integration, planned, &mut self.report);
    }
}

/// Why an enabled calendar isn't synced this time, if it isn't.
fn left_alone(href: &str, found: &[RemoteCalendar], account: &Account, others: &[Account]) -> Option<String> {
    if !found.iter().any(|calendar| calendar.href == href) {
        return Some(format!(
            "{href}: the server doesn't list it now, so it wasn't synced; it is tried again next time"
        ));
    }
    // An event says which calendar it is from by the account's integration
    // and the calendar's path: two accounts with both the same would take
    // each other's events for their own, and hide or send them.
    let other = others.iter().find(|other| {
        other.id != account.id && other.integration == account.integration && other.calendars.get(href).is_some_and(|state| state.enabled)
    })?;
    Some(format!(
        "{href}: not synced: account {} has a calendar at the same path under the same name ({}). \
         Stop syncing one of them, or add it as an account with an --integration of its own",
        other.id, account.integration
    ))
}

/// Sync every enabled calendar of an account, saving its record after each.
///
/// # Errors
///
/// [`SyncError`] when Task's events aren't loaded, the account isn't known,
/// the server's calendars can't be listed, or the record can't be kept. A
/// calendar that fails goes in its [`Report`].
pub async fn sync_account(
    remote: &impl Remote,
    events: &impl Events,
    accounts: &impl Accounts,
    id: &AccountId,
    now: Instant,
    kept: Kept<'_>,
) -> Result<AccountReport, SyncError> {
    if !kept.loaded {
        return Err(SyncError::NotLoaded);
    }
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
        if let Some(why) = left_alone(&href, &found, &account, &accounts.list()) {
            let report = Report {
                problems: vec![why],
                ..Report::default()
            };
            done.calendars.insert(href, report);
            continue;
        }
        let state = account.calendars[&href].clone();
        let outcome = sync_calendar(remote, events, &account.integration, state, now, kept.absent).await;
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
