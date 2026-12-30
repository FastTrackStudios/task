//! The syncer, over a fake server that answers in memory: no network.

use std::sync::Arc;

use caldav::{Account, AccountId, Accounts, CalendarState};
use caldav_fake::{MemoryAccounts, MemoryServer};
use document_items::Document;
use event::{EventAction, EventId, Events, EventsRef, Scope};
use event_document::EventDocument;
use event_fake::MemoryEvents;
use futures_executor::block_on;
use peer_config::{Secret, Secrets};
use peer_server::{files::SharedSecrets, sync::Syncer};
use time::{FixedZones, Instant, Zone};

use super::{CaldavSyncer, Held};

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

fn held(events: Document, loaded: bool) -> Held {
    Held {
        events,
        loaded: Box::new(move || loaded),
    }
}

fn syncer(world: &World, kept: bool) -> CaldavSyncer<impl Fn() -> Result<caldav_fake::Http, String> + Send + Sync + 'static, FixedZones> {
    syncer_over(world, world.events.clone(), held(Document::local(), true), kept)
}

/// The syncer over other events than the world's own.
fn syncer_over(
    world: &World,
    events: EventsRef,
    held: Held,
    kept: bool,
) -> CaldavSyncer<impl Fn() -> Result<caldav_fake::Http, String> + Send + Sync + 'static, FixedZones> {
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
        events,
        Arc::new(SharedSecrets::fixed(secrets)),
        move || Ok(server.http()),
        FixedZones,
        Zone::utc(),
        held,
    )
}

#[test]
fn an_event_deleted_here_is_removed_there_and_one_a_new_computer_has_not_got_is_not() {
    let world = world();
    world.server.put_raw("work", "u1.ics", &ics("u1", "Council"));
    world.server.put_raw("work", "u2.ics", &ics("u2", "Rehearsal"));
    let document = Document::local();
    let events = Arc::new(EventDocument::new(document.clone()));
    let here = syncer_over(&world, events.clone(), held(document, true), true);
    assert_eq!(block_on(here.sync(&world.id, Instant(1_797_100_000))).expect("synced").created, 2);
    events
        .execute(EventAction::Delete {
            id: EventId("u1".into()),
            scope: Scope::All,
            occurrence: None,
        })
        .expect("deleted");
    assert_eq!(block_on(here.sync(&world.id, Instant(1_797_100_300))).expect("synced").deleted, 1);
    assert_eq!(world.server.names("work"), ["u2.ics"]);

    // The same account, over events that lost u2 without anyone deleting it.
    let empty = Document::local();
    let events = Arc::new(EventDocument::new(empty.clone()));
    let new = syncer_over(&world, events, held(empty, true), true);
    let summary = block_on(new.sync(&world.id, Instant(1_797_100_600))).expect("synced");
    assert_eq!((summary.deleted, summary.said.len()), (0, 1), "{summary:?}");
    assert_eq!(world.server.names("work"), ["u2.ics"]);
}

