//! The outside calendars' sync, made of the CalDAV client and the account
//! document: which accounts there are, and what signing in to each takes.

use std::sync::Arc;

use caldav::{AccountId, Accounts, AccountsRef, sync::Absent};
use caldav_client::{HttpRemote, Kept, sync_account};
use caldav_wire::http::Transport;
use document_items::Document;
use event::{EventId, EventsRef};
use peer_server::{
    files::SharedSecrets,
    sync::{Summary, Syncer},
};
use time::{Instant, Zone, Zones};

/// The root map of the events' document: one entry to an event, by its id
/// (`event-document`'s layout).
const EVENTS: &str = "events";

/// The document Task's events are in, and whether all of it is here. A sync
/// removes an event from an outside calendar only on its word.
pub struct Held {
    pub events: Document,
    pub loaded: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Held {
    /// Why an event that isn't in the calendar isn't: the document remembers
    /// who removed an entry, and has no trace of one it never had.
    fn absent(&self, id: &EventId) -> Absent {
        let events = self.events.doc.get_map(EVENTS);
        if events.get(&id.0).is_some() {
            Absent::Unreadable
        } else if events.get_last_editor(&id.0).is_some() {
            Absent::Deleted
        } else {
            Absent::Unknown
        }
    }
}

/// Syncs the accounts of `accounts` into `events`, each over a transport made
/// by `transport` (a real connection, or a fake server in a test).
pub struct CaldavSyncer<F, Z> {
    accounts: AccountsRef,
    events: EventsRef,
    secrets: Arc<SharedSecrets>,
    transport: F,
    zones: Z,
    owners: Zone,
    held: Held,
}

impl<F, Z> CaldavSyncer<F, Z> {
    /// `owners` is the zone of the person the calendars are of: a time that
    /// names no zone is in it.
    pub fn new(
        accounts: AccountsRef,
        events: EventsRef,
        secrets: Arc<SharedSecrets>,
        transport: F,
        zones: Z,
        owners: Zone,
        held: Held,
    ) -> CaldavSyncer<F, Z> {
        CaldavSyncer {
            accounts,
            events,
            secrets,
            transport,
            zones,
            owners,
            held,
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
            self.owners.clone(),
        );
        let absent = |id: &EventId| self.held.absent(id);
        let kept = Kept {
            loaded: (self.held.loaded)(),
            absent: &absent,
        };
        let report = sync_account(&remote, &self.events, &self.accounts, id, now, kept)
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
            summary.said.extend(each.problems.iter().cloned());
        }
        Ok(summary)
    }
}
