//! The bodies of WebDAV and CalDAV: what a `PROPFIND` asks, what a `REPORT`
//! asks, and the multistatus that answers either. Written by a server and
//! read by a client, from the same types.

use time::Instant;

use crate::xml::{self, Name, Node, XmlError, escape};

pub const DAV: &str = "DAV:";
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
/// Apple's calendar server extensions: `getctag`.
pub const CALENDARSERVER: &str = "http://calendarserver.org/ns/";
/// Apple's iCal extensions: `calendar-color`.
pub const APPLE: &str = "http://apple.com/ns/ical/";

pub fn dav(local: &str) -> Name {
    Name::new(DAV, local)
}

pub fn caldav(local: &str) -> Name {
    Name::new(CALDAV, local)
}

pub fn calendarserver(local: &str) -> Name {
    Name::new(CALENDARSERVER, local)
}

pub fn apple(local: &str) -> Name {
    Name::new(APPLE, local)
}

/// An element name as it is written: the prefix the four namespaces get on
/// the root element, or its own declaration for any other.
fn tag(name: &Name) -> (String, String) {
    let prefix = match name.ns.as_str() {
        DAV => "D",
        CALDAV => "C",
        CALENDARSERVER => "CS",
        APPLE => "A",
        _ => return (format!("x:{}", name.local), format!(" xmlns:x=\"{}\"", escape(&name.ns))),
    };
    (format!("{prefix}:{}", name.local), String::new())
}

fn empty(name: &Name) -> String {
    let (tag, declaration) = tag(name);
    format!("<{tag}{declaration}/>")
}

fn wrap(name: &Name, inner: &str) -> String {
    let (tag, declaration) = tag(name);
    format!("<{tag}{declaration}>{inner}</{tag}>")
}

fn document(root: &str, inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<{root} xmlns:D=\"{DAV}\" xmlns:C=\"{CALDAV}\" xmlns:CS=\"{CALENDARSERVER}\" xmlns:A=\"{APPLE}\">{inner}</{root}>\n"
    )
}

/// A `D:error` body naming what was violated.
pub fn error_body(precondition: &str, message: &str) -> String {
    document(
        "D:error",
        &format!(
            "<D:{precondition}/><D:responsedescription>{}</D:responsedescription>",
            escape(message)
        ),
    )
}

// ── what a PROPFIND asks ────────────────────────────────────────────────

/// Which properties a `PROPFIND` wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Props {
    /// `allprop`, or no body at all: every property that is cheap to give.
    All,
    /// `propname`: only their names.
    Names,
    /// These.
    Only(Vec<Name>),
}

/// # Errors
///
/// [`XmlError`] when the body isn't a `propfind`.
pub fn parse_propfind(body: &[u8]) -> Result<Props, XmlError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Props::All);
    }
    let root = xml::parse(body)?;
    if !root.name.is(DAV, "propfind") {
        return Err(XmlError(format!("a {} where a propfind was expected", root.name.local)));
    }
    if root.child(DAV, "propname").is_some() {
        return Ok(Props::Names);
    }
    match root.child(DAV, "prop") {
        Some(prop) => Ok(Props::Only(prop.children.iter().map(|child| child.name.clone()).collect())),
        None => Ok(Props::All),
    }
}

pub fn propfind_body(props: &[Name]) -> String {
    let inner: String = props.iter().map(empty).collect();
    document("D:propfind", &wrap(&dav("prop"), &inner))
}

// ── what a REPORT asks ──────────────────────────────────────────────────

/// A `time-range`: events that overlap it. Either end may be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Range {
    pub start: Option<Instant>,
    pub end: Option<Instant>,
}

/// What a `REPORT` asks for. Others (`free-busy-query`, `expand-property`)
/// aren't read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// What changed since a token (none: everything). RFC 6578.
    SyncCollection { token: Option<String>, props: Vec<Name> },
    /// These resources, whole.
    Multiget { hrefs: Vec<String>, props: Vec<Name> },
    /// Events that match: of a component (`VEVENT`), overlapping a range.
    Query {
        props: Vec<Name>,
        component: Option<String>,
        range: Option<Range>,
    },
}

