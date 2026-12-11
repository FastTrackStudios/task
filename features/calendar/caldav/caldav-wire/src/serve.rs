//! A CalDAV server's request handler, over a [`Store`].
//!
//! It answers what a phone's calendar app, DAVx5 and our own client send:
//! discovery (`/.well-known/caldav`, the principal, the calendar home),
//! `PROPFIND`, the `calendar-query`, `calendar-multiget` and
//! `sync-collection` reports, and `GET`, `PUT`, `DELETE` with ETags. What is
//! stored, and how an ETag or a sync token comes to be, is the store's.
//! Who is asking is decided before: [`handle`] is told the user.
//!
//! The layout under the prefix (`/dav`):
//!
//! ```text
//! /dav/                                  root: where the principal is
//! /dav/principals/<user>/                principal: where the calendar home is
//! /dav/calendars/<user>/                 calendar home
//! /dav/calendars/<user>/<calendar>/      a calendar
//! /dav/calendars/<user>/<calendar>/<name>.ics
//! ```
//!
//! Not answered, on purpose (and said so, not faked): scheduling (invitations,
//! the inbox and outbox, free-busy), access control, making or deleting a
//! calendar or changing its name or colour from the phone, locks.

use event::{Calendar, Event, Window};
use time::{Instant, Interval, Zone, Zones};

use crate::{
    dav::{self, Entry, Multistatus, Props, Range, Report, Value, apple, caldav, calendarserver, dav as dav_name},
    http::{Request, Response},
    xml::Name,
};

/// What a calendar is called, and how far its changes have come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarInfo {
    /// The path segment.
    pub slug: String,
    pub name: String,
    /// `#RRGGBBAA`.
    pub color: Option<String>,
    pub description: Option<String>,
    /// Changes whenever anything in the calendar does (`getctag`).
    pub ctag: String,
    /// Where the changes stand now (`sync-token`); none when the store
    /// can't list changes since a token, and the calendar says so by having none.
    pub sync_token: Option<String>,
    pub writable: bool,
}

/// A resource's name and version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    /// The last path segment: `abc.ics`.
    pub name: String,
    /// With its quotes: `"1a2b"`.
    pub etag: String,
}

/// A resource, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub meta: Meta,
    pub ics: String,
}

/// What changed in a calendar since a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub token: String,
    pub changed: Vec<Meta>,
    /// Names of resources that are gone.
    pub removed: Vec<String>,
}

/// What a write is conditional on (`If-Match`, `If-None-Match`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precondition {
    None,
    /// Only if it is at this version.
    Version(String),
    /// Only if it isn't there.
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("the resource isn't at the version the request expected")]
    PreconditionFailed,
    #[error("not a calendar object this server can keep: {0}")]
    Invalid(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("no such calendar or resource")]
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChangesError {
    /// The server doesn't know that token (it is old, or from another run): start over.
    #[error("the sync token isn't one this server can continue from")]
    StaleToken,
    #[error("no such calendar")]
    NoSuchCalendar,
}

/// Where the calendars are kept.
pub trait Store {
    fn calendars(&self) -> Vec<CalendarInfo>;
    /// What is in a calendar; none when there is no such calendar.
    fn items(&self, calendar: &str) -> Option<Vec<Meta>>;
    fn get(&self, calendar: &str, name: &str) -> Option<Item>;
    /// Everything (no token), or what changed since one.
    ///
    /// # Errors
    ///
    /// [`ChangesError`] when the token is not continuable, or the calendar not there.
    fn changes(&self, calendar: &str, since: Option<&str>) -> Result<Changes, ChangesError>;
    /// The resources whose events are of `component` and overlap `range`.
    fn query(&self, calendar: &str, component: Option<&str>, range: Option<Range>) -> Option<Vec<Item>>;
    /// Keep a resource (made or replaced): its new version, and whether it is new.
    ///
    /// # Errors
    ///
    /// [`WriteError`] when the precondition fails or it can't be kept.
    fn put(&self, calendar: &str, name: &str, ics: &str, precondition: &Precondition) -> Result<(Meta, bool), WriteError>;
    /// # Errors
    ///
    /// [`WriteError`] when it isn't at the version, isn't there, or can't be removed.
    fn delete(&self, calendar: &str, name: &str, if_match: Option<&str>) -> Result<(), WriteError>;
}

