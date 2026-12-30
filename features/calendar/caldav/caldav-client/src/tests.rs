//! The client against recorded answers (a tape per provider's shape) and
//! against the fake server over its HTTP face. No sockets.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use caldav::{
    Account, AccountId, Accounts, CalendarState, Credentials, Outgoing, Remote, RemoteError, Since,
    sync::{Absent, Report, resource_href},
};
use caldav_fake::{MemoryAccounts, MemoryServer};
use caldav_wire::http::{Request, Response, Transport, TransportError};
use event::{Change, Event, EventAction, EventId, Events, Outside, Scope};
use event_fake::MemoryEvents;
use futures_executor::block_on;
use time::{Date, FixedZones, Instant, When, Zone, Zoned};

use crate::{AccountReport, HttpRemote, Kept, SyncError};

// ── a tape: answers recorded in the shape a provider gives ──────────────

struct Step {
    method: &'static str,
    url: &'static str,
    answer: Response,
}

#[derive(Clone, Default)]
struct Tape {
    script: Arc<Mutex<VecDeque<Step>>>,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl Tape {
    fn new(steps: Vec<(&'static str, &'static str, Response)>) -> Tape {
        let script = steps
            .into_iter()
            .map(|(method, url, answer)| Step { method, url, answer })
            .collect();
        Tape {
            script: Arc::new(Mutex::new(script)),
            seen: Arc::default(),
        }
    }

    fn seen(&self) -> Vec<Request> {
        self.seen.lock().expect("held briefly").clone()
    }

    fn left(&self) -> usize {
        self.script.lock().expect("held briefly").len()
    }
}

impl Transport for Tape {
    async fn send(&self, request: Request) -> Result<Response, TransportError> {
        self.seen.lock().expect("held briefly").push(request.clone());
        let step = self.script.lock().expect("held briefly").pop_front();
        let step = step.unwrap_or_else(|| panic!("a request the tape has no answer for: {} {}", request.method, request.url));
        assert_eq!(request.method, step.method, "{}", request.url);
        assert_eq!(request.url, step.url, "the {} the tape expected", step.method);
        Ok(step.answer)
    }
}

fn multistatus(inner: &str) -> Response {
    Response::new(207).with_body(
        "application/xml; charset=utf-8",
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:CS=\"http://calendarserver.org/ns/\" xmlns:A=\"http://apple.com/ns/ical/\" xmlns:I=\"http://apple.com/ns/ical/\">{inner}</D:multistatus>"
        ),
    )
}