/// # Errors
///
/// [`XmlError`] when the body isn't XML, or is a report this doesn't read.
pub fn parse_report(body: &[u8]) -> Result<Report, XmlError> {
    let root = xml::parse(body)?;
    let props = |root: &Node| -> Vec<Name> {
        root.child(DAV, "prop")
            .map(|prop| prop.children.iter().map(|child| child.name.clone()).collect())
            .unwrap_or_default()
    };
    if root.name.is(DAV, "sync-collection") {
        let token = root.child(DAV, "sync-token").map(Node::trimmed).filter(|token| !token.is_empty());
        return Ok(Report::SyncCollection {
            token: token.map(str::to_string),
            props: props(&root),
        });
    }
    if root.name.is(CALDAV, "calendar-multiget") {
        return Ok(Report::Multiget {
            hrefs: root.children_named(DAV, "href").map(|href| href.trimmed().to_string()).collect(),
            props: props(&root),
        });
    }
    if root.name.is(CALDAV, "calendar-query") {
        // filter > comp-filter VCALENDAR > comp-filter VEVENT > time-range
        let calendar = root.child(CALDAV, "filter").and_then(|filter| filter.child(CALDAV, "comp-filter"));
        let component = calendar.and_then(|calendar| calendar.child(CALDAV, "comp-filter"));
        let range = component
            .and_then(|component| component.child(CALDAV, "time-range"))
            .map(|range| Range {
                start: range.attr("start").and_then(ical::parse_utc),
                end: range.attr("end").and_then(ical::parse_utc),
            });
        return Ok(Report::Query {
            props: props(&root),
            component: component.and_then(|component| component.attr("name")).map(str::to_string),
            range,
        });
    }
    Err(XmlError(format!("{} isn't a report this server answers", root.name.local)))
}

pub fn report_body(report: &Report) -> String {
    match report {
        Report::SyncCollection { token, props } => document(
            "D:sync-collection",
            &format!(
                "<D:sync-token>{}</D:sync-token><D:sync-level>1</D:sync-level>{}",
                escape(token.as_deref().unwrap_or("")),
                wrap(&dav("prop"), &props.iter().map(empty).collect::<String>())
            ),
        ),
        Report::Multiget { hrefs, props } => document(
            "C:calendar-multiget",
            &format!(
                "{}{}",
                wrap(&dav("prop"), &props.iter().map(empty).collect::<String>()),
                hrefs
                    .iter()
                    .map(|href| format!("<D:href>{}</D:href>", escape(href)))
                    .collect::<String>()
            ),
        ),
        Report::Query { props, component, range } => {
            let time = range.map_or_else(String::new, |range| {
                let attr =
                    |name: &str, at: Option<Instant>| at.map_or_else(String::new, |at| format!(" {name}=\"{}\"", ical::format_utc(at)));
                format!("<C:time-range{}{}/>", attr("start", range.start), attr("end", range.end))
            });
            let inner = match component {
                Some(component) => format!("<C:comp-filter name=\"{}\">{time}</C:comp-filter>", escape(component)),
                None => String::new(),
            };
            document(
                "C:calendar-query",
                &format!(
                    "{}<C:filter><C:comp-filter name=\"VCALENDAR\">{inner}</C:comp-filter></C:filter>",
                    wrap(&dav("prop"), &props.iter().map(empty).collect::<String>())
                ),
            )
        }
    }
}

// ── what answers either ─────────────────────────────────────────────────

/// A property's value, for the few shapes properties have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// `<D:href>`s: a principal, a home set, an owner.
    Hrefs(Vec<String>),
    /// `resourcetype`: the empty elements inside it (`collection`, `calendar`).
    Names(Vec<Name>),
    /// `supported-calendar-component-set`: `VEVENT`.
    Components(Vec<String>),
    /// `supported-report-set`.
    Reports(Vec<Name>),
    /// `current-user-privilege-set`.
    Privileges(Vec<Name>),
}