/// Who is asking, and where the server is mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub user: String,
    /// `/dav`: no trailing slash.
    pub prefix: String,
}

/// `Allow` and `DAV`: what is on offer.
const ALLOW: &str = "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, REPORT";
const CAPABILITIES: &str = "1, 3, calendar-access";
const XML: &str = "application/xml; charset=utf-8";
const ICS: &str = "text/calendar; charset=utf-8";

/// Where a path points.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Root,
    Principal,
    Home,
    Calendar(String),
    Item(String, String),
}

impl Session {
    /// The path of the root.
    pub fn root_href(&self) -> String {
        format!("{}/", self.prefix)
    }

    /// The path of the principal.
    pub fn principal_href(&self) -> String {
        format!("{}/principals/{}/", self.prefix, encode(&self.user))
    }

    /// The path of the home.
    pub fn home_href(&self) -> String {
        format!("{}/calendars/{}/", self.prefix, encode(&self.user))
    }

    /// The path of a calendar.
    pub fn calendar_href(&self, slug: &str) -> String {
        format!("{}{}/", self.home_href(), encode(slug))
    }

    /// The path of a resource in it.
    pub fn item_href(&self, slug: &str, name: &str) -> String {
        format!("{}{}", self.calendar_href(slug), encode(name))
    }

    /// The calendar a path or URL is, or is in.
    pub fn calendar_of(&self, url: &str) -> Option<String> {
        match self.target(url)? {
            Target::Calendar(slug) | Target::Item(slug, _) => Some(slug),
            _ => None,
        }
    }

    /// The calendar and resource name a path or URL points at.
    pub fn item_of(&self, url: &str) -> Option<(String, String)> {
        match self.target(url)? {
            Target::Item(slug, name) => Some((slug, name)),
            _ => None,
        }
    }

    /// What a path or URL points at, if it is anything of ours.
    fn target(&self, url: &str) -> Option<Target> {
        let path = path_of(url);
        let rest = path.strip_prefix(self.prefix.as_str())?;
        let parts: Vec<String> = rest.split('/').filter(|part| !part.is_empty()).map(decode).collect::<Option<_>>()?;
        match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            [] => Some(Target::Root),
            ["principals", user] if *user == self.user => Some(Target::Principal),
            ["calendars", user] if *user == self.user => Some(Target::Home),
            ["calendars", user, calendar] if *user == self.user => Some(Target::Calendar((*calendar).to_string())),
            ["calendars", user, calendar, name] if *user == self.user => Some(Target::Item((*calendar).to_string(), (*name).to_string())),
            _ => None,
        }
    }
}

/// The path of a request target or a whole URL, without its query.
fn path_of(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    match path.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |at| &rest[at..]),
        None => path,
    }
}