fn found(href: &str, props: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

fn gone(href: &str) -> String {
    format!("<D:response><D:href>{href}</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>")
}

fn ics(uid: &str, title: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Provider//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T000000Z\r\nDTSTART:20261214T150000Z\r\nDTEND:20261214T160000Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

fn with_data(href: &str, etag: &str, text: &str) -> String {
    found(
        href,
        &format!("<D:getetag>{etag}</D:getetag><C:calendar-data><![CDATA[{text}]]></C:calendar-data>"),
    )
}

fn basic() -> Credentials {
    Credentials::Basic {
        user: "me".into(),
        password: "not-a-real-password".into(),
    }
}

fn remote(tape: &Tape, server: &str) -> HttpRemote<Tape> {
    HttpRemote::new(tape.clone(), server, &basic(), "caldav")
}

// ── discovery ───────────────────────────────────────────────────────────

#[test]
fn icloud_shaped_discovery_follows_the_home_set_to_its_own_host() {
    let tape = Tape::new(vec![
        ("PROPFIND", "https://caldav.icloud.test/.well-known/caldav", Response::new(301).with_header("Location", "https://caldav.icloud.test/")),
        (
            "PROPFIND",
            "https://caldav.icloud.test/",
            multistatus(&found("/", "<D:current-user-principal><D:href>/1234/principal/</D:href></D:current-user-principal>")),
        ),
        (
            "PROPFIND",
            "https://caldav.icloud.test/1234/principal/",
            multistatus(&found("/1234/principal/", "<C:calendar-home-set><D:href>https://p01-caldav.icloud.test:443/1234/calendars/</D:href></C:calendar-home-set>")),
        ),
        (
            "PROPFIND",
            "https://p01-caldav.icloud.test:443/1234/calendars/",
            multistatus(&[
                found("/1234/calendars/", "<D:resourcetype><D:collection/></D:resourcetype><D:displayname>Calendar Home</D:displayname>"),
                found(
                    "/1234/calendars/home/",
                    "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Home</D:displayname><CS:getctag>FT=-@RU=a1</CS:getctag><A:calendar-color>#1BADF8FF</A:calendar-color><C:supported-calendar-component-set><C:comp name=\"VEVENT\"/><C:comp name=\"VTODO\"/></C:supported-calendar-component-set><D:current-user-privilege-set><D:privilege><D:all/></D:privilege></D:current-user-privilege-set>",
                ),
                found(
                    "/1234/calendars/reminders/",
                    "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Reminders</D:displayname><C:supported-calendar-component-set><C:comp name=\"VTODO\"/></C:supported-calendar-component-set>",
                ),
                found("/1234/calendars/inbox/", "<D:resourcetype><D:collection/><C:schedule-inbox/></D:resourcetype>"),
                found(
                    "/1234/calendars/shared/",
                    "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Family</D:displayname><C:supported-calendar-component-set><C:comp name=\"VEVENT\"/></C:supported-calendar-component-set><D:current-user-privilege-set><D:privilege><D:read/></D:privilege></D:current-user-privilege-set>",
                ),
            ].concat()),
        ),
    ]);
    let calendars = block_on(remote(&tape, "https://caldav.icloud.test/").calendars()).expect("discovery works");
    assert_eq!(calendars.len(), 2, "the reminders list and the inbox are not calendars of events");
    assert_eq!(
        (
            calendars[0].href.as_str(),
            calendars[0].name.as_str(),
            calendars[0].color.as_deref(),
            calendars[0].ctag.as_deref(),
            calendars[0].writable
        ),
        ("/1234/calendars/home/", "Home", Some("#1BADF8FF"), Some("FT=-@RU=a1"), true)
    );
    assert_eq!(
        (calendars[1].name.as_str(), calendars[1].writable),
        ("Family", false),
        "a calendar shared to read is told so"
    );
    assert_eq!(tape.left(), 0);
    let auth = |at: usize| tape.seen()[at].header("Authorization").map(str::to_string);
    assert!(
        auth(3).is_some_and(|value| value.starts_with("Basic ")),
        "the host the server's own home-set names gets the credentials"
    );
    assert_eq!(tape.seen()[1].header("Depth"), Some("0"));
    assert_eq!(tape.seen()[3].header("Depth"), Some("1"));
}

#[test]
fn a_redirect_to_another_host_does_not_take_the_credentials_along() {
    let tape = Tape::new(vec![
        (
            "PROPFIND",
            "https://caldav.example.test/.well-known/caldav",
            Response::new(301).with_header("Location", "https://elsewhere.test/dav/"),
        ),
        ("PROPFIND", "https://elsewhere.test/dav/", Response::new(401)),
        ("PROPFIND", "https://caldav.example.test/", Response::new(401)),
    ]);
    let why = block_on(remote(&tape, "caldav.example.test").calendars()).expect_err("refused");
    assert_eq!(why, RemoteError::Unauthorized);
    let seen = tape.seen();
    assert!(seen[0].header("Authorization").is_some());
    assert!(
        seen[1].header("Authorization").is_none(),
        "it was sent where the server did not name"
    );
}

#[test]
fn a_server_address_with_a_path_is_asked_first_and_a_bearer_token_is_sent_as_one() {
    let tape = Tape::new(vec![
        (
            "PROPFIND",
            "https://apidata.test/caldav/v2/me%40example.test/events",
            multistatus(&found(
                "/caldav/v2/me%40example.test/events",
                "<C:calendar-home-set><D:href>/caldav/v2/me%40example.test/</D:href></C:calendar-home-set>",
            )),
        ),
        (
            "PROPFIND",
            "https://apidata.test/caldav/v2/me%40example.test/",
            multistatus(&found(
                "/caldav/v2/me%40example.test/events/",
                "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>me@example.test</D:displayname><D:sync-token>http://sync/1</D:sync-token>",
            )),
        ),
    ]);
    let google = HttpRemote::new(
        tape.clone(),
        "https://apidata.test/caldav/v2/me%40example.test/events",
        &Credentials::Bearer { token: "tok-1".into() },
        "google",
    );
    let calendars = block_on(google.calendars()).expect("found");
    assert_eq!(calendars[0].sync_token.as_deref(), Some("http://sync/1"));
    assert_eq!(calendars[0].href, "/caldav/v2/me%40example.test/events/");
    assert_eq!(tape.seen()[0].header("Authorization"), Some("Bearer tok-1"));
    assert!(
        !format!("{google:?}").contains("tok-1"),
        "what it shows of itself leaves the token out"
    );
}

#[test]
fn the_credentials_are_not_in_what_it_shows() {
    let tape = Tape::default();
    let shown = format!("{:?}", remote(&tape, "https://caldav.example.test/"));
    assert!(!shown.contains("not-a-real-password") && !shown.contains("bm90LWE"), "{shown}");
}

// ── pulling ─────────────────────────────────────────────────────────────

const CAL: &str = "/dav/c/";

fn ctag_answer(ctag: &str) -> Response {
    multistatus(&found(CAL, &format!("<CS:getctag>{ctag}</CS:getctag>")))
}

#[test]
fn a_pull_by_sync_token_fetches_only_what_changed_and_says_what_went() {
    let tape = Tape::new(vec![
        ("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("c9")),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}{}{}<D:sync-token>http://sabre.example/sync/9</D:sync-token>",
                found("/dav/c/a.ics", "<D:getetag>\"2\"</D:getetag>"),
                gone("/dav/c/b.ics"),
                found("/dav/c/echo.ics", "<D:getetag>\"5\"</D:getetag>"),
            )),
        ),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&with_data("/dav/c/a.ics", "\"2\"", &ics("a", "Council"))),
        ),
    ]);
    let since = Since {
        sync_token: Some("http://sabre.example/sync/8".into()),
        ctag: Some("c8".into()),
        known: [
            ("/dav/c/b.ics".to_string(), "\"1\"".to_string()),
            ("/dav/c/echo.ics".to_string(), "\"5\"".to_string()),
        ]
        .into(),
    };
    let pulled = block_on(remote(&tape, "https://caldav.example.test/").pull(CAL.into(), since)).expect("pulled");
    assert_eq!(pulled.changed.len(), 1, "our own write coming back is not fetched again");
    assert_eq!(
        (pulled.changed[0].href.as_str(), pulled.changed[0].etag.as_str()),
        ("/dav/c/a.ics", "\"2\"")
    );
    assert_eq!(pulled.changed[0].events[0].title, "Council");
    let outside = pulled.changed[0].events[0].outside.as_ref().expect("it says where it is from");
    assert_eq!(
        (outside.integration.as_str(), outside.calendar.as_str(), outside.href.as_str()),
        ("caldav", CAL, "/dav/c/a.ics")
    );
    assert_eq!(pulled.removed, ["/dav/c/b.ics"]);
    assert_eq!(pulled.sync_token.as_deref(), Some("http://sabre.example/sync/9"));
    assert_eq!(pulled.ctag.as_deref(), Some("c9"));
    let multiget = String::from_utf8(tape.seen()[2].body.clone()).expect("text");
    assert!(multiget.contains("a.ics") && !multiget.contains("echo.ics"), "{multiget}");
    assert_eq!(tape.seen()[1].header("Depth"), Some("0"));
}