impl Value {
    pub fn text(text: impl Into<String>) -> Value {
        Value::Text(text.into())
    }

    pub fn href(href: impl Into<String>) -> Value {
        Value::Hrefs(vec![href.into()])
    }

    fn to_xml(&self) -> String {
        match self {
            Value::Text(text) => escape(text),
            Value::Hrefs(hrefs) => hrefs.iter().map(|href| format!("<D:href>{}</D:href>", escape(href))).collect(),
            Value::Names(names) => names.iter().map(empty).collect(),
            Value::Components(components) => components
                .iter()
                .map(|name| format!("<C:comp name=\"{}\"/>", escape(name)))
                .collect(),
            Value::Reports(reports) => reports
                .iter()
                .map(|report| format!("<D:supported-report><D:report>{}</D:report></D:supported-report>", empty(report)))
                .collect(),
            Value::Privileges(privileges) => privileges
                .iter()
                .map(|privilege| format!("<D:privilege>{}</D:privilege>", empty(privilege)))
                .collect(),
        }
    }

    /// What a property of that name holds, read.
    fn read(name: &Name, node: &Node) -> Value {
        let names = |node: &Node| node.children.iter().map(|child| child.name.clone()).collect::<Vec<_>>();
        match (name.ns.as_str(), name.local.as_str()) {
            (DAV, "resourcetype") => Value::Names(names(node)),
            (CALDAV, "supported-calendar-component-set") => Value::Components(
                node.children_named(CALDAV, "comp")
                    .filter_map(|comp| comp.attr("name"))
                    .map(str::to_string)
                    .collect(),
            ),
            (DAV, "supported-report-set") => Value::Reports(
                node.children_named(DAV, "supported-report")
                    .filter_map(|supported| supported.child(DAV, "report"))
                    .flat_map(names)
                    .collect(),
            ),
            (DAV, "current-user-privilege-set") => Value::Privileges(node.children_named(DAV, "privilege").flat_map(names).collect()),
            _ if node.child(DAV, "href").is_some() => {
                Value::Hrefs(node.children_named(DAV, "href").map(|href| href.trimmed().to_string()).collect())
            }
            _ => Value::Text(node.trimmed().to_string()),
        }
    }
}

/// Properties with one status: those found (a value each), or those not
/// (404, no value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropStat {
    pub status: u16,
    pub props: Vec<(Name, Option<Value>)>,
}

/// One resource's part of a multistatus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub href: String,
    /// A status for the whole resource: `404` in a `sync-collection` is "it was removed".
    pub status: Option<u16>,
    pub propstats: Vec<PropStat>,
}

impl Entry {
    pub fn found(href: &str, props: Vec<(Name, Value)>, missing: Vec<Name>) -> Entry {
        let mut propstats = vec![PropStat {
            status: 200,
            props: props.into_iter().map(|(name, value)| (name, Some(value))).collect(),
        }];
        if !missing.is_empty() {
            propstats.push(PropStat {
                status: 404,
                props: missing.into_iter().map(|name| (name, None)).collect(),
            });
        }
        if propstats[0].props.is_empty() {
            propstats.remove(0);
        }
        Entry {
            href: href.to_string(),
            status: None,
            propstats,
        }
    }

    /// Gone, or never there.
    pub fn status(href: &str, status: u16) -> Entry {
        Entry {
            href: href.to_string(),
            status: Some(status),
            propstats: Vec::new(),
        }
    }

    /// A property the server found (status 200).
    pub fn prop(&self, name: &Name) -> Option<&Value> {
        self.propstats
            .iter()
            .filter(|propstat| (200..300).contains(&propstat.status))
            .flat_map(|propstat| &propstat.props)
            .find(|(have, _)| have == name)
            .and_then(|(_, value)| value.as_ref())
    }