#[test]
fn nothing_is_asked_of_the_server_until_tasks_documents_are_loaded() {
    let world = world();
    let loading = syncer_over(&world, world.events.clone(), held(Document::local(), false), true);
    let why = block_on(loading.sync(&world.id, Instant(1_797_100_000))).expect_err("not yet");
    assert!(why.contains("loaded"), "{why}");
    assert!(world.server.requests().is_empty());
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

// ── the routes, with the real CalDAV server over the real services ───────

mod routes {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use document_items::MemoryDocuments;
    use event::{Event, EventAction, Recurrence};
    use peer_server::{
        auth::Authenticator,
        clock::{Clock, SystemClock},
        files::SharedSecrets,
        keys::KeyCache,
    };
    use time::{Duration, Offset, When, Zone, Zoned};
    use tower::ServiceExt;

    use super::*;
    use crate::{
        Services, build, build_with_zones,
        peer::{routes, zones_of},
    };

    const PASSWORD: &str = "phone-secret-pass";

    fn settings(zone: &str) -> peer_config::Config {
        peer_config::Config::parse(&format!("zone = \"{zone}\"\n"), &Default::default()).expect("settings")
    }

    fn app() -> axum::Router {
        app_over(&settings("Europe/London"), &crate::in_memory())
    }

    fn app_over(config: &peer_config::Config, services: &Services) -> axum::Router {
        let mut secrets = Secrets::default();
        secrets.add_app_password("iphone", PASSWORD).expect("added");
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let auth = Authenticator::new(
            &config.org,
            &config.owner,
            &config.issuer,
            Arc::new(SharedSecrets::fixed(secrets)),
            Arc::new(KeyCache::new()),
            clock,
        );
        routes(config, services, Arc::new(auth), Arc::new(|| true))
    }

    fn basic(password: &str) -> String {
        // "me:<password>", base64 by hand: this is a test of the routes, not of encoding.
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes = format!("me:{password}").into_bytes();
        let mut out = String::from("Basic ");
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0_u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    async fn send(app: &axum::Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
        let reply = app.clone().oneshot(request).await.expect("infallible");
        let (status, headers) = (reply.status(), reply.headers().clone());
        let body = to_bytes(reply.into_body(), usize::MAX).await.expect("a body");
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    fn propfind(path: &str, authorization: Option<&str>, property: &str) -> Request<Body> {
        let mut request = Request::builder()
            .method("PROPFIND")
            .uri(path)
            .header("Depth", "0")
            .header("Content-Type", "text/xml");
        if let Some(authorization) = authorization {
            request = request.header("Authorization", authorization);
        }
        request
            .body(Body::from(format!(
                r#"<?xml version="1.0"?><A:propfind xmlns:A="DAV:" xmlns:B="urn:ietf:params:xml:ns:caldav"><A:prop>{property}</A:prop></A:propfind>"#
            )))
            .expect("a request")
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
    }

    #[test]
    fn a_phone_given_only_the_host_or_the_well_known_address_is_sent_to_the_calendars_before_sign_in() {
        runtime().block_on(async {
            let app = app();
            let (status, headers, _) = send(
                &app,
                Request::builder()
                    .uri("/.well-known/caldav")
                    .body(Body::empty())
                    .expect("a request"),
            )
            .await;
            assert_eq!(
                (status, headers["location"].to_str().expect("text")),
                (StatusCode::MOVED_PERMANENTLY, "/dav/")
            );
            let (status, headers, _) = send(&app, propfind("/", None, "<A:current-user-principal/>")).await;
            assert_eq!(
                (status, headers["location"].to_str().expect("text")),
                (StatusCode::MOVED_PERMANENTLY, "/dav/")
            );
        });
    }

    #[test]
    fn no_sign_in_or_a_wrong_password_is_challenged_and_the_app_password_discovers_the_calendar() {
        runtime().block_on(async {
            let app = app();
            let (status, headers, _) = send(&app, propfind("/dav/", None, "<A:current-user-principal/>")).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            assert!(
                headers["www-authenticate"]
                    .to_str()
                    .expect("text")
                    .starts_with("Basic realm=\"Task\"")
            );
            let (status, ..) = send(&app, propfind("/dav/", Some(&basic("wrong")), "<A:current-user-principal/>")).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);

            let good = basic(PASSWORD);
            let (status, _, body) = send(&app, propfind("/dav/", Some(&good), "<A:current-user-principal/>")).await;
            assert_eq!(status.as_u16(), 207, "{body}");
            assert!(body.contains("/dav/principals/me/"), "{body}");
            let (status, _, body) = send(&app, propfind("/dav/principals/me/", Some(&good), "<B:calendar-home-set/>")).await;
            assert_eq!(status.as_u16(), 207, "{body}");
            assert!(body.contains("/dav/calendars/me/"), "{body}");
        });
    }

    /// Tuesdays at 19:00 from 15 December, stamped as the app did before it
    /// knew its device's zone by name: `local`, five hours behind UTC.
    fn stamped_local() -> Event {
        let start = Zoned::new(
            Instant::parse_rfc3339("2026-12-16T00:00:00Z").expect("a time"),
            Zone::new("local"),
            Offset::hours_minutes(-5, 0),
        );
        let when = When::Timed {
            end: start.plus(Duration::hours(1)),
            start,
        };
        let mut event = Event::new("rehearsal", "Rehearsal", when);
        event.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
        event
    }

    #[test]
    fn a_file_whose_local_is_another_citys_is_read_by_the_file() {
        let config = settings("America/New_York");
        let services = build_with_zones(Arc::new(MemoryDocuments::new()), zones_of(&config));
        // Nine hours ahead of UTC, says the file.
        let file = [
            "BEGIN:VCALENDAR",
            "VERSION:2.0",
            "PRODID:-//FastTrackStudios//Task//EN",
            "BEGIN:VTIMEZONE",
            "TZID:local",
            "BEGIN:STANDARD",
            "DTSTART:19700101T000000",
            "TZOFFSETFROM:+0900",
            "TZOFFSETTO:+0900",
            "END:STANDARD",
            "END:VTIMEZONE",
            "BEGIN:VEVENT",
            "UID:rehearsal",
            "DTSTAMP:20261201T000000Z",
            "DTSTART;TZID=local:20261216T090000",
            "DTEND;TZID=local:20261216T100000",
            "SUMMARY:Rehearsal",
            "END:VEVENT",
            "END:VCALENDAR",
            "",
        ]
        .join("\r\n");
        runtime().block_on(async {
            let put = Request::builder()
                .method("PUT")
                .uri("/dav/calendars/me/task/rehearsal.ics")
                .header("Authorization", basic(PASSWORD))
                .header("Content-Type", "text/calendar")
                .body(Body::from(file))
                .expect("a request");
            let (status, _, body) = send(&app_over(&config, &services), put).await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
        });
        let event = services.events.get(event::EventId("rehearsal".into())).expect("it was kept");
        let When::Timed { start, .. } = &event.when else {
            panic!("it has an hour")
        };
        assert_eq!(start.instant, Instant::parse_rfc3339("2026-12-16T00:00:00Z").expect("a time"));
    }

    #[test]
    fn a_phone_is_told_the_owners_zone_for_an_event_an_older_app_stamped_local() {
        let documents = Arc::new(MemoryDocuments::new());
        // Stored by an app that knew no zone by name.
        build(documents.clone())
            .events
            .execute(EventAction::Add { event: stamped_local() })
            .expect("added");
        let config = settings("America/New_York");
        let services = build_with_zones(documents, zones_of(&config));
        runtime().block_on(async {
            let get = Request::builder()
                .uri("/dav/calendars/me/task/rehearsal.ics")
                .header("Authorization", basic(PASSWORD))
                .body(Body::empty())
                .expect("a request");
            let (status, _, body) = send(&app_over(&config, &services), get).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(body.contains("DTSTART;TZID=America/New_York:20261215T190000"), "{body}");
            assert!(!body.contains("TZID=local"), "{body}");
            assert!(
                body.contains("TZOFFSETTO:-0400"),
                "the phone is told when the clocks change: {body}"
            );
        });
    }

    #[test]
    fn mcp_over_http_lists_the_same_tools_as_task_mcp_behind_the_same_sign_in() {
        runtime().block_on(async {
            let app = app();
            let post = |authorization: Option<&str>, session: Option<&str>, body: &str| {
                let mut request = Request::builder().method("POST").uri("/mcp").header("Content-Type", "application/json");
                if let Some(authorization) = authorization {
                    request = request.header("Authorization", authorization);
                }
                if let Some(session) = session {
                    request = request.header("Mcp-Session-Id", session);
                }
                request.body(Body::from(body.to_string())).expect("a request")
            };
            let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
            assert_eq!(send(&app, post(None, None, initialize)).await.0, StatusCode::UNAUTHORIZED);
            let authorization = basic(PASSWORD);
            let (status, headers, body) = send(&app, post(Some(&authorization), None, initialize)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let session = headers["mcp-session-id"].to_str().expect("text").to_string();
            let (status, _, body) = send(
                &app,
                post(Some(&authorization), Some(&session), r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(body.contains("task_inbox") && body.contains("task_capture"), "{body}");
        });
    }
}
