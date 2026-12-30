//! The server answering what iPhone and Mac Calendar send. The request
//! bodies in `tests/ios/` are written in the shapes iOS uses (its `A:`
//! and `B:` prefixes, the properties it asks for, the files it puts), and
//! each test is one thing a person does on the phone. No sockets: the
//! router is called as a service.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
};
use caldav::Credentials;
use caldav_server::{Config, DEVICE, SLUG, Shown, TaskStore, router};
use event::{
    Calendar, Change, Event, EventAction, EventError, EventId, Events, Outside, Recurrence, Scope, Shown as Laid, Window, app_event,
};
use event_fake::MemoryEvents;
use futures_executor::block_on;
use time::{FixedZones, Instant, Offset, Rules, When, Zone, ZoneTable, Zoned};
use tower::ServiceExt;

macro_rules! ios {
    ($name:literal) => {
        include_str!(concat!("ios/", $name))
    };
}

/// The events, shared between the server and the test (the test plays "Task"
/// editing its own calendar).
#[derive(Clone)]
struct Shared(Arc<MemoryEvents>);

impl Events for Shared {
    fn execute(&self, action: EventAction) -> Result<(), EventError> {
        self.0.execute(action)
    }
    fn get(&self, id: EventId) -> Option<Event> {
        self.0.get(id)
    }
    fn calendar(&self) -> Calendar {
        self.0.calendar()
    }
    fn range(&self, window: Window) -> Vec<Laid> {
        self.0.range(window)
    }
    fn changes(&self) -> architect::Subscription<Calendar> {
        self.0.changes()
    }
}

/// The events, and how often they were read as a whole.
struct Counted {
    events: Shared,
    reads: Arc<AtomicUsize>,
}

impl Events for Counted {
    fn execute(&self, action: EventAction) -> Result<(), EventError> {
        self.events.execute(action)
    }
    fn get(&self, id: EventId) -> Option<Event> {
        self.events.get(id)
    }
    fn calendar(&self) -> Calendar {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.events.calendar()
    }
    fn range(&self, window: Window) -> Vec<Laid> {
        self.events.range(window)
    }
    fn changes(&self) -> architect::Subscription<Calendar> {
        self.events.changes()
    }
}

fn clock() -> Instant {
    Instant(1_797_000_000)
}

fn later_clock() -> Instant {
    Instant(1_797_000_500)
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().expect("text"))
    }
}

struct Phone {
    app: Router,
    events: Shared,
}

fn check(credentials: &Credentials) -> Option<String> {
    match credentials {
        Credentials::Basic { user, password } if user == "me" && password == "pw" => Some("me".into()),
        Credentials::Bearer { token } if token == "tok" => Some("me".into()),
        _ => None,
    }
}

impl Phone {
    fn new() -> Phone {
        Phone::started(clock)
    }

    fn started(clock: fn() -> Instant) -> Phone {
        let events = Shared(Arc::new(MemoryEvents::new()));
        Phone {
            app: Phone::app(&events, clock),
            events,
        }
    }

    fn app(events: &Shared, clock: fn() -> Instant) -> Router {
        let store = TaskStore::new(events.clone(), FixedZones, clock).shown(Shown {
            name: "Task".into(),
            color: Some("#3366CCFF".into()),
        });
        router(Arc::new(store), check, Config::default())
    }

    /// The same events, served by a server that has just started.
    fn restarted(&self) -> Phone {
        Phone {
            app: Phone::app(&self.events, later_clock),
            events: self.events.clone(),
        }
    }

    fn send(&self, method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Reply {
        self.send_with(method, uri, Some("Basic bWU6cHc="), headers, body)
    }

    fn send_with(&self, method: &str, uri: &str, authorization: Option<&str>, headers: &[(&str, &str)], body: &str) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(authorization) = authorization {
            request = request.header("Authorization", authorization);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).expect("a request");
        block_on(async {
            let response = self.app.clone().oneshot(request).await.expect("a router answers");
            let (parts, body) = response.into_parts();
            let body = to_bytes(body, 1 << 24).await.expect("a body");
            Reply {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body: String::from_utf8_lossy(&body).into_owned(),
            }
        })
    }

    fn propfind(&self, uri: &str, depth: &str, body: &str) -> Reply {
        self.send("PROPFIND", uri, &[("Depth", depth), ("Content-Type", "text/xml")], body)
    }

    fn report(&self, body: &str) -> Reply {
        self.send("REPORT", CAL, &[("Depth", "1"), ("Content-Type", "text/xml")], body)
    }

    fn put(&self, name: &str, headers: &[(&str, &str)], ics: &str) -> Reply {
        let mut all = vec![("Content-Type", "text/calendar; charset=utf-8")];
        all.extend_from_slice(headers);
        self.send("PUT", &format!("{CAL}{name}"), &all, &ics.replace('\n', "\r\n"))
    }

