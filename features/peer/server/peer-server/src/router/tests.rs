//! The routes, called as a service: no socket, no network.

use std::{path::Path, sync::Arc};

use architect_surface::{Effect, Fault, Op, Surface, Value};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use caldav_server::TaskStore;
use event::EventsRef;
use event_fake::MemoryEvents;
use peer_config::Secrets;
use serde_json::json;
use time::{FixedZones, Instant};
use tower::ServiceExt;

use super::*;
use crate::{
    auth::tests::{authenticator, secrets_with_iphone, token},
    files::{SharedSecrets, write_secrets},
    keys::KeyCache,
};

/// One tool, `task.ping`, so the MCP route has something to list and call.
struct Ping(Vec<Op>);

impl Ping {
    fn new() -> Ping {
        Ping(vec![Op::new("task.ping", Effect::Reads, "Answer", json!({ "type": "object", "properties": {} }))])
    }
}

impl Surface for Ping {
    fn ops(&self) -> &[Op] {
        &self.0
    }

    fn call(&self, _: &str, _: Value) -> Result<Value, Fault> {
        Ok(json!({ "pong": true }))
    }
}

fn clock() -> Instant {
    Instant(1_800_000_000)
}

struct Peer {
    app: Router,
    password: String,
}

fn peer_with(auth: Authenticator, web: Option<&Path>, password: String) -> Peer {
    let events: EventsRef = Arc::new(MemoryEvents::new());
    let store = TaskStore::new(events, FixedZones, clock);
    let app = router(Parts {
        org: "personal".into(),
        store: Arc::new(store),
        mcp: Arc::new(Server::new("task", "0", Arc::new(Ping::new()))),
        auth: Arc::new(auth),
        web: web.map(Path::to_path_buf),
        online: Arc::new(|| true),
    });
    Peer { app, password }
}

fn peer() -> Peer {
    let (secrets, password) = secrets_with_iphone();
    let (auth, _, _) = authenticator(secrets);
    peer_with(auth, None, password)
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().expect("text"))
    }
}

fn call(app: &Router, request: Request<Body>) -> Reply {
    // A runtime of its own: the MCP route and the files go to the blocking pool.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let response = app.clone().oneshot(request).await.expect("a router answers");
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, 1 << 24).await.expect("a body");
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    })
}

fn basic(user: &str, password: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = format!("{user}:{password}").into_bytes();
    let mut out = String::from("Basic ");
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0_u32, |n, (i, byte)| n | (u32::from(*byte) << (16 - 8 * i)));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]) } else { '=' });
        }
    }
    out
}

fn get(path: &str) -> Request<Body> {
    Request::builder().uri(path).body(Body::empty()).expect("a request")
}

fn propfind(path: &str, authorization: Option<&str>) -> Request<Body> {
    propfind_for(path, authorization, "<A:current-user-principal/>")
}

fn propfind_for(path: &str, authorization: Option<&str>, property: &str) -> Request<Body> {
    let mut request = Request::builder().method("PROPFIND").uri(path).header("Depth", "0").header("Content-Type", "text/xml");
    if let Some(authorization) = authorization {
        request = request.header("Authorization", authorization);
    }
    request
        .body(Body::from(format!(
            r#"<?xml version="1.0"?><A:propfind xmlns:A="DAV:" xmlns:B="urn:ietf:params:xml:ns:caldav"><A:prop>{property}</A:prop></A:propfind>"#
        )))
        .expect("a request")
}

#[test]
fn health_says_it_is_up_and_needs_no_sign_in() {
    let reply = call(&peer().app, get("/health"));
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), "application/json");
    let body: Value = serde_json::from_str(&reply.body).expect("JSON");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["org"], "personal");
    assert_eq!(body["drive"], "online");
    assert!(!reply.body.contains("password") && !reply.body.contains("token"));
}