/// Percent-encode a path segment.
fn encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'~' | b'@' | b'=' | b'+' | b',' | b'$' | b'!' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = segment.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Answer one request.
pub fn handle(store: &impl Store, session: &Session, request: &Request) -> Response {
    if path_of(&request.url) == "/.well-known/caldav" {
        return Response::new(301).with_header("Location", &session.root_href());
    }
    let Some(target) = session.target(&request.url) else {
        return Response::new(404);
    };
    match (request.method.to_ascii_uppercase().as_str(), &target) {
        ("OPTIONS", _) => Response::new(200).with_header("DAV", CAPABILITIES).with_header("Allow", ALLOW),
        ("PROPFIND", _) => propfind(store, session, request, &target),
        ("REPORT", Target::Calendar(calendar)) => report(store, session, request, calendar),
        ("GET" | "HEAD", Target::Item(calendar, name)) => match store.get(calendar, name) {
            Some(item) => {
                let response = Response::new(200).with_header("ETag", &item.meta.etag);
                if request.method.eq_ignore_ascii_case("HEAD") {
                    response.with_header("Content-Type", ICS)
                } else {
                    response.with_body(ICS, item.ics)
                }
            }
            None => Response::new(404),
        },
        ("PUT", Target::Item(calendar, name)) => put(store, request, calendar, name),
        ("DELETE", Target::Item(calendar, name)) => {
            let if_match = request.header("If-Match").filter(|value| value.trim() != "*");
            match store.delete(calendar, name, if_match) {
                Ok(()) => Response::new(204),
                Err(why) => write_failure(&why),
            }
        }
        ("PROPPATCH" | "MKCALENDAR" | "MKCOL", _) => Response::new(403).with_body(
            XML,
            dav::error_body(
                "not-supported",
                "This server keeps one calendar of Task's events; changing or making calendars is done in Task.",
            ),
        ),
        _ => Response::new(405).with_header("Allow", ALLOW),
    }
}

fn write_failure(why: &WriteError) -> Response {
    match why {
        WriteError::PreconditionFailed => Response::new(412),
        WriteError::NotFound => Response::new(404),
        WriteError::Forbidden(message) => Response::new(403).with_body(XML, dav::error_body("forbidden", message)),
        WriteError::Invalid(message) => Response::new(403).with_body(
            XML,
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:error xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><C:valid-calendar-data/><D:responsedescription>{}</D:responsedescription></D:error>\n",
                crate::xml::escape(message)
            ),
        ),
    }
}

fn put(store: &impl Store, request: &Request, calendar: &str, name: &str) -> Response {
    let Ok(ics) = std::str::from_utf8(&request.body) else {
        return write_failure(&WriteError::Invalid("not UTF-8".into()));
    };
    let precondition = match (
        request.header("If-None-Match").map(str::trim),
        request.header("If-Match").map(str::trim),
    ) {
        (Some("*"), _) => Precondition::Absent,
        (_, Some(etag)) if etag != "*" => Precondition::Version(etag.to_string()),
        _ => Precondition::None,
    };
    match store.put(calendar, name, ics, &precondition) {
        Ok((meta, created)) => Response::new(if created { 201 } else { 204 }).with_header("ETag", &meta.etag),
        Err(why) => write_failure(&why),
    }
}

// ── PROPFIND ────────────────────────────────────────────────────────────

/// One resource, and every property of it this server has.
struct Described {
    href: String,
    props: Vec<(Name, Value)>,
}

fn collection(kind: &[Name]) -> Value {
    let mut names = vec![dav_name("collection")];
    names.extend(kind.iter().cloned());
    Value::Names(names)
}

fn describe_root(session: &Session) -> Described {
    Described {
        href: session.root_href(),
        props: vec![
            (dav_name("resourcetype"), collection(&[])),
            (dav_name("displayname"), Value::text("Task")),
            (dav_name("current-user-principal"), Value::href(session.principal_href())),
        ],
    }
}

fn describe_principal(session: &Session) -> Described {
    let me = Value::href(session.principal_href());
    Described {
        href: session.principal_href(),
        props: vec![
            (dav_name("resourcetype"), collection(&[dav_name("principal")])),
            (dav_name("displayname"), Value::text(session.user.clone())),
            (dav_name("current-user-principal"), me.clone()),
            (dav_name("principal-URL"), me.clone()),
            (dav_name("owner"), me.clone()),
            (caldav("calendar-home-set"), Value::href(session.home_href())),
            (caldav("calendar-user-address-set"), me),
        ],
    }
}