    pub fn text(&self, name: &Name) -> Option<&str> {
        match self.prop(name)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn hrefs(&self, name: &Name) -> &[String] {
        match self.prop(name) {
            Some(Value::Hrefs(hrefs)) => hrefs,
            _ => &[],
        }
    }

    /// Whether the resource is of this kind (`collection`, `calendar`).
    pub fn is_a(&self, kind: &Name) -> bool {
        matches!(self.prop(&dav("resourcetype")), Some(Value::Names(names)) if names.contains(kind))
    }

    /// Reported as not there.
    pub fn is_gone(&self) -> bool {
        self.status == Some(404)
    }
}

/// A `207 Multi-Status` body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Multistatus {
    pub entries: Vec<Entry>,
    /// A `sync-collection` answer's new token.
    pub sync_token: Option<String>,
}

fn status_line(status: u16) -> String {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        412 => "Precondition Failed",
        424 => "Failed Dependency",
        507 => "Insufficient Storage",
        _ => "Status",
    };
    format!("HTTP/1.1 {status} {reason}")
}

impl Multistatus {
    pub fn to_xml(&self) -> String {
        let mut inner = String::new();
        for entry in &self.entries {
            inner.push_str(&format!("<D:response><D:href>{}</D:href>", escape(&entry.href)));
            for propstat in &entry.propstats {
                let props: String = propstat
                    .props
                    .iter()
                    .map(|(name, value)| match value {
                        Some(value) => wrap(name, &value.to_xml()),
                        None => empty(name),
                    })
                    .collect();
                inner.push_str(&format!(
                    "<D:propstat><D:prop>{props}</D:prop><D:status>{}</D:status></D:propstat>",
                    status_line(propstat.status)
                ));
            }
            if let Some(status) = entry.status {
                inner.push_str(&format!("<D:status>{}</D:status>", status_line(status)));
            }
            inner.push_str("</D:response>");
        }
        if let Some(token) = &self.sync_token {
            inner.push_str(&format!("<D:sync-token>{}</D:sync-token>", escape(token)));
        }
        document("D:multistatus", &inner)
    }