    fn get(&self, name: &str) -> Reply {
        self.send("GET", &format!("{CAL}{name}"), &[], "")
    }

    /// The device asks for these resources, all in one request.
    fn fetch(&self, names: &[&str]) -> Reply {
        let hrefs: Vec<String> = names.iter().map(|name| format!("{CAL}{name}")).collect();
        let body = ios!("report-multiget.xml").replace("@HREF@", &hrefs.join("</A:href><A:href xmlns:A=\"DAV:\">"));
        let reply = self.report(&body);
        assert_eq!(reply.status, 207, "{}", reply.body);
        reply
    }

    /// Somebody makes an event in Task.
    fn add(&self, event: Event) {
        self.events.execute(EventAction::Add { event }).expect("added");
    }

    /// What Task shows that winter.
    fn shown(&self) -> Vec<String> {
        let winter = Window::new(at("2026-12-01T00:00:00Z"), at("2027-02-01T00:00:00Z"), Zone::utc());
        self.events.range(winter).into_iter().map(|shown| shown.event.title).collect()
    }

    /// The sync token a first `sync-collection` ends with.
    fn token(&self) -> String {
        let first = self.report(ios!("report-sync-first.xml"));
        assert_eq!(first.status, 207, "{}", first.body);
        between(&first.body, "<D:sync-token>", "</D:sync-token>").to_string()
    }

    fn since(&self, token: &str) -> Reply {
        self.report(&ios!("report-sync.xml").replace("@TOKEN@", token))
    }
}

const CAL: &str = "/dav/calendars/me/task/";
const NEW_NAME: &str = "6F2B1C84-5D0E-4A7B-9E31-0C1A2B3C4D5E.ics";
const NEW_ID: &str = "6F2B1C84-5D0E-4A7B-9E31-0C1A2B3C4D5E";

fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let start = text.find(open).unwrap_or_else(|| panic!("{open} in {text}")) + open.len();
    let end = start + text[start..].find(close).unwrap_or_else(|| panic!("{close} in {text}"));
    &text[start..end]
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn timed(id: &str, title: &str, start: &str) -> Event {
    let start = Zoned::utc(at(start));
    Event::new(
        id,
        title,
        When::Timed {
            end: start.plus(time::Duration::hours(1)),
            start,
        },
    )
}

/// Where an event that lives on another server is known from.
fn elsewhere(uid: &str) -> Outside {
    Outside {
        integration: "google".into(),
        calendar: "/caldav/v2/me/events/".into(),
        href: format!("/caldav/v2/me/events/{uid}.ics"),
        etag: Some("\"1\"".into()),
        uid: uid.into(),
        extra: Vec::new(),
    }
}

// ── finding the calendar ────────────────────────────────────────────────

#[test]
fn the_phone_finds_its_calendar_from_a_host_name() {
    let phone = Phone::new();

    // Before it has signed in, it asks where things are.
    let well_known = phone.send_with(
        "PROPFIND",
        "/.well-known/caldav",
        None,
        &[("Depth", "0")],
        ios!("propfind-principal-url.xml"),
    );
    assert_eq!((well_known.status, well_known.header("Location")), (301, "/dav/"));
    let root = phone.send_with("PROPFIND", "/", None, &[("Depth", "0")], "");
    assert_eq!((root.status, root.header("Location")), (301, "/dav/"));

    // What it can do.
    let options = phone.send("OPTIONS", "/dav/", &[], "");
    assert_eq!(options.status, 200);
    assert!(options.header("DAV").contains("calendar-access"), "{}", options.header("DAV"));

    // Who it is.
    let principal_url = phone.propfind("/dav/", "0", ios!("propfind-principal-url.xml"));
    assert_eq!(principal_url.status, 207, "{}", principal_url.body);
    assert!(
        principal_url
            .body
            .contains("<D:current-user-principal><D:href>/dav/principals/me/</D:href>"),
        "{}",
        principal_url.body
    );

    // Where its calendars are; the scheduling it asks about is not here, and says so.
    let principal = phone.propfind("/dav/principals/me/", "0", ios!("propfind-principal.xml"));
    assert_eq!(principal.status, 207, "{}", principal.body);
    assert!(principal.body.contains("<D:href>/dav/calendars/me/</D:href>"), "{}", principal.body);
    assert!(
        principal.body.contains("404 Not Found"),
        "the properties it has none of are said to be missing: {}",
        principal.body
    );

    // The calendars in it.
    let home = phone.propfind("/dav/calendars/me/", "1", ios!("propfind-home.xml"));
    assert_eq!(home.status, 207, "{}", home.body);
    assert!(home.body.contains("<D:href>/dav/calendars/me/task/</D:href>"), "{}", home.body);
    assert!(home.body.contains("<C:calendar/>"), "{}", home.body);
    assert!(home.body.contains("<D:displayname>Task</D:displayname>"), "{}", home.body);
    assert!(
        home.body.contains("<A:calendar-color>#3366CCFF</A:calendar-color>"),
        "{}",
        home.body
    );
    assert!(home.body.contains("<C:comp name=\"VEVENT\"/>"), "{}", home.body);
    assert!(home.body.contains("<CS:getctag>"), "{}", home.body);
    assert!(home.body.contains("sync-collection"), "it says it can list changes: {}", home.body);
    assert_eq!(
        home.body.matches("<D:response>").count(),
        2,
        "the home and the one calendar: {}",
        home.body
    );
}

