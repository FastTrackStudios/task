//! The syncer, over a fake server that answers in memory: no network.

use std::sync::Arc;

use caldav::{Account, AccountId, Accounts, CalendarState};
use caldav_fake::{MemoryAccounts, MemoryServer};
use event::{EventId, Events};
use event_fake::MemoryEvents;
use futures_executor::block_on;
use peer_config::{Secret, Secrets};
use peer_server::{files::SharedSecrets, sync::Syncer};
use time::{FixedZones, Instant};

use super::CaldavSyncer;

const SERVER: &str = "https://fake.test/";

fn ics(uid: &str, title: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Provider//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T000000Z\r\nDTSTART:20261214T150000Z\r\nDTEND:20261214T160000Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

struct World {
    server: MemoryServer,
    events: Arc<MemoryEvents>,
    accounts: Arc<MemoryAccounts>,
    id: AccountId,
}

fn world() -> World {
    let server = MemoryServer::new();
    let calendar = server.calendar_href("work");
    let mut state = CalendarState::new(&calendar, "Work");
    state.enabled = true;
    let accounts = Arc::new(MemoryAccounts::new());
    let id = AccountId("church".into());
    accounts
        .put(Account {
            id: id.clone(),
            name: "Church".into(),
            integration: "caldav".into(),
            server: SERVER.into(),
            username: "me".into(),
            secret_ref: "caldav/church".into(),
            calendars: [(calendar, state)].into(),
        })
        .expect("a good record");
    World {
        server,
        events: Arc::new(MemoryEvents::new()),
        accounts,
        id,
    }
}

fn syncer(world: &World, kept: bool) -> CaldavSyncer<impl Fn() -> Result<caldav_fake::Http, String> + Send + Sync + 'static, FixedZones> {
    let mut secrets = Secrets::default();
    if kept {
        secrets.set_account(
            "caldav/church",
            Secret::Basic {
                user: "me".into(),
                password: "not-a-real-password".into(),
            },
        );
    }
    let server = world.server.clone();
    CaldavSyncer::new(
        world.accounts.clone(),
        world.events.clone(),
        Arc::new(SharedSecrets::fixed(secrets)),
        move || Ok(server.http()),
        FixedZones,
    )
}

#[test]
fn the_syncer_names_the_accounts_there_are() {
    let world = world();
    assert_eq!(syncer(&world, true).accounts(), vec![world.id.clone()]);
}

#[test]
fn an_event_on_the_outside_calendar_comes_in_and_the_summary_counts_it() {
    let world = world();
    world.server.put_raw("work", "u1.ics", &ics("u1", "Council"));
    let summary = block_on(syncer(&world, true).sync(&world.id, Instant(1_797_100_000))).expect("synced");
    assert_eq!((summary.calendars, summary.created, summary.problems), (1, 1, 0), "{summary:?}");
    assert_eq!(world.events.get(EventId("u1".into())).expect("it came in").title, "Council");
}

#[test]
fn an_account_with_no_credential_kept_says_how_to_add_one_and_asks_the_server_nothing() {
    let world = world();
    let why = block_on(syncer(&world, false).sync(&world.id, Instant(1_797_100_000))).expect_err("nothing to sign in with");
    assert!(why.contains("task-peer caldav add church"), "{why}");
    assert!(world.server.requests().is_empty());
}

#[test]
fn an_account_that_is_gone_is_an_error_not_a_panic() {
    let world = world();
    let why = block_on(syncer(&world, true).sync(&AccountId("nobody".into()), Instant(1_797_100_000))).expect_err("no such account");
    assert!(why.contains("nobody"), "{why}");
}
