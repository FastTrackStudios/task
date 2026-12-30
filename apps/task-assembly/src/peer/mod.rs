//! The always-on Task peer, built.
//!
//! [`connect`] opens Task's live services over Drive (with the owner's zones:
//! the IANA database, so a weekly event keeps its hour across a change of
//! clocks, and the configured zone for an event that only says `local`) and
//! the document only the peer reads: the outside calendar accounts. [`peer`]
//! makes the routes and the three loops that run for as long as the program
//! does: the issuer's keys kept fresh, the outside calendars synced, the
//! reminder clock. It only names and wires; what each does is in
//! `peer-server`.

mod sync;
use sync::{CaldavSyncer, Held};

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use crate::{Live, Options, PersonZones, Services, live};
use architect::Traced;
use architect_mcp::Server;
use axum::Router;
use caldav::AccountsRef;
use caldav_document::AccountDocument;
use caldav_server::{Config as DavConfig, Shown, TaskStore};
use commands::{Env, mcp::Commands};
use document_items::DocumentSource;
use drive_documents::keep_copies_in;
use peer_config::{Command, Config};
use peer_server::{
    admin::{AdminError, Setting, needs_accounts, run as run_admin, system_random},
    auth::Authenticator,
    clock::{Clock, SystemClock, Watched, every, ready, tick},
    files::{FileError, SharedSecrets},
    keys::{HttpFetch, KeyCache, keep_fresh},
    router::{Parts, router},
    sync::{Syncer, describe, round, run},
};
use people::Creator;
use reminder::Rules;
use time::{Duration as Span, Instant, Zone, Zones};
use zone_database::ZoneDatabase;

/// What the peer's own part of the program is told, to say what is wrong.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the secrets file: {0}")]
    Secrets(#[from] FileError),
    #[error("the zone {0} is not one the time zone database has")]
    Zone(String),
    #[error("the issuer's keys can't be fetched from here: {0}")]
    Fetch(String),
    #[error("the outside calendars can't be reached from here: {0}")]
    Transport(String),
}

/// The peer's connection to Drive, and what is read through it.
pub struct Connection {
    pub live: Live,
    pub services: Services,
    pub accounts: AccountsRef,
}

/// Connect to the node `config` names. Returns at once, with this computer's
/// own copies; the node's changes arrive as they come.
///
/// # Errors
///
/// [`StartError::Zone`] when the configured zone isn't in the database.
pub fn connect(config: &Config, token: Option<String>) -> Result<Connection, StartError> {
    let zones = zones_of(config);
    if zones.home().is_none() {
        return Err(StartError::Zone(config.zone.clone()));
    }
    // The client's folder is one for the whole process: before connecting.
    keep_copies_in(&config.documents_dir());
    let live = live(
        Options {
            org: config.org.clone(),
            node: config.drive.node.clone(),
            token,
        },
        zones,
    );
    let source: Arc<dyn DocumentSource> = live.source();
    Ok(Connection {
        services: live.services.clone(),
        accounts: Arc::new(Traced(AccountDocument::new(source.open(caldav_document::NAME)))),
        live,
    })
}

/// The zones as the owner means them, from the one zone the settings name.
fn zones_of(config: &Config) -> PersonZones {
    PersonZones::new(Some(Zone::new(config.zone.clone())))
}

/// How often the reminder clock asks, before its first look, whether Drive's
/// node has answered for every document.
const CAUGHT_UP_POLL: Duration = Duration::from_millis(250);

/// A loop that runs for as long as the program does.
pub type Background = Pin<Box<dyn Future<Output = ()> + Send>>;

/// The routes, and what runs beside them.
pub struct Peer {
    pub router: Router,
    pub background: Vec<Background>,
}

/// What `task-peer caldav …` and `task-peer app-password …` print. The
/// account commands need a [`Connection`] (the records are Task's documents);
/// the app-password ones don't. `secret` reads standard input.
///
/// # Errors
///
/// [`AdminError`] when it can't be done.
pub fn admin(
    command: &Command,
    config: &Config,
    connection: Option<&Connection>,
    secret: impl FnOnce() -> std::io::Result<String>,
) -> Result<String, AdminError> {
    let setting = Setting {
        secrets_file: &config.credentials_file,
    };
    run_admin(
        command,
        connection.map(|connection| &connection.accounts),
        &setting,
        secret,
        system_random,
    )
}

/// `task-peer caldav sync [id]`: a round now, and what it came to.
///
/// # Errors
///
/// [`StartError`] for a secrets file that can't be read or a TLS setup that
/// can't be made.
pub async fn sync_now(config: &Config, connection: &Connection, only: Option<&str>) -> Result<String, StartError> {
    let syncer = caldav_syncer(config, connection)?;
    let mut done = round(&syncer, &SystemClock).await;
    if let Some(only) = only {
        done.retain(|(id, _)| id.0 == only);
        if done.is_empty() {
            return Ok(format!("no account {only}\n"));
        }
    }
    Ok(describe(&done))
}