#[test]
fn the_well_known_address_and_a_phone_given_only_the_host_are_sent_to_the_calendars_before_sign_in() {
    let peer = peer();
    let well_known = call(&peer.app, get("/.well-known/caldav"));
    assert_eq!(well_known.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(well_known.header("location"), "/dav/");
    let host_only = call(&peer.app, propfind("/", None));
    assert_eq!(host_only.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(host_only.header("location"), "/dav/");
}

#[test]
fn a_propfind_with_no_sign_in_or_a_wrong_password_is_turned_away_with_a_challenge() {
    let peer = peer();
    let none = call(&peer.app, propfind("/dav/", None));
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert!(none.header("www-authenticate").starts_with("Basic realm=\"Task\""), "{:?}", none.headers);
    let wrong = call(&peer.app, propfind("/dav/", Some(&basic("me", "not-the-password"))));
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn a_phone_with_its_app_password_discovers_the_calendar() {
    let peer = peer();
    let authorization = basic("anything", &peer.password);
    let principal = call(&peer.app, propfind("/dav/", Some(&authorization)));
    assert_eq!(principal.status.as_u16(), 207, "{}", principal.body);
    assert!(principal.body.contains("<D:href>/dav/principals/me/</D:href>"), "{}", principal.body);
    let home = call(
        &peer.app,
        propfind_for("/dav/principals/me/", Some(&authorization), "<B:calendar-home-set/>"),
    );
    assert_eq!(home.status.as_u16(), 207, "{}", home.body);
    assert!(home.body.contains("/dav/calendars/me/"), "{}", home.body);
}

#[test]
fn an_issuer_token_of_a_member_is_let_in_and_one_of_another_org_is_not() {
    let peer = peer();
    let bearer = |orgs: &[&str]| format!("Bearer {}", token(orgs, "k1", 1_800_000_000 + 600));
    assert_eq!(call(&peer.app, propfind("/dav/", Some(&bearer(&["personal"])))).status.as_u16(), 207);
    assert_eq!(call(&peer.app, propfind("/dav/", Some(&bearer(&["band"])))).status, StatusCode::UNAUTHORIZED);
}

#[test]
fn a_device_that_is_signed_out_is_turned_away_at_once_without_a_restart() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("credentials.toml");
    let (secrets, password) = secrets_with_iphone();
    write_secrets(&path, &secrets).expect("written");
    let keys = Arc::new(KeyCache::new());
    let auth = Authenticator::new(
        "personal",
        "me",
        "https://auth.example.test",
        Arc::new(SharedSecrets::open(&path).expect("opened")),
        keys,
        Arc::new(crate::clock::ManualClock::at(1_800_000_000)),
    );
    let peer = peer_with(auth, None, password);
    let authorization = basic("me", &peer.password);
    assert_eq!(call(&peer.app, propfind("/dav/", Some(&authorization))).status.as_u16(), 207);

    let mut without = Secrets::default();
    without.add_app_password("ipad", "another").expect("added");
    write_secrets(&path, &without).expect("written");
    assert_eq!(call(&peer.app, propfind("/dav/", Some(&authorization))).status, StatusCode::UNAUTHORIZED);
}

fn mcp_post(authorization: Option<&str>, session: Option<&str>, body: &Value) -> Request<Body> {
    let mut request = Request::builder().method("POST").uri("/mcp").header("Content-Type", "application/json");
    if let Some(authorization) = authorization {
        request = request.header("Authorization", authorization);
    }
    if let Some(session) = session {
        request = request.header("Mcp-Session-Id", session);
    }
    request.body(Body::from(body.to_string())).expect("a request")
}

#[test]
fn mcp_over_http_needs_a_sign_in_then_lists_and_calls_the_tools() {
    let peer = peer();
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } } });
    let refused = call(&peer.app, mcp_post(None, None, &initialize));
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert!(refused.header("www-authenticate").contains("Bearer"));
    let wrong = call(&peer.app, mcp_post(Some(&basic("me", "nope")), None, &initialize));
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);

    let authorization = format!("Bearer {}", token(&["personal"], "k1", 1_800_000_000 + 600));
    let started = call(&peer.app, mcp_post(Some(&authorization), None, &initialize));
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let session = started.header("mcp-session-id").to_string();
    assert!(!session.is_empty());

    let listed = call(
        &peer.app,
        mcp_post(Some(&authorization), Some(&session), &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })),
    );
    assert!(listed.body.contains("task_ping"), "{}", listed.body);
    let called = call(
        &peer.app,
        mcp_post(
            Some(&authorization),
            Some(&session),
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "task_ping", "arguments": {} } }),
        ),
    );
    assert!(called.body.contains("pong"), "{}", called.body);
}