#[test]
fn a_token_the_server_forgot_means_listing_everything_and_comparing() {
    let forgotten = Response::new(403).with_body("application/xml", "<D:error xmlns:D=\"DAV:\"><D:valid-sync-token/></D:error>");
    let tape = Tape::new(vec![
        ("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("c9")),
        ("REPORT", "https://caldav.example.test/dav/c/", forgotten),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}{}<D:sync-token>http://sabre.example/sync/20</D:sync-token>",
                found("/dav/c/kept.ics", "<D:getetag>\"1\"</D:getetag>"),
                found("/dav/c/new.ics", "<D:getetag>\"7\"</D:getetag>"),
            )),
        ),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&with_data("/dav/c/new.ics", "\"7\"", &ics("new", "Fresh"))),
        ),
    ]);
    let since = Since {
        sync_token: Some("http://sabre.example/sync/8".into()),
        ctag: None,
        known: [
            ("/dav/c/kept.ics".to_string(), "\"1\"".to_string()),
            ("/dav/c/lost.ics".to_string(), "\"3\"".to_string()),
        ]
        .into(),
    };
    let pulled = block_on(remote(&tape, "https://caldav.example.test/").pull(CAL.into(), since)).expect("pulled");
    assert_eq!(
        pulled.changed.iter().map(|r| r.href.as_str()).collect::<Vec<_>>(),
        ["/dav/c/new.ics"]
    );
    assert_eq!(
        pulled.removed,
        ["/dav/c/lost.ics"],
        "what we had and the full listing lacks is gone"
    );
    assert_eq!(
        pulled.sync_token.as_deref(),
        Some("http://sabre.example/sync/20"),
        "and the fresh token is kept"
    );
}

#[test]
fn a_server_that_cannot_list_changes_is_asked_for_its_ctag_then_its_etags() {
    // Nothing happened: one request.
    let quiet = Tape::new(vec![("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("same"))]);
    let since = Since {
        sync_token: None,
        ctag: Some("same".into()),
        known: [("/dav/c/a.ics".to_string(), "\"1\"".to_string())].into(),
    };
    let pulled = block_on(remote(&quiet, "https://caldav.example.test/").pull(CAL.into(), since.clone())).expect("pulled");
    assert!(pulled.changed.is_empty() && pulled.removed.is_empty());
    assert_eq!(pulled.ctag.as_deref(), Some("same"));

    // Something did: no sync-collection (501), so a listing of ETags.
    let busy = Tape::new(vec![
        ("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("next")),
        ("REPORT", "https://caldav.example.test/dav/c/", Response::new(501)),
        (
            "PROPFIND",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}{}{}",
                found(CAL, "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>"),
                found("/dav/c/a.ics", "<D:resourcetype/><D:getetag>\"2\"</D:getetag>"),
                found("/dav/c/z.ics", "<D:resourcetype/><D:getetag>\"1\"</D:getetag>"),
            )),
        ),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            // A server that answers a multiget with only one of two: the other is fetched by itself.
            multistatus(&with_data("/dav/c/a.ics", "\"2\"", &ics("a", "Changed"))),
        ),
        (
            "GET",
            "https://caldav.example.test/dav/c/z.ics",
            Response::new(200)
                .with_header("ETag", "\"1\"")
                .with_body("text/calendar", ics("z", "Plain")),
        ),
    ]);
    let pulled = block_on(remote(&busy, "https://caldav.example.test/").pull(
        CAL.into(),
        Since {
            sync_token: None,
            ctag: Some("old".into()),
            known: [("/dav/c/a.ics".to_string(), "\"1\"".to_string())].into(),
        },
    ))
    .expect("pulled");
    assert_eq!(
        pulled.changed.iter().map(|r| r.events[0].title.as_str()).collect::<Vec<_>>(),
        ["Changed", "Plain"]
    );
    assert_eq!((pulled.sync_token, pulled.ctag.as_deref()), (None, Some("next")));
    assert_eq!(busy.left(), 0);
}

#[test]
fn a_path_the_server_spells_another_way_is_not_an_event_gone_and_another_come() {
    let tape = Tape::new(vec![
        ("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("c2")),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}<D:sync-token>t2</D:sync-token>",
                found("/dav/c/u1%40example.test.ics", "<D:getetag>\"1\"</D:getetag>")
            )),
        ),
    ]);
    let since = Since {
        sync_token: None,
        ctag: None,
        known: [("/dav/c/u1@example.test.ics".to_string(), "\"1\"".to_string())].into(),
    };
    let pulled = block_on(remote(&tape, "https://caldav.example.test/").pull(CAL.into(), since)).expect("pulled");
    assert!(pulled.changed.is_empty() && pulled.removed.is_empty(), "{pulled:?}");
}

#[test]
fn what_is_not_an_event_is_left_alone_and_named() {
    let tape = Tape::new(vec![
        ("PROPFIND", "https://caldav.example.test/dav/c/", ctag_answer("c1")),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}{}<D:sync-token>t1</D:sync-token>",
                found("/dav/c/ok.ics", "<D:getetag>\"1\"</D:getetag>"),
                found("/dav/c/odd.ics", "<D:getetag>\"1\"</D:getetag>")
            )),
        ),
        (
            "REPORT",
            "https://caldav.example.test/dav/c/",
            multistatus(&format!(
                "{}{}",
                with_data("/dav/c/ok.ics", "\"1\"", &ics("ok", "Fine")),
                with_data(
                    "/dav/c/odd.ics",
                    "\"1\"",
                    "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:t\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
                )
            )),
        ),
    ]);
    let pulled = block_on(remote(&tape, "https://caldav.example.test/").pull(CAL.into(), Since::everything())).expect("pulled");
    assert_eq!(pulled.changed.len(), 1);
    assert_eq!(pulled.unreadable.len(), 1);
    assert_eq!(pulled.unreadable[0].0, "/dav/c/odd.ics");
}

// ── writing ─────────────────────────────────────────────────────────────