fn describe_home(session: &Session) -> Described {
    Described {
        href: session.home_href(),
        props: vec![
            (dav_name("resourcetype"), collection(&[])),
            (dav_name("displayname"), Value::text("Calendars")),
            (dav_name("owner"), Value::href(session.principal_href())),
            (dav_name("current-user-principal"), Value::href(session.principal_href())),
            (dav_name("current-user-privilege-set"), Value::Privileges(vec![dav_name("read")])),
        ],
    }
}

fn describe_calendar(session: &Session, info: &CalendarInfo) -> Described {
    let mut privileges = vec![dav_name("read")];
    if info.writable {
        privileges.extend([dav_name("write"), dav_name("write-content"), dav_name("bind"), dav_name("unbind")]);
    }
    let mut reports = vec![caldav("calendar-query"), caldav("calendar-multiget")];
    if info.sync_token.is_some() {
        reports.push(dav_name("sync-collection"));
    }
    let mut props = vec![
        (dav_name("resourcetype"), collection(&[caldav("calendar")])),
        (dav_name("displayname"), Value::text(info.name.clone())),
        (calendarserver("getctag"), Value::text(info.ctag.clone())),
        (caldav("supported-calendar-component-set"), Value::Components(vec!["VEVENT".into()])),
        (dav_name("supported-report-set"), Value::Reports(reports)),
        (dav_name("owner"), Value::href(session.principal_href())),
        (dav_name("current-user-principal"), Value::href(session.principal_href())),
        (dav_name("current-user-privilege-set"), Value::Privileges(privileges)),
    ];
    if let Some(token) = &info.sync_token {
        props.push((dav_name("sync-token"), Value::text(token.clone())));
    }
    if let Some(color) = &info.color {
        props.push((apple("calendar-color"), Value::text(color.clone())));
    }
    if let Some(description) = &info.description {
        props.push((caldav("calendar-description"), Value::text(description.clone())));
    }
    Described {
        href: session.calendar_href(&info.slug),
        props,
    }
}

fn describe_item(session: &Session, calendar: &str, meta: &Meta) -> Described {
    Described {
        href: session.item_href(calendar, &meta.name),
        props: vec![
            (dav_name("resourcetype"), Value::Names(Vec::new())),
            (dav_name("getetag"), Value::text(meta.etag.clone())),
            (
                dav_name("getcontenttype"),
                Value::text("text/calendar; charset=utf-8; component=VEVENT"),
            ),
        ],
    }
}

/// Keep what was asked for; the rest is reported missing (404), not an error.
fn answer(described: Described, asked: &Props, extra: impl Fn(&Name) -> Option<Value>) -> Entry {
    match asked {
        Props::All => Entry::found(&described.href, described.props, Vec::new()),
        Props::Names => {
            let names: Vec<(Name, Value)> = described
                .props
                .into_iter()
                .map(|(name, _)| (name, Value::Text(String::new())))
                .collect();
            Entry::found(&described.href, names, Vec::new())
        }
        Props::Only(names) => {
            let (mut found, mut missing) = (Vec::new(), Vec::new());
            for name in names {
                match described
                    .props
                    .iter()
                    .find(|(have, _)| have == name)
                    .map(|(_, value)| value.clone())
                    .or_else(|| extra(name))
                {
                    Some(value) => found.push((name.clone(), value)),
                    None => missing.push(name.clone()),
                }
            }
            Entry::found(&described.href, found, missing)
        }
    }
}

fn multistatus(entries: Vec<Entry>, sync_token: Option<String>) -> Response {
    Response::new(207)
        .with_header("DAV", CAPABILITIES)
        .with_body(XML, Multistatus { entries, sync_token }.to_xml())
}