#[test]
fn nothing_is_answered_to_a_caller_who_is_not_known() {
    let phone = Phone::new();
    let anonymous = phone.send_with("PROPFIND", "/dav/", None, &[("Depth", "0")], "");
    assert_eq!(anonymous.status, 401);
    assert!(
        anonymous.header("WWW-Authenticate").starts_with("Basic realm=\"Task\""),
        "{}",
        anonymous.header("WWW-Authenticate")
    );
    let wrong = phone.send_with("PROPFIND", "/dav/", Some("Basic bWU6bm9wZQ=="), &[("Depth", "0")], "");
    assert_eq!(wrong.status, 401);
    let bearer = phone.send_with("PROPFIND", "/dav/", Some("Bearer tok"), &[("Depth", "0")], "");
    assert_eq!(bearer.status, 207, "an OAuth client (DAVx5 with a token) is let in");
    let stranger = phone.send_with("GET", "/dav/calendars/me/task/x.ics", Some("Digest abc"), &[], "");
    assert_eq!(stranger.status, 401);
    // Somebody else's tree is not found, whoever asks.
    assert_eq!(phone.propfind("/dav/calendars/you/", "0", "").status, 404);
}

// ── what is made on the phone ───────────────────────────────────────────

#[test]
fn an_event_made_on_the_phone_is_made_in_task_and_comes_back_with_its_alarm() {
    let phone = Phone::new();
    let put = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    assert_eq!(put.status, 201, "{}", put.body);
    let etag = put.header("ETag").to_string();
    assert!(etag.starts_with('"'), "{etag}");

    let event = phone.events.get(EventId(NEW_ID.into())).expect("it is in Task");
    assert_eq!((event.title.as_str(), event.place.as_str()), ("Band rehearsal", "Room 9"));
    let When::Timed { start, end } = &event.when else { panic!("timed") };
    assert_eq!(
        start.instant,
        at("2026-12-14T20:00:00Z"),
        "3 pm in New York, in the file's own zone rules"
    );
    assert_eq!(end.instant, at("2026-12-14T21:00:00Z"));
    let outside = event.outside.as_ref().expect("what the phone keeps is kept");
    assert_eq!(outside.integration, DEVICE);
    assert!(outside.extra.iter().any(|(name, _)| name == "BEGIN:VALARM"), "{:?}", outside.extra);

    let got = phone.send("GET", &format!("{CAL}{NEW_NAME}"), &[], "");
    assert_eq!(got.status, 200);
    assert_eq!(got.header("ETag"), etag, "the version it was told is the version it has");
    assert!(got.header("Content-Type").starts_with("text/calendar"));
    assert!(
        got.body.contains("SUMMARY:Band rehearsal") && got.body.contains("BEGIN:VALARM") && got.body.contains("TRIGGER:-PT15M"),
        "{}",
        got.body
    );
    assert!(got.body.contains(&format!("UID:{NEW_ID}")), "{}", got.body);

    let head = phone.send("HEAD", &format!("{CAL}{NEW_NAME}"), &[], "");
    assert_eq!((head.status, head.header("ETag")), (200, etag.as_str()));
}

#[test]
fn editing_on_the_phone_needs_the_version_it_saw() {
    let phone = Phone::new();
    let made = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    let etag = made.header("ETag").to_string();

    let again = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    assert_eq!(again.status, 412, "a second create of it is refused");

    let stale = phone.put(NEW_NAME, &[("If-Match", "\"not-this\"")], ios!("edited-event.ics"));
    assert_eq!(stale.status, 412);
    assert_eq!(phone.events.get(EventId(NEW_ID.into())).expect("there").title, "Band rehearsal");

    let edited = phone.put(NEW_NAME, &[("If-Match", &etag)], ios!("edited-event.ics"));
    assert_eq!(edited.status, 204, "{}", edited.body);
    assert_ne!(edited.header("ETag"), etag, "a changed event has a new version");
    let event = phone.events.get(EventId(NEW_ID.into())).expect("there");
    assert_eq!(event.title, "Band rehearsal (moved)");
    let When::Timed { start, .. } = &event.when else { panic!("timed") };
    assert_eq!(start.instant, at("2026-12-15T20:00:00Z"));
    assert!(
        event
            .outside
            .as_ref()
            .is_some_and(|outside| outside.extra.iter().any(|(name, _)| name == "BEGIN:VALARM")),
        "the alarm stays"
    );

    let same = phone.put(NEW_NAME, &[("If-Match", edited.header("ETag"))], ios!("edited-event.ics"));
    assert_eq!(same.status, 204);
    assert_eq!(same.header("ETag"), edited.header("ETag"), "saving what is there changes nothing");
}