fn outgoing(etag: Option<&str>, href: Option<&str>) -> Outgoing {
    let mut event = Event::new(
        "u1",
        "Council",
        When::Timed {
            start: Zoned::utc(Instant(1_797_000_000)),
            end: Zoned::utc(Instant(1_797_003_600)),
        },
    );
    event.outside = Some(Outside {
        integration: "caldav".into(),
        calendar: CAL.into(),
        href: String::new(),
        etag: None,
        uid: "u1".into(),
        extra: Vec::new(),
    });
    Outgoing {
        href: href.map(str::to_string),
        etag: etag.map(str::to_string),
        events: vec![event],
    }
}

#[test]
fn a_new_resource_is_put_where_it_must_not_exist_and_read_back_if_no_etag_is_given() {
    let tape = Tape::new(vec![
        ("PUT", "https://caldav.example.test/dav/c/u1.ics", Response::new(201)),
        (
            "GET",
            "https://caldav.example.test/dav/c/u1.ics",
            Response::new(200)
                .with_header("ETag", "\"abc\"")
                .with_body("text/calendar", ics("u1", "Council")),
        ),
    ]);
    let stored = block_on(remote(&tape, "https://caldav.example.test/").push(CAL.into(), outgoing(None, None))).expect("stored");
    assert_eq!((stored.href.as_str(), stored.etag.as_str()), ("/dav/c/u1.ics", "\"abc\""));
    assert!(
        stored.kept.is_some_and(|kept| kept.events[0].title == "Council"),
        "what the server made of it is told"
    );
    let put = &tape.seen()[0];
    assert_eq!(put.header("If-None-Match"), Some("*"));
    assert_eq!(put.header("If-Match"), None);
    assert!(put.header("Content-Type").is_some_and(|kind| kind.starts_with("text/calendar")));
    let body = String::from_utf8(put.body.clone()).expect("text");
    assert!(
        body.starts_with("BEGIN:VCALENDAR") && body.contains("UID:u1") && body.contains("SUMMARY:Council"),
        "{body}"
    );
    assert_eq!(
        resource_href(CAL, "u1"),
        "/dav/c/u1.ics",
        "the name the fake and this client agree on"
    );
}

#[test]
fn a_changed_resource_is_put_at_the_version_held_and_a_412_is_the_servers_no() {
    let tape = Tape::new(vec![("PUT", "https://caldav.example.test/dav/c/u1.ics", Response::new(412))]);
    let why = block_on(remote(&tape, "https://caldav.example.test/").push(CAL.into(), outgoing(Some("\"1\""), Some("/dav/c/u1.ics"))))
        .expect_err("refused");
    assert_eq!(why, RemoteError::PreconditionFailed);
    assert_eq!(tape.seen()[0].header("If-Match"), Some("\"1\""));
}

#[test]
fn a_weak_version_is_checked_first_and_sent_as_the_strong_one_it_was_made_of() {
    let tape = Tape::new(vec![
        (
            "PROPFIND",
            "https://caldav.example.test/dav/c/u1.ics",
            multistatus(&found("/dav/c/u1.ics", "<D:getetag>W/\"5\"</D:getetag>")),
        ),
        (
            "PUT",
            "https://caldav.example.test/dav/c/u1.ics",
            Response::new(204).with_header("ETag", "W/\"6\""),
        ),
        (
            "PROPFIND",
            "https://caldav.example.test/dav/c/u1.ics",
            multistatus(&found("/dav/c/u1.ics", "<D:getetag>W/\"7\"</D:getetag>")),
        ),
    ]);
    let remote = remote(&tape, "https://caldav.example.test/");
    let push = |etag: &str| block_on(remote.push(CAL.into(), outgoing(Some(etag), Some("/dav/c/u1.ics"))));
    assert_eq!(push("W/\"5\"").map(|stored| stored.etag), Ok("W/\"6\"".to_string()));
    assert_eq!(tape.seen()[1].header("If-Match"), Some("\"5\""));
    // Someone else wrote since: nothing is sent.
    assert_eq!(push("W/\"6\""), Err(RemoteError::PreconditionFailed));
    assert_eq!(tape.left(), 0);
}

#[test]
fn removal_is_at_a_version_and_the_servers_refusals_are_told_apart() {
    let tape = Tape::new(vec![
        ("DELETE", "https://caldav.example.test/dav/c/u1.ics", Response::new(204)),
        ("DELETE", "https://caldav.example.test/dav/c/u2.ics", Response::new(412)),
        ("DELETE", "https://caldav.example.test/dav/c/u3.ics", Response::new(404)),
        (
            "DELETE",
            "https://caldav.example.test/dav/c/u4.ics",
            Response::new(403).with_body(
                "application/xml",
                "<D:error xmlns:D=\"DAV:\"><D:responsedescription>read only</D:responsedescription></D:error>",
            ),
        ),
        ("DELETE", "https://caldav.example.test/dav/c/u5.ics", Response::new(401)),
    ]);
    let remote = remote(&tape, "https://caldav.example.test/");
    let remove = |name: &str| block_on(remote.remove(CAL.into(), format!("/dav/c/{name}.ics"), Some("\"1\"".into())));
    assert_eq!(remove("u1"), Ok(()));
    assert_eq!(remove("u2"), Err(RemoteError::PreconditionFailed));
    assert_eq!(remove("u3"), Err(RemoteError::NotFound));
    assert_eq!(remove("u4"), Err(RemoteError::Forbidden("read only".into())));
    assert_eq!(remove("u5"), Err(RemoteError::Unauthorized));
    assert_eq!(tape.seen()[0].header("If-Match"), Some("\"1\""));
}

#[test]
fn a_server_that_cannot_be_reached_says_so() {
    struct Down;
    impl Transport for Down {
        async fn send(&self, _: Request) -> Result<Response, TransportError> {
            Err(TransportError("connection refused".into()))
        }
    }
    let remote = HttpRemote::new(Down, "https://caldav.example.test/", &basic(), "caldav");
    assert_eq!(
        block_on(remote.calendars()),
        Err(RemoteError::Unreachable("connection refused".into()))
    );
}