fn propfind(store: &impl Store, session: &Session, request: &Request, target: &Target) -> Response {
    let depth = request.header("Depth").map_or("infinity", str::trim);
    if depth.eq_ignore_ascii_case("infinity") {
        return Response::new(403).with_body(
            XML,
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:error xmlns:D=\"DAV:\"><D:propfind-finite-depth/></D:error>\n",
        );
    }
    let children = depth == "1";
    let Ok(asked) = dav::parse_propfind(&request.body) else {
        return Response::new(400);
    };
    let plain = |described: Described| answer(described, &asked, |_| None);
    let mut entries = Vec::new();
    match target {
        Target::Root => entries.push(plain(describe_root(session))),
        Target::Principal => entries.push(plain(describe_principal(session))),
        Target::Home => {
            entries.push(plain(describe_home(session)));
            if children {
                entries.extend(store.calendars().iter().map(|info| plain(describe_calendar(session, info))));
            }
        }
        Target::Calendar(slug) => {
            let Some(info) = store.calendars().into_iter().find(|info| &info.slug == slug) else {
                return Response::new(404);
            };
            entries.push(plain(describe_calendar(session, &info)));
            if children {
                for meta in store.items(slug).unwrap_or_default() {
                    // The body only when it was asked for by name.
                    let data = || store.get(slug, &meta.name).map(|item| Value::Text(item.ics));
                    entries.push(answer(describe_item(session, slug, &meta), &asked, |name| {
                        name.is(dav::CALDAV, "calendar-data").then(data).flatten()
                    }));
                }
            }
        }
        Target::Item(slug, name) => {
            let Some(item) = store.get(slug, name) else {
                return Response::new(404);
            };
            let ics = item.ics.clone();
            entries.push(answer(describe_item(session, slug, &item.meta), &asked, |name| {
                name.is(dav::CALDAV, "calendar-data").then(|| Value::Text(ics.clone()))
            }));
        }
    }
    multistatus(entries, None)
}

// ── REPORT ──────────────────────────────────────────────────────────────

fn report(store: &impl Store, session: &Session, request: &Request, calendar: &str) -> Response {
    let Ok(parsed) = dav::parse_report(&request.body) else {
        return Response::new(400).with_body(XML, dav::error_body("supported-report", "this report isn't answered"));
    };
    let describe = |meta: &Meta, props: &[Name], ics: Option<&str>| {
        let mut found = vec![];
        let mut missing = vec![];
        let described = describe_item(session, calendar, meta);
        for name in props {
            if name.is(dav::CALDAV, "calendar-data") {
                match ics {
                    Some(ics) => found.push((name.clone(), Value::Text(ics.to_string()))),
                    None => missing.push(name.clone()),
                }
            } else if let Some((_, value)) = described.props.iter().find(|(have, _)| have == name) {
                found.push((name.clone(), value.clone()));
            } else {
                missing.push(name.clone());
            }
        }
        Entry::found(&described.href, found, missing)
    };
    match parsed {
        Report::SyncCollection { token, props } => match store.changes(calendar, token.as_deref()) {
            Ok(changes) => {
                let mut entries: Vec<Entry> = Vec::new();
                for meta in &changes.changed {
                    let ics = props
                        .iter()
                        .any(|name| name.is(dav::CALDAV, "calendar-data"))
                        .then(|| store.get(calendar, &meta.name).map(|item| item.ics))
                        .flatten();
                    entries.push(describe(meta, &props, ics.as_deref()));
                }
                entries.extend(
                    changes
                        .removed
                        .iter()
                        .map(|name| Entry::status(&session.item_href(calendar, name), 404)),
                );
                multistatus(entries, Some(changes.token))
            }
            Err(ChangesError::StaleToken) => {
                Response::new(403).with_body(XML, dav::error_body("valid-sync-token", "start again without a token"))
            }
            Err(ChangesError::NoSuchCalendar) => Response::new(404),
        },
        Report::Multiget { hrefs, props } => {
            let mut entries = Vec::new();
            for href in hrefs {
                match session.target(&href) {
                    Some(Target::Item(slug, name)) if slug == calendar => match store.get(&slug, &name) {
                        Some(item) => entries.push(describe(&item.meta, &props, Some(&item.ics))),
                        None => entries.push(Entry::status(&href, 404)),
                    },
                    _ => entries.push(Entry::status(&href, 404)),
                }
            }
            multistatus(entries, None)
        }
        Report::Query { props, component, range } => match store.query(calendar, component.as_deref(), range) {
            Some(items) => multistatus(
                items.iter().map(|item| describe(&item.meta, &props, Some(&item.ics))).collect(),
                None,
            ),
            None => Response::new(404),
        },
    }
}