/// The same, for the commands to see whether they need Drive.
pub fn needs_documents(command: &Command) -> bool {
    needs_accounts(command)
}

fn caldav_syncer(config: &Config, connection: &Connection) -> Result<impl Syncer, StartError> {
    let live = connection.live.clone();
    let held = Held {
        events: live.source().open(event_document::NAME),
        // Asked, not waited for: the round after finds them loaded.
        loaded: Box::new(move || live.wait_synced(Duration::ZERO)),
    };
    Ok(CaldavSyncer::new(
        connection.accounts.clone(),
        connection.services.events.clone(),
        Arc::new(SharedSecrets::open(&config.credentials_file)?),
        || caldav_client::ReqwestTransport::new().map_err(|why| why.to_string()),
        // A file's `local` is what the file says it is, not where the owner is.
        ZoneDatabase,
        Zone::new(config.zone.clone()),
        held,
    ))
}

/// The routes over `services`: CalDAV and MCP both act through the same
/// services every other front end does.
fn routes(config: &Config, services: &Services, auth: Arc<Authenticator>, online: Arc<dyn Fn() -> bool + Send + Sync>) -> Router {
    let zone = Zone::new(config.zone.clone());
    let store = TaskStore::new(services.events.clone(), ZoneDatabase, now)
        .shown(Shown::default())
        .floating(zone.clone());
    let dav = caldav_server::router(
        Arc::new(store),
        {
            let auth = auth.clone();
            move |credentials| auth.check(credentials)
        },
        DavConfig {
            realm: "Task".into(),
            ..DavConfig::default()
        },
    );
    let creator = Creator::new(&format!("user:{}", config.owner), &config.owner);
    let zones: Arc<dyn Zones + Send + Sync> = Arc::new(zones_of(config));
    let commands = Commands::new(
        services.into(),
        Arc::new(move || Env {
            now: now(),
            zone: zone.clone(),
            zones: zones.clone(),
            creator: creator.clone(),
        }),
    );
    router(Parts {
        org: config.org.clone(),
        dav,
        mcp: Arc::new(Server::new("task-peer", env!("CARGO_PKG_VERSION"), Arc::new(commands))),
        auth,
        web: config.web.dir.clone(),
        online,
    })
}

fn now() -> Instant {
    SystemClock.now()
}

/// The routes and loops of the peer `config` describes, over `connection`.
///
/// # Errors
///
/// [`StartError`] for a secrets file that can't be read, or a TLS setup that
/// can't be made.
pub fn peer(config: &Config, connection: &Connection) -> Result<Peer, StartError> {
    let (zone, zones) = (Zone::new(config.zone.clone()), zones_of(config));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let secrets = Arc::new(SharedSecrets::open(&config.credentials_file)?);
    let keys = Arc::new(KeyCache::from_file(&config.issuer_keys_file()));
    let auth = Arc::new(Authenticator::new(
        &config.org,
        &config.owner,
        &config.issuer,
        secrets.clone(),
        keys.clone(),
        clock.clone(),
    ));

    let live = connection.live.clone();
    let router = routes(config, &connection.services, auth, Arc::new(move || live.online()));

    let fetch = HttpFetch::new(&config.issuer).map_err(StartError::Fetch)?;
    let syncer = Arc::new(caldav_syncer(config, connection)?);
    let rules = Rules {
        event_lead: Span::minutes(config.reminders.event_lead_minutes),
        event_grace: Span::minutes(config.reminders.event_grace_minutes),
        timer_limit: Span(config.reminders.timer_limit_hours * 3600),
    };
    let watching = connection.services.clone();
    let look = move || {
        let watched = Watched {
            captures: &watching.captures,
            todos: &watching.todos,
            events: &watching.events,
            timers: &watching.timers,
            reminders: &watching.reminders,
        };
        let done = tick(&watched, now(), &zone, &zones, &rules);
        if done.raised + done.withdrawn + done.pruned > 0 || !done.refused.is_empty() {
            tracing::info!(
                reminders.raised = done.raised,
                reminders.withdrawn = done.withdrawn,
                reminders.pruned = done.pruned,
                reminders.refused = done.refused.len(),
                "the reminder clock wrote"
            );
        }
    };
    let live = connection.live.clone();
    let look_every = Duration::from_secs(config.reminders.check_every_seconds);
    let reminder_clock = async move {
        ready(CAUGHT_UP_POLL, move || live.wait_synced(Duration::ZERO)).await;
        every(look_every, look).await;
    };
    Ok(Peer {
        router,
        background: vec![
            Box::pin(keep_fresh(keys, fetch, Some(config.issuer_keys_file()))),
            Box::pin(run(syncer, clock, Duration::from_secs(config.sync.every_seconds))),
            Box::pin(reminder_clock),
        ],
    })
}

#[cfg(test)]
mod tests;