    /// # Errors
    ///
    /// [`XmlError`] when it isn't a multistatus.
    pub fn parse(body: &[u8]) -> Result<Multistatus, XmlError> {
        let root = xml::parse(body)?;
        if !root.name.is(DAV, "multistatus") {
            return Err(XmlError(format!("a {} where a multistatus was expected", root.name.local)));
        }
        let status_of = |node: &Node| -> Option<u16> {
            let status = node.child(DAV, "status")?.trimmed();
            status.split_whitespace().nth(1)?.parse().ok()
        };
        let mut entries = Vec::new();
        for response in root.children_named(DAV, "response") {
            let href = response
                .child(DAV, "href")
                .map(Node::trimmed)
                .ok_or_else(|| XmlError("a response with no href".into()))?;
            let propstats = response
                .children_named(DAV, "propstat")
                .map(|propstat| PropStat {
                    status: status_of(propstat).unwrap_or(200),
                    props: propstat
                        .child(DAV, "prop")
                        .map(|prop| {
                            prop.children
                                .iter()
                                .map(|node| (node.name.clone(), Some(Value::read(&node.name, node))))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect();
            entries.push(Entry {
                href: href.to_string(),
                status: status_of(response),
                propstats,
            });
        }
        Ok(Multistatus {
            entries,
            sync_token: root.child(DAV, "sync-token").map(|token| token.trimmed().to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multistatus_is_read_back_as_it_was_written() {
        let status = Multistatus {
            entries: vec![
                Entry::found(
                    "/dav/calendars/me/work/",
                    vec![
                        (dav("resourcetype"), Value::Names(vec![dav("collection"), caldav("calendar")])),
                        (dav("displayname"), Value::text("Work & play")),
                        (calendarserver("getctag"), Value::text("ctag-7")),
                        (caldav("supported-calendar-component-set"), Value::Components(vec!["VEVENT".into()])),
                        (
                            dav("supported-report-set"),
                            Value::Reports(vec![caldav("calendar-query"), dav("sync-collection")]),
                        ),
                        (
                            dav("current-user-privilege-set"),
                            Value::Privileges(vec![dav("read"), dav("write")]),
                        ),
                        (caldav("calendar-home-set"), Value::href("/dav/calendars/me/")),
                    ],
                    vec![apple("calendar-color")],
                ),
                Entry::status("/dav/calendars/me/work/gone.ics", 404),
            ],
            sync_token: Some("task:1:9".into()),
        };
        let back = Multistatus::parse(status.to_xml().as_bytes()).expect("it parses");
        assert_eq!(back.sync_token.as_deref(), Some("task:1:9"));
        assert_eq!(back.entries.len(), 2);
        let calendar = &back.entries[0];
        assert!(calendar.is_a(&caldav("calendar")) && calendar.is_a(&dav("collection")));
        assert_eq!(calendar.text(&dav("displayname")), Some("Work & play"));
        assert_eq!(calendar.text(&calendarserver("getctag")), Some("ctag-7"));
        assert_eq!(calendar.hrefs(&caldav("calendar-home-set")), ["/dav/calendars/me/"]);
        assert_eq!(
            calendar.prop(&caldav("supported-calendar-component-set")),
            Some(&Value::Components(vec!["VEVENT".into()]))
        );
        assert_eq!(
            calendar.prop(&apple("calendar-color")),
            None,
            "a property that was missing is not a value"
        );
        assert!(
            calendar
                .propstats
                .iter()
                .any(|p| p.status == 404 && p.props[0].0 == apple("calendar-color"))
        );
        assert!(back.entries[1].is_gone());
    }

    #[test]
    fn requests_are_read_back_as_they_were_written() {
        let props = vec![dav("getetag"), caldav("calendar-data")];
        let sync = Report::SyncCollection {
            token: Some("task:1:3".into()),
            props: props.clone(),
        };
        assert_eq!(parse_report(report_body(&sync).as_bytes()).expect("parses"), sync);
        let first = Report::SyncCollection {
            token: None,
            props: props.clone(),
        };
        assert_eq!(
            parse_report(report_body(&first).as_bytes()).expect("parses"),
            first,
            "an empty token is none"
        );
        let multiget = Report::Multiget {
            hrefs: vec!["/a.ics".into(), "/b&c.ics".into()],
            props: props.clone(),
        };
        assert_eq!(parse_report(report_body(&multiget).as_bytes()).expect("parses"), multiget);
        let query = Report::Query {
            props,
            component: Some("VEVENT".into()),
            range: Some(Range {
                start: ical::parse_utc("20261201T000000Z"),
                end: None,
            }),
        };
        assert_eq!(parse_report(report_body(&query).as_bytes()).expect("parses"), query);
        assert_eq!(
            parse_propfind(propfind_body(&[dav("getetag")]).as_bytes()),
            Ok(Props::Only(vec![dav("getetag")]))
        );
    }

    #[test]
    fn a_propfind_with_no_body_or_allprop_wants_everything() {
        assert_eq!(parse_propfind(b""), Ok(Props::All));
        assert_eq!(
            parse_propfind(br#"<D:propfind xmlns:D="DAV:"><D:allprop/></D:propfind>"#),
            Ok(Props::All)
        );
        assert_eq!(
            parse_propfind(br#"<D:propfind xmlns:D="DAV:"><D:propname/></D:propfind>"#),
            Ok(Props::Names)
        );
        assert!(parse_propfind(b"<a/>").is_err());
    }

    #[test]
    fn a_report_that_is_not_read_is_named() {
        let why = parse_report(br#"<C:free-busy-query xmlns:C="urn:ietf:params:xml:ns:caldav"/>"#).expect_err("not read");
        assert!(why.0.contains("free-busy-query"), "{why}");
    }
}