#[test]
fn deleting_on_the_phone_deletes_in_task_if_it_was_the_version_it_saw() {
    let phone = Phone::new();
    let made = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    let stale = phone.send("DELETE", &format!("{CAL}{NEW_NAME}"), &[("If-Match", "\"old\"")], "");
    assert_eq!(stale.status, 412);
    assert!(phone.events.get(EventId(NEW_ID.into())).is_some());
    let gone = phone.send("DELETE", &format!("{CAL}{NEW_NAME}"), &[("If-Match", made.header("ETag"))], "");
    assert_eq!(gone.status, 204);
    assert!(phone.events.get(EventId(NEW_ID.into())).is_none());
    assert_eq!(phone.send("GET", &format!("{CAL}{NEW_NAME}"), &[], "").status, 404);
    assert_eq!(phone.send("DELETE", &format!("{CAL}{NEW_NAME}"), &[], "").status, 404);
}

#[test]
fn an_event_with_no_title_and_all_day_is_kept_as_it_can_be() {
    let phone = Phone::new();
    let put = phone.put("ALLDAY-1.ics", &[("If-None-Match", "*")], ios!("all-day.ics"));
    assert_eq!(put.status, 201, "{}", put.body);
    let event = phone.events.get(EventId("ALLDAY-1".into())).expect("there");
    assert_eq!(event.title, "(no title)", "Task's events need a title, and the reader gives one");
    assert!(matches!(event.when, When::AllDay { days: 1, .. }), "{:?}", event.when);
    let got = phone.send("GET", &format!("{CAL}ALLDAY-1.ics"), &[], "");
    assert!(got.body.contains("DTSTART;VALUE=DATE:20261225"), "{}", got.body);
}

#[test]
fn a_series_and_its_changed_meeting_are_one_resource_to_the_phone() {
    let phone = Phone::new();
    let put = phone.put("SERIES-1.ics", &[("If-None-Match", "*")], ios!("series.ics"));
    assert_eq!(put.status, 201, "{}", put.body);
    let series = phone.events.get(EventId("SERIES-1".into())).expect("the series");
    assert!(series.recurrence.as_ref().is_some_and(|rule| rule.raw().contains("FREQ=WEEKLY")));
    assert_eq!(
        phone.events.calendar().overrides_of(&EventId("SERIES-1".into())).len(),
        1,
        "and its changed meeting"
    );
    let got = phone.send("GET", &format!("{CAL}SERIES-1.ics"), &[], "");
    assert_eq!(got.body.matches("BEGIN:VEVENT").count(), 2, "{}", got.body);
    assert!(
        got.body.contains("RRULE:FREQ=WEEKLY;COUNT=6") && got.body.contains("RECURRENCE-ID:20261214T180000Z"),
        "{}",
        got.body
    );

    // The phone puts it again without the changed meeting: that meeting goes.
    let put = phone.put(
        "SERIES-1.ics",
        &[("If-Match", put.header("ETag"))],
        ios!("series-without-the-late-one.ics"),
    );
    assert_eq!(put.status, 204, "{}", put.body);
    assert!(phone.events.calendar().overrides_of(&EventId("SERIES-1".into())).is_empty());
    assert!(phone.events.get(EventId("SERIES-1".into())).is_some());
}

#[test]
fn what_cannot_be_kept_is_refused_with_the_reason_a_phone_shows() {
    let phone = Phone::new();
    let junk = phone.put("junk.ics", &[], "this is not a calendar\n");
    assert_eq!(junk.status, 403);
    assert!(junk.body.contains("valid-calendar-data"), "{}", junk.body);

    phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    let clash = phone.put("another-name.ics", &[("If-None-Match", "*")], ios!("new-event.ics"));
    assert_eq!(clash.status, 403);
    assert!(clash.body.contains("no-uid-conflict"), "{}", clash.body);

    for method in ["PROPPATCH", "MKCALENDAR", "MKCOL"] {
        assert_eq!(phone.send(method, &format!("{CAL}new/"), &[], "").status, 403, "{method}");
    }
}

