//! The outside calendars' sync, made of the CalDAV client and the account
//! document: which accounts there are, and what signing in to each takes.

use std::sync::Arc;

use caldav::{AccountId, Accounts, AccountsRef};
use caldav_client::{HttpRemote, sync_account};
use caldav_wire::http::Transport;
use event::EventsRef;
use peer_server::{
    files::SharedSecrets,
    sync::{Summary, Syncer},
};
use time::{Instant, Zones};

/// Syncs the accounts of `accounts` into `events`, each over a transport made
/// by `transport` (a real connection, or a fake server in a test).
pub struct CaldavSyncer<F, Z> {
    accounts: AccountsRef,
    events: EventsRef,
    secrets: Arc<SharedSecrets>,
    transport: F,
    zones: Z,
}

impl<F, Z> CaldavSyncer<F, Z> {
    pub fn new(accounts: AccountsRef, events: EventsRef, secrets: Arc<SharedSecrets>, transport: F, zones: Z) -> CaldavSyncer<F, Z> {
        CaldavSyncer {
            accounts,
            events,
            secrets,
            transport,
            zones,
        }
    }
}

impl<T, F, Z> Syncer for CaldavSyncer<F, Z>
where
    T: Transport + 'static,
    F: Fn() -> Result<T, String> + Send + Sync + 'static,
    Z: Zones + Clone + Send + Sync + 'static,
{
    fn accounts(&self) -> Vec<AccountId> {
        self.accounts.list().into_iter().map(|account| account.id).collect()
    }

    async fn sync(&self, id: &AccountId, now: Instant) -> Result<Summary, String> {
        let account = self.accounts.get(id.clone()).ok_or_else(|| format!("no account {id}"))?;
        let credentials = self
            .secrets
            .current()
            .credentials(&account.secret_ref)
            .ok_or_else(|| format!("no credential is kept for {id} (task-peer caldav add {id} …)"))?;
        let remote = HttpRemote::with_zones(
            (self.transport)()?,
            &account.server,
            &credentials,
            &account.integration,
            self.zones.clone(),
        );
        let report = sync_account(&remote, &self.events, &self.accounts, id, now)
            .await
            .map_err(|why| why.to_string())?;
        let mut summary = Summary {
            calendars: report.calendars.len(),
            stopped: report.stopped.map(|why| why.to_string()),
            ..Summary::default()
        };
        for each in report.calendars.values() {
            summary.created += each.created;
            summary.updated += each.updated;
            summary.pushed += each.pushed;
            summary.deleted += each.deleted + each.tombstoned;
            summary.conflicts += each.conflicts.len();
            summary.problems += each.problems.len();
        }
        Ok(summary)
    }
}