#[test]
fn mcp_refuses_a_web_page_calling_it_and_a_get() {
    let peer = peer();
    let authorization = basic("me", &peer.password);
    let from_a_page = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("Authorization", &authorization)
        .header("Origin", "https://evil.example")
        .body(Body::from("{}"))
        .expect("a request");
    assert_eq!(call(&peer.app, from_a_page).status, StatusCode::FORBIDDEN);
    let listing = Request::builder().uri("/mcp").header("Authorization", &authorization).body(Body::empty()).expect("a request");
    assert_eq!(call(&peer.app, listing).status, StatusCode::METHOD_NOT_ALLOWED);
}

fn with_web() -> (tempfile::TempDir, Peer) {
    let dir = tempfile::tempdir().expect("a folder");
    std::fs::write(dir.path().join("index.html"), "<html>Task</html>").expect("written");
    std::fs::write(dir.path().join("app.js"), "console.log('task')").expect("written");
    let (secrets, password) = secrets_with_iphone();
    let (auth, _, _) = authenticator(secrets);
    let peer = peer_with(auth, Some(dir.path()), password);
    (dir, peer)
}

#[test]
fn the_web_build_is_served_when_there_is_one_and_every_unknown_path_opens_the_app() {
    let (_dir, peer) = with_web();
    let root = call(&peer.app, get("/"));
    assert_eq!((root.status, root.body.as_str()), (StatusCode::OK, "<html>Task</html>"));
    let script = call(&peer.app, get("/app.js"));
    assert_eq!(script.body, "console.log('task')");
    assert!(script.header("content-type").contains("javascript"), "{}", script.header("content-type"));
    let route = call(&peer.app, get("/todo/abc-123"));
    assert_eq!(route.body, "<html>Task</html>", "a link to one to-do always opens");
    assert_eq!(route.status, StatusCode::OK);
}

#[test]
fn the_web_build_does_not_shadow_the_routes_that_are_not_web() {
    let (_dir, peer) = with_web();
    assert_eq!(call(&peer.app, get("/health")).status, StatusCode::OK);
    assert_eq!(call(&peer.app, get("/dav/")).status, StatusCode::UNAUTHORIZED, "the calendar asks who is calling");
    assert_eq!(call(&peer.app, propfind("/", None)).status, StatusCode::MOVED_PERMANENTLY, "a phone given the host is still sent on");
}

#[test]
fn with_no_web_build_or_a_folder_with_no_index_everything_else_is_not_found() {
    assert_eq!(call(&peer().app, get("/")).status, StatusCode::NOT_FOUND);
    assert_eq!(call(&peer().app, get("/anything")).status, StatusCode::NOT_FOUND);
    let empty = tempfile::tempdir().expect("a folder");
    let (secrets, password) = secrets_with_iphone();
    let (auth, _, _) = authenticator(secrets);
    let nothing = peer_with(auth, Some(empty.path()), password);
    assert_eq!(call(&nothing.app, get("/")).status, StatusCode::NOT_FOUND);
}

#[test]
fn what_a_phone_writes_goes_through_the_events_service_like_every_other_edit() {
    let peer = peer();
    let authorization = basic("me", &peer.password);
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//EN\r\nBEGIN:VEVENT\r\nUID:phone-1\r\nDTSTAMP:20261211T120000Z\r\nDTSTART:20261214T190000Z\r\nDTEND:20261214T200000Z\r\nSUMMARY:Dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let put = Request::builder()
        .method("PUT")
        .uri("/dav/calendars/me/task/phone-1.ics")
        .header("Authorization", &authorization)
        .header("Content-Type", "text/calendar")
        .header("If-None-Match", "*")
        .body(Body::from(ics))
        .expect("a request");
    let created = call(&peer.app, put);
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let fetched = call(
        &peer.app,
        Request::builder()
            .uri("/dav/calendars/me/task/phone-1.ics")
            .header("Authorization", &authorization)
            .body(Body::empty())
            .expect("a request"),
    );
    assert_eq!(fetched.status, StatusCode::OK);
    assert!(fetched.body.contains("SUMMARY:Dentist"), "{}", fetched.body);
}

#[test]
fn nothing_secret_is_in_what_the_routes_answer() {
    let peer = peer();
    let all = [
        call(&peer.app, get("/health")),
        call(&peer.app, propfind("/dav/", None)),
        call(&peer.app, propfind("/dav/", Some(&basic("me", "bad")))),
    ];
    for reply in all {
        assert!(!reply.body.contains(&peer.password) && !format!("{:?}", reply.headers).contains(&peer.password));
    }
}