#[test]
fn an_event_that_moved_here_from_another_account_is_kept_though_the_old_one_is_still_known() {
    // Removed on the other server, so hidden here, under the same `UID`.
    let phone = Phone::new();
    let mut gone = timed(NEW_ID, "Band rehearsal", "2026-12-14T20:00:00Z");
    gone.outside = Some(elsewhere(NEW_ID));
    gone.tombstone = Some(Instant(1));
    phone.add(gone.clone());

    let put = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    assert_eq!(put.status, 201, "{}", put.body);
    assert_eq!(phone.shown(), ["Band rehearsal"]);
    let got = phone.get(NEW_NAME);
    assert_eq!(got.header("ETag"), put.header("ETag"));
    assert!(got.body.contains(&format!("\nUID:{NEW_ID}\r\n")), "{}", got.body);

    let edited = phone.put(NEW_NAME, &[("If-Match", put.header("ETag"))], ios!("edited-event.ics"));
    assert_eq!(edited.status, 204, "{}", edited.body);
    assert_eq!(phone.shown(), ["Band rehearsal (moved)"], "the same event, not a second one");

    let deleted = phone.send("DELETE", &format!("{CAL}{NEW_NAME}"), &[("If-Match", edited.header("ETag"))], "");
    assert_eq!(deleted.status, 204, "{}", deleted.body);
    assert!(phone.shown().is_empty());
    assert_eq!(
        phone.events.get(EventId(NEW_ID.into())),
        Some(gone),
        "what came from the other account is as it was"
    );
}

#[test]
fn a_mistyped_year_is_kept_and_stops_nothing_else() {
    for year in ["0001", "9999"] {
        let phone = Phone::new();
        phone.add(timed("a", "A", "2026-12-16T19:00:00Z"));
        let far = ios!("new-event.ics").replace("20261214T", &format!("{year}1214T"));
        let put = phone.put(NEW_NAME, &[("If-None-Match", "*")], &far);
        assert_eq!(put.status, 201, "{}", put.body);
        let got = phone.get(NEW_NAME);
        assert!(got.body.contains(&format!("{year}1214T150000\r\n")), "{}", got.body);
        let both = phone.fetch(&[NEW_NAME, "a.ics"]);
        assert!(
            both.body.contains("SUMMARY:A") && both.body.contains("SUMMARY:Band rehearsal"),
            "{}",
            both.body
        );
    }
}

#[test]
fn a_meeting_cancelled_on_the_phone_is_no_longer_shown_in_task_and_can_be_on_again() {
    let phone = Phone::new();
    let made = phone.put(NEW_NAME, &[("If-None-Match", "*")], ios!("new-event.ics"));
    let off = ios!("new-event.ics").replace("SEQUENCE:0", "SEQUENCE:1\nSTATUS:CANCELLED");
    let cancelled = phone.put(NEW_NAME, &[("If-Match", made.header("ETag"))], &off);
    assert_eq!(cancelled.status, 204, "{}", cancelled.body);
    assert!(phone.shown().is_empty());
    let got = phone.get(NEW_NAME);
    assert!(
        got.body.contains("STATUS:CANCELLED\r\n"),
        "the phone still has it, as it left it: {}",
        got.body
    );

    let on = phone.put(NEW_NAME, &[("If-Match", cancelled.header("ETag"))], ios!("edited-event.ics"));
    assert_eq!(on.status, 204, "{}", on.body);
    assert_eq!(phone.shown(), ["Band rehearsal (moved)"]);
}

#[test]
fn invitations_to_two_meetings_of_somebody_elses_series_are_both_kept() {
    let phone = Phone::new();
    let put = phone.put("theirs.ics", &[("If-None-Match", "*")], ios!("invitations.ics"));
    assert_eq!(put.status, 201, "{}", put.body);
    assert_eq!(phone.shown(), ["Reading group, chapter one", "Reading group, chapter four"]);

    let members = phone.propfind(CAL, "1", ios!("propfind-members.xml"));
    assert_eq!(
        members.body.matches("<D:getetag>").count(),
        1,
        "one file to the phone: {}",
        members.body
    );
    let got = phone.get("theirs.ics");
    assert_eq!(got.body.matches("UID:theirs-0001@example.org\r\n").count(), 2, "{}", got.body);
    assert!(
        got.body.contains("RECURRENCE-ID:20261214T190000Z\r\n") && got.body.contains("RECURRENCE-ID:20270104T190000Z\r\n"),
        "{}",
        got.body
    );

    let deleted = phone.send("DELETE", &format!("{CAL}theirs.ics"), &[("If-Match", put.header("ETag"))], "");
    assert_eq!(deleted.status, 204, "{}", deleted.body);
    assert_eq!(phone.events.calendar(), Calendar::new());
}

// ── what is made in Task ────────────────────────────────────────────────