// ── the whole sync, against the fake server over HTTP ───────────────────

const SERVER: &str = "https://fake.test/";

fn setup() -> (MemoryServer, HttpRemote<caldav_fake::Http>, MemoryEvents, MemoryAccounts, AccountId) {
    let server = MemoryServer::new();
    let remote = HttpRemote::new(server.http(), SERVER, &basic(), "caldav");
    let accounts = MemoryAccounts::new();
    let id = AccountId("a1".into());
    let calendar = server.calendar_href("work");
    let mut state = CalendarState::new(&calendar, "Work");
    state.enabled = true;
    accounts
        .put(Account {
            id: id.clone(),
            name: "Fake".into(),
            integration: "caldav".into(),
            server: SERVER.into(),
            username: "me".into(),
            secret_ref: "keeper:fake".into(),
            calendars: [(calendar, state)].into(),
        })
        .expect("a good record");
    (server, remote, MemoryEvents::new(), accounts, id)
}

fn now() -> Instant {
    Instant(1_797_100_000)
}

/// A sync with all of Task's events loaded, where one that isn't there was
/// deleted by someone.
async fn sync_account(
    remote: &impl Remote,
    events: &MemoryEvents,
    accounts: &MemoryAccounts,
    id: &AccountId,
    now: Instant,
) -> Result<AccountReport, SyncError> {
    let kept = Kept {
        loaded: true,
        absent: &|_: &EventId| Absent::Deleted,
    };
    crate::sync_account(remote, events, accounts, id, now, kept).await
}

/// The same, of an account with one calendar: what it did.
fn synced(remote: &impl Remote, events: &MemoryEvents, accounts: &MemoryAccounts, id: &AccountId) -> Report {
    let report = block_on(sync_account(remote, events, accounts, id, now())).expect("synced");
    report.calendars.into_values().next().expect("one calendar")
}

fn edit_title(events: &MemoryEvents, id: &str, title: &str) {
    events
        .execute(EventAction::Edit {
            id: EventId(id.into()),
            scope: Scope::All,
            occurrence: None,
            change: Change {
                title: Some(title.into()),
                ..Change::default()
            },
            new_id: None,
        })
        .expect("edited");
}

fn on_server(server: &MemoryServer, uid: &str, title: &str) -> String {
    server.put_raw("work", &format!("{uid}.ics"), &ics(uid, title))
}

#[test]
fn an_event_on_the_server_comes_in_and_an_edit_here_goes_back() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    let first = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    let report = first.calendars.values().next().expect("one calendar");
    assert_eq!((report.created, report.pushed), (1, 0), "{report:?}");
    let event = events.get(EventId("u1".into())).expect("it came in");
    assert_eq!(event.title, "Council");
    let record = accounts
        .get(id.clone())
        .expect("kept")
        .calendars
        .values()
        .next()
        .cloned()
        .expect("a calendar");
    assert!(record.sync_token.is_some() && record.synced.len() == 1, "{record:?}");

    // Nothing changed: nothing happens.
    let quiet = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    let report = quiet.calendars.values().next().expect("one calendar");
    assert_eq!(
        (report.created, report.updated, report.pushed, report.deleted),
        (0, 0, 0, 0),
        "{report:?}"
    );

    edit_title(&events, "u1", "Council (moved)");
    let again = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    assert_eq!(again.calendars.values().next().expect("one").pushed, 1);
    assert!(
        server
            .ics("work", "u1.ics")
            .expect("still there")
            .contains("SUMMARY:Council (moved)")
    );

    // Its echo is not an edit.
    let echo = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    let report = echo.calendars.values().next().expect("one");
    assert_eq!((report.updated, report.pushed, report.conflicts.len()), (0, 0, 0), "{report:?}");
}

#[test]
fn an_event_made_here_is_created_there_and_one_removed_here_is_removed_there() {
    let (server, remote, events, accounts, id) = setup();
    let calendar = server.calendar_href("work");
    let mut event = Event::new(
        "made-here",
        "Rehearsal",
        When::Timed {
            start: Zoned::utc(Instant(1_797_000_000)),
            end: Zoned::utc(Instant(1_797_003_600)),
        },
    );
    event.outside = Some(Outside {
        integration: "caldav".into(),
        calendar,
        href: String::new(),
        etag: None,
        uid: "made-here".into(),
        extra: Vec::new(),
    });
    events.execute(EventAction::Add { event }).expect("added");
    let report = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    assert_eq!(report.calendars.values().next().expect("one").pushed, 1);
    assert!(server.ics("work", "made-here.ics").is_some());
    let kept = events.get(EventId("made-here".into())).expect("kept").outside.expect("outside");
    assert!(
        !kept.href.is_empty() && kept.etag.is_some(),
        "where it is and its version are recorded"
    );

    events
        .execute(EventAction::Delete {
            id: EventId("made-here".into()),
            scope: Scope::All,
            occurrence: None,
        })
        .expect("removed");
    let report = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    assert_eq!(report.calendars.values().next().expect("one").deleted, 1);
    assert!(server.ics("work", "made-here.ics").is_none());
}

#[test]
fn both_edited_since_the_last_sync_the_outside_wins_and_the_loser_is_written_down() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    edit_title(&events, "u1", "Mine");
    on_server(&server, "u1", "Theirs");
    let report = block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    let report = report.calendars.values().next().expect("one");
    assert_eq!(report.conflicts.len(), 1, "{report:?}");
    let event = events.get(EventId("u1".into())).expect("there");
    assert_eq!(event.title, "Theirs");
    assert!(
        event.history.last().is_some_and(|note| note.text.contains("Mine")),
        "{:?}",
        event.history
    );
    assert!(
        server.ics("work", "u1.ics").expect("there").contains("SUMMARY:Theirs"),
        "nothing of ours overwrote it"
    );
}

/// A remote that sees the server as it was a moment ago: a pull that finds nothing new, so the write
/// that follows is the first the server hears of the other change.
struct Stale<R>(R);