/// Whether a calendar object (its series and changed meetings) has a
/// meeting of `component` (`VEVENT`, or any) inside `range`: what a store
/// answers a `calendar-query` with. A series counts when one of its
/// meetings is inside.
pub fn matches(events: &[Event], zones: &impl Zones, component: Option<&str>, range: Option<Range>) -> bool {
    if component.is_some_and(|component| !component.eq_ignore_ascii_case("VEVENT")) {
        return false;
    }
    let Some(range) = range else { return true };
    let calendar = Calendar::from_events(events.iter().cloned());
    let window = Window::new(
        range.start.unwrap_or(Instant(0)),
        range.end.unwrap_or(Instant(4_102_444_800)),
        Zone::utc(),
    );
    !calendar.range(zones, &window, &[]).is_empty()
}

/// Whether an event from `start` to `end` is inside `range`, by the calendar
/// rule (`time::Interval::overlaps`): for a store answering a
/// `calendar-query`.
pub fn overlaps(range: Range, start: Instant, end: Instant) -> bool {
    let window = Interval {
        start: range.start.unwrap_or(Instant(i64::MIN)),
        end: range.end.unwrap_or(Instant(i64::MAX)),
    };
    Interval {
        start,
        end: end.max(start),
    }
    .overlaps(&window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_percent_encoded_and_decoded() {
        for name in ["plain.ics", "a b&c.ics", "ünï.ics", "7q1f0a4c2d@google.com.ics", "100%.ics"] {
            assert_eq!(decode(&encode(name)).as_deref(), Some(name), "{name}");
        }
        assert_eq!(encode("a b/c"), "a%20b%2Fc");
        assert_eq!(decode("%zz"), None);
    }

    #[test]
    fn a_path_is_a_target_only_inside_the_prefix_and_for_the_user() {
        let session = Session {
            user: "me".into(),
            prefix: "/dav".into(),
        };
        assert_eq!(session.target("/dav/"), Some(Target::Root));
        assert_eq!(session.target("/dav"), Some(Target::Root));
        assert_eq!(session.target("/dav/principals/me/"), Some(Target::Principal));
        assert_eq!(session.target("/dav/calendars/me"), Some(Target::Home));
        assert_eq!(session.target("/dav/calendars/me/task/"), Some(Target::Calendar("task".into())));
        assert_eq!(
            session.target("https://host.example/dav/calendars/me/task/a%20b.ics"),
            Some(Target::Item("task".into(), "a b.ics".into())),
            "a whole URL, as a multiget may send, and an encoded name"
        );
        assert_eq!(session.target("/dav/calendars/you/task/"), None, "someone else's");
        assert_eq!(session.target("/elsewhere/"), None);
    }

    #[test]
    fn a_time_range_overlaps_by_the_calendar_rule() {
        let range = Range {
            start: Some(Instant(100)),
            end: Some(Instant(200)),
        };
        assert!(overlaps(range, Instant(50), Instant(150)));
        assert!(overlaps(range, Instant(150), Instant(250)));
        assert!(!overlaps(range, Instant(50), Instant(100)), "ending as it starts is not overlap");
        assert!(!overlaps(range, Instant(200), Instant(300)), "starting as it ends is not overlap");
        assert!(overlaps(range, Instant(100), Instant(100)), "an instant event at the start is in");
        assert!(overlaps(Range::default(), Instant(0), Instant(1)));
    }
}