#[test]
fn what_is_made_in_task_reaches_the_phone_by_sync_and_stays_current() {
    let phone = Phone::new();
    let first = phone.token();

    phone
        .events
        .execute(EventAction::Add {
            event: timed("rehearsal", "Rehearsal", "2026-12-16T19:00:00Z"),
        })
        .expect("added");
    let sync = phone.since(&first);
    assert_eq!(sync.status, 207, "{}", sync.body);
    assert!(sync.body.contains("/dav/calendars/me/task/rehearsal.ics"), "{}", sync.body);
    assert!(!sync.body.contains("calendar-data"), "a sync lists, a multiget fetches");
    let second = between(&sync.body, "<D:sync-token>", "</D:sync-token>").to_string();
    assert_ne!(first, second);

    let nothing = phone.since(&second);
    assert!(!nothing.body.contains("rehearsal"), "nothing is new: {}", nothing.body);

    let fetched = phone.report(&ios!("report-multiget.xml").replace("@HREF@", "/dav/calendars/me/task/rehearsal.ics"));
    assert_eq!(fetched.status, 207);
    assert!(
        fetched.body.contains("SUMMARY:Rehearsal") && fetched.body.contains("<D:getetag>"),
        "{}",
        fetched.body
    );
    let before = between(&fetched.body, "<D:getetag>", "</D:getetag>").to_string();

    phone
        .events
        .execute(EventAction::Edit {
            id: EventId("rehearsal".into()),
            scope: event::Scope::All,
            occurrence: None,
            change: event::Change {
                title: Some("Rehearsal (room 2)".into()),
                ..event::Change::default()
            },
            new_id: None,
        })
        .expect("edited");
    let changed = phone.since(&second);
    let after = between(&changed.body, "<D:getetag>", "</D:getetag>").to_string();
    assert_ne!(before, after, "an edit in Task is a new version for the phone");

    phone
        .events
        .execute(EventAction::Delete {
            id: EventId("rehearsal".into()),
            scope: event::Scope::All,
            occurrence: None,
        })
        .expect("removed");
    let removed = phone.since(between(&changed.body, "<D:sync-token>", "</D:sync-token>"));
    assert!(
        removed.body.contains("404 Not Found") && removed.body.contains("rehearsal.ics"),
        "{}",
        removed.body
    );
}

#[test]
fn a_token_from_before_a_restart_is_refused_so_the_phone_starts_over() {
    let phone = Phone::new();
    phone
        .events
        .execute(EventAction::Add {
            event: timed("a", "A", "2026-12-16T19:00:00Z"),
        })
        .expect("added");
    let token = phone.token();
    let restarted = phone.restarted();
    let refused = restarted.since(&token);
    assert_eq!(refused.status, 403);
    assert!(refused.body.contains("valid-sync-token"), "{}", refused.body);
    // And it can start over: the first sync lists everything.
    let again = restarted.report(ios!("report-sync-first.xml"));
    assert_eq!(again.status, 207);
    assert!(again.body.contains("/dav/calendars/me/task/a.ics"), "{}", again.body);
    assert_eq!(phone.since("garbage").status, 403);
}

#[test]
fn listing_the_calendar_gives_each_event_with_its_version() {
    let phone = Phone::new();
    phone
        .events
        .execute(EventAction::Add {
            event: timed("a", "A", "2026-12-16T19:00:00Z"),
        })
        .expect("added");
    phone
        .events
        .execute(EventAction::Add {
            event: timed("b", "B", "2026-12-17T19:00:00Z"),
        })
        .expect("added");
    let members = phone.propfind(CAL, "1", ios!("propfind-members.xml"));
    assert_eq!(members.status, 207, "{}", members.body);
    assert_eq!(members.body.matches("<D:getetag>").count(), 2, "{}", members.body);
    assert!(
        members.body.contains("/dav/calendars/me/task/a.ics") && members.body.contains("/dav/calendars/me/task/b.ics"),
        "{}",
        members.body
    );
    let too_deep = phone.propfind("/dav/", "infinity", ios!("propfind-members.xml"));
    assert_eq!(
        too_deep.status, 403,
        "asking for the whole tree at once is refused, as the standard allows"
    );
}

#[test]
fn a_calendar_query_for_a_stretch_of_time_finds_what_is_in_it() {
    let phone = Phone::new();
    phone
        .events
        .execute(EventAction::Add {
            event: timed("dec", "December", "2026-12-16T19:00:00Z"),
        })
        .expect("added");
    phone
        .events
        .execute(EventAction::Add {
            event: timed("feb", "February", "2027-02-16T19:00:00Z"),
        })
        .expect("added");
    let query = |start: &str, end: &str| phone.report(&ios!("report-query.xml").replace("@START@", start).replace("@END@", end));
    let december = query("20261201T000000Z", "20270101T000000Z");
    assert_eq!(december.status, 207, "{}", december.body);
    assert!(
        december.body.contains("dec.ics") && !december.body.contains("feb.ics"),
        "{}",
        december.body
    );
    let both = query("20261201T000000Z", "20270301T000000Z");
    assert!(both.body.contains("dec.ics") && both.body.contains("feb.ics"), "{}", both.body);
    let none = query("20300101T000000Z", "20300201T000000Z");
    assert!(!none.body.contains(".ics"), "{}", none.body);
}