impl<R: Remote + Sync> Remote for Stale<R> {
    async fn calendars(&self) -> Result<Vec<caldav::RemoteCalendar>, RemoteError> {
        self.0.calendars().await
    }
    async fn pull(&self, _: String, since: Since) -> Result<caldav::Pulled, RemoteError> {
        Ok(caldav::Pulled {
            sync_token: since.sync_token,
            ctag: since.ctag,
            ..caldav::Pulled::default()
        })
    }
    async fn fetch(&self, calendar: String, href: String) -> Result<Option<caldav::Resource>, RemoteError> {
        self.0.fetch(calendar, href).await
    }
    async fn push(&self, calendar: String, outgoing: Outgoing) -> Result<caldav::Stored, RemoteError> {
        self.0.push(calendar, outgoing).await
    }
    async fn remove(&self, calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError> {
        self.0.remove(calendar, href, etag).await
    }
}

#[test]
fn a_write_the_server_refuses_as_stale_takes_the_outside_change_and_records_ours() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    block_on(sync_account(&remote, &events, &accounts, &id, now())).expect("synced");
    edit_title(&events, "u1", "Mine");
    on_server(&server, "u1", "Theirs");
    let report = block_on(sync_account(&Stale(remote), &events, &accounts, &id, now())).expect("synced");
    let report = report.calendars.values().next().expect("one");
    assert_eq!((report.pushed, report.conflicts.len()), (0, 1), "{report:?}");
    let event = events.get(EventId("u1".into())).expect("there");
    assert_eq!(event.title, "Theirs", "the 412 means: take what is there");
    assert!(
        event.history.last().is_some_and(|note| note.text.contains("Mine")),
        "{:?}",
        event.history
    );
    assert!(server.ics("work", "u1.ics").expect("there").contains("SUMMARY:Theirs"));
    // And the next sync has nothing left to settle.
    let after = block_on(sync_account(
        &Stale(HttpRemote::new(server.http(), SERVER, &basic(), "caldav")),
        &events,
        &accounts,
        &id,
        now(),
    ))
    .expect("synced");
    assert_eq!(after.calendars.values().next().expect("one").pushed, 0);
}

#[test]
fn a_sign_in_the_server_refuses_stops_the_sync_and_says_so() {
    let server = MemoryServer::new().requiring(Credentials::Basic {
        user: "me".into(),
        password: "the-right-one".into(),
    });
    let remote = HttpRemote::new(server.http(), SERVER, &basic(), "caldav");
    let accounts = MemoryAccounts::new();
    let id = AccountId("a1".into());
    accounts
        .put(Account {
            id: id.clone(),
            name: "Fake".into(),
            integration: "caldav".into(),
            server: SERVER.into(),
            username: "me".into(),
            secret_ref: "keeper:fake".into(),
            calendars: Default::default(),
        })
        .expect("a record");
    let why = block_on(sync_account(&remote, &MemoryEvents::new(), &accounts, &id, now())).expect_err("refused");
    assert_eq!(why, SyncError::Calendars(RemoteError::Unauthorized));
    let right = HttpRemote::new(
        server.http(),
        SERVER,
        &Credentials::Basic {
            user: "me".into(),
            password: "the-right-one".into(),
        },
        "caldav",
    );
    let listed = block_on(right.calendars()).expect("with the right password");
    assert_eq!(listed.len(), 1);
    assert!(
        server
            .requests()
            .iter()
            .all(|request| !String::from_utf8_lossy(&request.body).contains("the-right-one")),
        "a password is a header, never a body"
    );
}

#[test]
fn an_account_that_is_not_kept_is_not_synced() {
    let (_, remote, events, accounts, _) = setup();
    let why = block_on(sync_account(&remote, &events, &accounts, &AccountId("nobody".into()), now())).expect_err("no such");
    assert_eq!(why, SyncError::NoSuchAccount(AccountId("nobody".into())));
}

// ── nothing is lost, and nothing is removed that shouldn't be ───────────

/// How many events are here, the hidden ones not counted.
fn shown(events: &MemoryEvents) -> usize {
    events.calendar().iter().filter(|event| event.tombstone.is_none()).count()
}

fn remove_here(events: &MemoryEvents, id: &str) {
    events
        .execute(EventAction::Delete {
            id: EventId(id.into()),
            scope: Scope::All,
            occurrence: None,
        })
        .expect("removed");
}

#[test]
fn nothing_is_synced_while_tasks_own_events_are_still_loading() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);
    let asked = server.requests().len();

    // Started again: the account's record is here, the events aren't yet.
    let kept = Kept {
        loaded: false,
        absent: &|_: &EventId| Absent::Unknown,
    };
    let result = block_on(crate::sync_account(&remote, &MemoryEvents::new(), &accounts, &id, now(), kept));
    assert_eq!(result, Err(SyncError::NotLoaded));
    assert_eq!(server.requests().len(), asked, "the server isn't even asked");
    assert_eq!(server.names("work"), ["u1.ics"]);
}

#[test]
fn events_that_are_only_missing_here_stay_on_the_server_and_come_back() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    on_server(&server, "u2", "Rehearsal");
    synced(&remote, &events, &accounts, &id);

    // The events here are gone, and nothing says anyone deleted them.
    let events = MemoryEvents::new();
    let kept = Kept {
        loaded: true,
        absent: &|_: &EventId| Absent::Unknown,
    };
    let report = block_on(crate::sync_account(&remote, &events, &accounts, &id, now(), kept)).expect("synced");
    let report = report.calendars.into_values().next().expect("one calendar");
    assert_eq!((report.deleted, report.problems.len()), (0, 2), "{report:?}");
    assert_eq!(server.names("work"), ["u1.ics", "u2.ics"]);

    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.created, report.deleted, shown(&events)), (2, 0, 2), "{report:?}");
}

#[test]
fn a_calendar_emptied_here_all_at_once_is_not_emptied_on_the_server() {
    let (server, remote, events, accounts, id) = setup();
    for n in 0..8 {
        on_server(&server, &format!("u{n}"), "Rehearsal");
    }
    synced(&remote, &events, &accounts, &id);
    for n in 0..6 {
        remove_here(&events, &format!("u{n}"));
    }
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!(report.deleted, 0, "{report:?}");
    assert!(report.problems.iter().any(|why| why.contains("6 of 8")), "{report:?}");
    assert_eq!(server.names("work").len(), 8);
}

#[test]
fn of_two_files_that_are_one_event_neither_is_ever_changed_or_removed() {
    let (server, remote, events, accounts, id) = setup();
    server.put_raw("work", "copy.ics", &ics("u1", "Council, copied"));
    server.put_raw("work", "u1.ics", &ics("u1", "Council"));
    for _ in 0..3 {
        let report = synced(&remote, &events, &accounts, &id);
        assert_eq!((report.pushed, report.deleted), (0, 0), "{report:?}");
        assert_eq!(report.problems.len(), 1, "it is told each time: {report:?}");
        assert_eq!(shown(&events), 1);
    }
    let text = |name: &str| server.ics("work", name).expect("still there");
    assert!(text("copy.ics").contains("SUMMARY:Council, copied"));
    assert!(text("u1.ics").contains("SUMMARY:Council\r\n"));
}

#[test]
fn an_event_whose_file_was_renamed_on_the_server_stays_shown_and_is_written_where_it_is_now() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);

    block_on(Remote::remove(
        &server,
        server.calendar_href("work"),
        server.item_href("work", "u1.ics"),
        None,
    ))
    .expect("moved away");
    server.put_raw("work", "renamed.ics", &ics("u1", "Council"));
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.tombstoned, report.deleted, shown(&events)), (0, 0, 1), "{report:?}");

    edit_title(&events, "u1", "Council at eight");
    assert_eq!(synced(&remote, &events, &accounts, &id).pushed, 1);
    assert_eq!(server.names("work"), ["renamed.ics"]);
    assert!(
        server
            .ics("work", "renamed.ics")
            .expect("there")
            .contains("SUMMARY:Council at eight")
    );
}

/// What happens here while something else is on its way.
type Meanwhile = Box<dyn FnOnce() + Send>;

/// The server on a bad day: `lists` is whether it lists its calendars, and
/// `meanwhile` happens while the next write is on its way to it.
struct Door<R> {
    remote: R,
    lists: bool,
    meanwhile: Mutex<Option<Meanwhile>>,
}

impl<R: Remote + Sync> Remote for Door<R> {
    async fn calendars(&self) -> Result<Vec<caldav::RemoteCalendar>, RemoteError> {
        if self.lists {
            self.remote.calendars().await
        } else {
            Ok(Vec::new())
        }
    }
    async fn pull(&self, calendar: String, since: Since) -> Result<caldav::Pulled, RemoteError> {
        self.remote.pull(calendar, since).await
    }
    async fn fetch(&self, calendar: String, href: String) -> Result<Option<caldav::Resource>, RemoteError> {
        self.remote.fetch(calendar, href).await
    }
    async fn push(&self, calendar: String, outgoing: Outgoing) -> Result<caldav::Stored, RemoteError> {
        let meanwhile = self.meanwhile.lock().expect("held briefly").take();
        if let Some(happens) = meanwhile {
            happens();
        }
        self.remote.push(calendar, outgoing).await
    }
    async fn remove(&self, calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError> {
        self.remote.remove(calendar, href, etag).await
    }
}

#[test]
fn an_edit_made_while_the_last_one_is_being_sent_goes_out_with_the_next_sync() {
    let (server, remote, events, accounts, id) = setup();
    let events = Arc::new(events);
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);
    edit_title(&events, "u1", "Council at eight");
    let here = Arc::clone(&events);
    let remote = Door {
        remote,
        lists: true,
        meanwhile: Mutex::new(Some(Box::new(move || edit_title(&here, "u1", "Council at nine")))),
    };
    assert_eq!(synced(&remote, &events, &accounts, &id).pushed, 1);
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.pushed, report.conflicts.len()), (1, 0), "{report:?}");
    assert!(server.ics("work", "u1.ics").expect("there").contains("SUMMARY:Council at nine"));
}

#[test]
fn a_calendar_the_server_leaves_out_of_its_list_once_goes_on_syncing_after() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);
    let mut remote = Door {
        remote,
        lists: false,
        meanwhile: Mutex::default(),
    };
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.problems.len(), shown(&events)), (1, 1), "it is told: {report:?}");
    remote.lists = true;
    on_server(&server, "u2", "Rehearsal");
    assert_eq!(synced(&remote, &events, &accounts, &id).created, 1);
}

#[test]
fn one_event_the_server_cannot_give_does_not_keep_the_others_out_and_is_asked_for_again() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    on_server(&server, "u2", "Rehearsal");
    server.break_item("work", "u2.ics", true);
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.created, shown(&events)), (1, 1), "{report:?}");
    assert!(report.problems.iter().any(|why| why.contains("u2.ics")), "{report:?}");

    server.break_item("work", "u2.ics", false);
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.created, shown(&events), report.problems.len()), (1, 2, 0), "{report:?}");
}

/// The Council, with a guest who has answered `answer`.
fn with_a_guest(answer: &str) -> String {
    let guest = format!("ATTENDEE;PARTSTAT={answer}:mailto:guest@example.test\r\nSUMMARY:");
    ics("u1", "Council").replace("SUMMARY:", &guest)
}