#[test]
fn a_series_task_cannot_lay_out_stays_on_the_phone_after_its_first_meeting() {
    let phone = Phone::new();
    let odd = ios!("series-without-the-late-one.ics").replace("FREQ=WEEKLY;COUNT=6", "FREQ=HOURLY;INTERVAL=36");
    assert_eq!(phone.put("SERIES-1.ics", &[("If-None-Match", "*")], &odd).status, 201);
    let february = ios!("report-query.xml")
        .replace("@START@", "20270201T000000Z")
        .replace("@END@", "20270301T000000Z");
    let found = phone.report(&february);
    assert!(found.body.contains("SERIES-1.ics"), "{}", found.body);
}

#[test]
fn one_meeting_changed_in_task_keeps_the_alarm_its_series_has_on_the_phone() {
    let phone = Phone::new();
    let made = phone.put("SERIES-2.ics", &[("If-None-Match", "*")], ios!("series-with-alarm.ics"));
    assert_eq!(made.status, 201, "{}", made.body);
    phone
        .events
        .execute(EventAction::Edit {
            id: EventId("SERIES-2".into()),
            scope: Scope::This,
            occurrence: Some("2026-12-21".parse().expect("a date")),
            change: Change {
                title: Some("Choir (room 4)".into()),
                ..Change::default()
            },
            new_id: None,
        })
        .expect("edited");

    let got = phone.get("SERIES-2.ics");
    let changed = got
        .body
        .split("BEGIN:VEVENT")
        .find(|event| event.contains("RECURRENCE-ID:20261221T180000Z"));
    let changed = changed.unwrap_or_else(|| panic!("the changed meeting is in {}", got.body));
    assert!(
        changed.contains("SUMMARY:Choir (room 4)") && changed.contains("TRIGGER:-PT30M"),
        "{changed}"
    );

    // The phone saves the series as it was given it.
    let saved = phone.put("SERIES-2.ics", &[("If-Match", got.header("ETag"))], &got.body.replace("\r\n", "\n"));
    assert_eq!(saved.status, 204, "{}", saved.body);
    let calendar = phone.events.calendar();
    assert_eq!((calendar.len(), calendar.overrides_of(&EventId("SERIES-2".into())).len()), (2, 1));
}