#[test]
fn a_guests_answer_there_does_not_undo_the_new_time_given_here() {
    let (server, remote, events, accounts, id) = setup();
    server.put_raw("work", "u1.ics", &with_a_guest("NEEDS-ACTION"));
    synced(&remote, &events, &accounts, &id);
    let eight = Instant(1_797_278_400); // 2026-12-14 20:00 UTC
    let change = Change {
        when: Some(When::Timed {
            start: Zoned::utc(eight),
            end: Zoned::utc(Instant(eight.0 + 3600)),
        }),
        ..Change::default()
    };
    events
        .execute(EventAction::Edit {
            id: EventId("u1".into()),
            scope: Scope::All,
            occurrence: None,
            change,
            new_id: None,
        })
        .expect("moved");
    server.put_raw("work", "u1.ics", &with_a_guest("ACCEPTED"));
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.pushed, report.conflicts.len()), (1, 0), "{report:?}");
    let text = server.ics("work", "u1.ics").expect("there");
    assert!(
        text.contains("DTSTART:20261214T200000Z") && text.contains("PARTSTAT=ACCEPTED"),
        "{text}"
    );
}

#[test]
fn what_the_server_makes_of_an_event_is_what_is_shown_and_is_not_sent_back() {
    let (server, remote, events, accounts, id) = setup();
    let server = server.rewriting("SUMMARY:Council at eight", "SUMMARY:Council at 8");
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);
    edit_title(&events, "u1", "Council at eight");
    assert_eq!(synced(&remote, &events, &accounts, &id).pushed, 1);
    assert_eq!(events.get(EventId("u1".into())).expect("there").title, "Council at 8");
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.pushed, report.updated, report.conflicts.len()), (0, 0, 0), "{report:?}");
}

#[test]
fn a_server_whose_versions_are_weak_still_takes_edits_and_removals_and_never_loses_its_own() {
    let (server, remote, events, accounts, id) = setup();
    let server = server.with_weak_etags();
    on_server(&server, "u1", "Council");
    on_server(&server, "u2", "Rehearsal");
    on_server(&server, "u3", "Service");
    synced(&remote, &events, &accounts, &id);
    edit_title(&events, "u1", "Council at eight");
    remove_here(&events, "u2");
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.pushed, report.deleted, report.problems.len()), (1, 1, 0), "{report:?}");
    assert!(server.ics("work", "u1.ics").expect("there").contains("SUMMARY:Council at eight"));
    assert_eq!(server.names("work"), ["u1.ics", "u3.ics"]);

    // Changed there after the pull: what is there isn't written over.
    edit_title(&events, "u3", "Mine");
    on_server(&server, "u3", "Theirs");
    let report = synced(&Stale(remote), &events, &accounts, &id);
    assert_eq!((report.pushed, report.conflicts.len()), (0, 1), "{report:?}");
    assert!(server.ics("work", "u3.ics").expect("there").contains("SUMMARY:Theirs"));
}

#[test]
fn a_time_without_a_zone_is_the_owners_own() {
    let (server, _, events, accounts, id) = setup();
    let remote = HttpRemote::with_zones(server.http(), SERVER, &basic(), "caldav", FixedZones, Zone::new("+02:00"));
    server.put_raw(
        "work",
        "u1.ics",
        &ics("u1", "Council").replace("T150000Z", "T150000").replace("T160000Z", "T160000"),
    );
    synced(&remote, &events, &accounts, &id);
    let When::Timed { start, .. } = events.get(EventId("u1".into())).expect("it came in").when else {
        panic!("it has a time");
    };
    assert_eq!(start.instant, Instant(1_797_253_200), "15:00 at +02:00 is 13:00 UTC");
}

#[test]
fn two_accounts_with_a_calendar_at_the_same_path_do_not_touch_each_others_events() {
    let (server, remote, events, accounts, id) = setup();
    on_server(&server, "u1", "Council");
    synced(&remote, &events, &accounts, &id);
    let first = accounts.get(id.clone()).expect("kept");
    let second = AccountId("a2".into());
    accounts
        .put(Account {
            id: second.clone(),
            ..first
        })
        .expect("a good record");

    // Another server, with nothing in its calendar.
    let elsewhere = HttpRemote::new(MemoryServer::new().http(), SERVER, &basic(), "caldav");
    let report = synced(&elsewhere, &events, &accounts, &second);
    assert_eq!((report.tombstoned, shown(&events)), (0, 1), "{report:?}");
    assert!(report.problems[0].contains("a1"), "it says which one is in the way: {report:?}");
}

#[test]
fn the_later_half_of_a_split_series_reaches_the_calendar_the_series_is_on() {
    let (server, remote, events, accounts, id) = setup();
    server.put_raw(
        "work",
        "u1.ics",
        &ics("u1", "Rehearsal").replace("SUMMARY:", "RRULE:FREQ=WEEKLY\r\nSUMMARY:"),
    );
    synced(&remote, &events, &accounts, &id);
    let later_id = EventId("u1-later".into());
    events
        .execute(EventAction::Edit {
            id: EventId("u1".into()),
            scope: Scope::ThisAndFollowing,
            occurrence: Some("2026-12-28".parse::<Date>().expect("a date")),
            change: Change {
                title: Some("Rehearsal upstairs".into()),
                ..Change::default()
            },
            new_id: Some(later_id.clone()),
        })
        .expect("split");
    let later = events.get(later_id.clone()).expect("the later half");
    if later.outside.is_none() {
        // What a split has to give it: the series' calendar, a UID of its
        // own, and no path yet.
        let series = events.get(EventId("u1".into())).expect("the earlier half").outside.expect("synced");
        let outside = Outside {
            href: String::new(),
            etag: None,
            uid: later_id.0.clone(),
            ..series
        };
        events
            .execute(EventAction::SetOutside {
                id: later_id,
                outside: Some(outside),
            })
            .expect("placed");
    }
    let report = synced(&remote, &events, &accounts, &id);
    assert_eq!((report.pushed, report.problems.len()), (2, 0), "{report:?}");
    let text = |name: &str| server.ics("work", name).expect("there");
    assert!(text("u1-later.ics").contains("SUMMARY:Rehearsal upstairs"));
    assert!(text("u1-later.ics").contains("DTSTART:20261228T150000Z"));
    assert!(text("u1.ics").contains("UNTIL="), "the earlier half stops: {}", text("u1.ics"));
}