#[test]
fn a_title_with_a_character_no_answer_can_hold_does_not_spoil_the_others() {
    let phone = Phone::new();
    phone.add(timed("setlist", "Set\u{b}list", "2026-12-16T19:00:00Z"));
    phone.add(timed("lunch", "Lunch", "2026-12-17T12:00:00Z"));
    let answer = phone.fetch(&["setlist.ics", "lunch.ics"]);
    assert!(
        answer.body.contains("SUMMARY:Setlist") && answer.body.contains("SUMMARY:Lunch"),
        "{}",
        answer.body
    );
    let odd = answer.body.chars().find(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
    assert_eq!(odd, None, "a phone refuses the whole answer for one of these");
}

#[test]
fn asking_for_many_events_at_once_reads_the_calendar_once() {
    let events = Shared(Arc::new(MemoryEvents::new()));
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Counted {
        events: events.clone(),
        reads: reads.clone(),
    };
    let phone = Phone {
        app: router(Arc::new(TaskStore::new(counted, FixedZones, clock)), check, Config::default()),
        events,
    };
    let names: Vec<String> = (0..50).map(|n| format!("e{n}.ics")).collect();
    for name in &names {
        phone.add(timed(name.trim_end_matches(".ics"), "Lunch", "2026-12-17T12:00:00Z"));
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let answer = phone.fetch(&names);
    assert_eq!(answer.body.matches("SUMMARY:Lunch").count(), 50);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn a_weekly_event_made_in_the_app_is_in_the_owners_zone_on_the_phone() {
    // The app says `local` when it doesn't know what the device's zone is called.
    let standard = Offset::hours_minutes(-5, 0);
    let daylight = Offset::hours_minutes(-4, 0);
    let zones = ZoneTable::new().with(
        "America/New_York",
        Rules {
            initial: standard,
            changes: vec![
                (at("2026-03-08T07:00:00Z"), daylight),
                (at("2026-11-01T06:00:00Z"), standard),
                (at("2027-03-14T07:00:00Z"), daylight),
                (at("2027-11-07T06:00:00Z"), standard),
            ],
        },
    );
    let events = Shared(Arc::new(MemoryEvents::new()));
    let store = TaskStore::new(events.clone(), zones, clock).floating(Zone::new("America/New_York"));
    let phone = Phone {
        app: router(Arc::new(store), check, Config::default()),
        events,
    };
    let start = Zoned::new(at("2026-12-14T14:00:00Z"), Zone::new("local"), standard);
    let end = start.plus(time::Duration::hours(1));
    let mut class = Event::new("class", "Class", When::Timed { start, end });
    class.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    phone.add(class);

    let got = phone.get("class.ics");
    assert!(
        got.body.contains("DTSTART;TZID=America/New_York:20261214T090000\r\n") && got.body.contains("TZID:America/New_York\r\n"),
        "nine in the morning in July too: {}",
        got.body
    );
}

// ── what is not the phone's to change ───────────────────────────────────

#[test]
fn an_apps_events_are_shown_and_cannot_be_changed_from_the_phone() {
    let phone = Phone::new();
    let mut set = timed("studio:set:cya", "Church set", "2026-12-20T15:00:00Z");
    set.app = Some(app_event("studio", "studio://set/cya", true));
    phone.events.execute(EventAction::Add { event: set }).expect("added");
    let name = "studio%3Aset%3Acya.ics";
    let got = phone.send("GET", &format!("{CAL}{name}"), &[], "");
    assert_eq!(got.status, 200, "{}", got.body);
    assert!(got.body.contains("SUMMARY:Church set"));
    let etag = got.header("ETag").to_string();

    let put = phone.put(
        name,
        &[("If-Match", &etag)],
        &ios!("new-event.ics").replace(NEW_ID, "studio:set:cya"),
    );
    assert_eq!(put.status, 403, "{}", put.body);
    assert!(put.body.contains("studio owns this event"), "{}", put.body);
    let delete = phone.send("DELETE", &format!("{CAL}{name}"), &[("If-Match", &etag)], "");
    assert_eq!(delete.status, 403);
    assert!(phone.events.get(EventId("studio:set:cya".into())).is_some());
}

#[test]
fn events_that_came_from_another_calendar_are_not_sent_back_to_it_through_the_phone() {
    let phone = Phone::new();
    let mut imported = timed("u-google", "From Google", "2026-12-16T19:00:00Z");
    imported.outside = Some(elsewhere("u-google"));
    phone.events.execute(EventAction::Add { event: imported }).expect("added");
    let mut gone = timed("u-gone", "Removed there", "2026-12-16T19:00:00Z");
    gone.tombstone = Some(Instant(1));
    phone.events.execute(EventAction::Add { event: gone }).expect("added");
    let members = phone.propfind(CAL, "1", ios!("propfind-members.xml"));
    assert!(
        !members.body.contains("u-google") && !members.body.contains("u-gone"),
        "{}",
        members.body
    );
    assert_eq!(phone.send("GET", &format!("{CAL}u-google.ics"), &[], "").status, 404);
    assert_eq!(SLUG, "task");
}

#[test]
fn an_event_brought_over_from_an_older_app_is_on_the_phone_and_remembers_where_it_is_from() {
    let phone = Phone::new();
    let mut service = timed("service", "Sunday service", "2026-12-20T15:00:00Z");
    let from = Outside {
        integration: "planning".into(),
        calendar: String::new(),
        href: String::new(),
        etag: None,
        uid: "plan-77".into(),
        extra: Vec::new(),
    };
    service.outside = Some(from.clone());
    phone.add(service);
    let got = phone.get("service.ics");
    assert_eq!(got.status, 200, "{}", got.body);

    let edit = ios!("new-event.ics").replace(NEW_ID, "plan-77");
    let put = phone.put("service.ics", &[("If-Match", got.header("ETag"))], &edit);
    assert_eq!(put.status, 204, "{}", put.body);
    let kept = phone.events.get(EventId("service".into())).expect("the same event");
    assert_eq!(kept.title, "Band rehearsal");
    let outside = kept.outside.expect("it is still known where it came from");
    assert!(outside.is_same_event(&from), "{outside:?}");
    assert!(outside.extra.iter().any(|(name, _)| name == "BEGIN:VALARM"), "{:?}", outside.extra);
}

#[test]
fn the_server_can_be_mounted_where_the_app_wants_it() {
    let events = Shared(Arc::new(MemoryEvents::new()));
    let store = TaskStore::new(events, FixedZones, clock);
    let app = router(
        Arc::new(store),
        check,
        Config {
            prefix: "/caldav".into(),
            realm: "Home".into(),
        },
    );
    let phone = Phone {
        app,
        events: Shared(Arc::new(MemoryEvents::new())),
    };
    let well_known = phone.send_with("PROPFIND", "/.well-known/caldav", None, &[], "");
    assert_eq!(well_known.header("Location"), "/caldav/");
    let principal = phone.propfind("/caldav/", "0", ios!("propfind-principal-url.xml"));
    assert!(principal.body.contains("/caldav/principals/me/"), "{}", principal.body);
    assert_eq!(
        phone.send_with("GET", "/dav/", None, &[], "").status,
        404,
        "nothing is answered outside the prefix"
    );
}
