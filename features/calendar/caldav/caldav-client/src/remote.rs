//! `caldav::Remote` over HTTP.

use std::{collections::BTreeMap, fmt, sync::Mutex};

use caldav::{
    Credentials, Outgoing, Pulled, Remote, RemoteCalendar, RemoteError, Resource, Since, Stored,
    sync::{resource_href, uid_of},
};
use caldav_wire::{
    dav::{self, Multistatus, Report, apple, caldav as caldav_name, calendarserver, dav as dav_name},
    http::{Request, Response, Transport, basic_auth, bearer_auth},
    xml::{self, Name},
};
use time::{FixedZones, Instant, Zone, Zones};

use crate::url::{canonical, decode, is_absolute, origin, path, resolve};

const XML: &str = "application/xml; charset=utf-8";
const ICS: &str = "text/calendar; charset=utf-8";
/// Redirects followed for one request.
const REDIRECTS: usize = 5;
/// Resources asked for in one `calendar-multiget`.
const MULTIGET: usize = 40;
/// Pages of a `sync-collection` answer that was cut short (507).
const PAGES: usize = 50;
/// Resources a server may fail to give, with none given yet, before it is
/// taken for a server that gives nothing now.
const FAILURES: usize = 5;

/// Where requests go: the origin paths are joined to, and the origins that
/// get the credentials.
struct Place {
    base: String,
    trusted: Vec<String>,
}

/// One account on its server, over a [`Transport`].
pub struct HttpRemote<T, Z = FixedZones> {
    transport: T,
    server: String,
    authorization: String,
    integration: String,
    zones: Z,
    floating: Zone,
    clock: fn() -> Instant,
    place: Mutex<Place>,
}

impl<T> HttpRemote<T, FixedZones> {
    /// An account at `server` (where discovery starts: `https://caldav.fastmail.com/`).
    /// `integration` is what its events say in `Outside::integration`. Only
    /// UTC and fixed offsets are known, and a time without a zone is UTC.
    pub fn new(transport: T, server: &str, credentials: &Credentials, integration: &str) -> HttpRemote<T, FixedZones> {
        HttpRemote::with_zones(transport, server, credentials, integration, FixedZones, Zone::utc())
    }
}

impl<T, Z> HttpRemote<T, Z> {
    /// With a tz database, so a `TZID` the file doesn't define still means
    /// something, and `floating`, the zone of a time that names none (9:00 on
    /// a calendar's own wall): the account's owner's.
    pub fn with_zones(
        transport: T,
        server: &str,
        credentials: &Credentials,
        integration: &str,
        zones: Z,
        floating: Zone,
    ) -> HttpRemote<T, Z> {
        let server = if is_absolute(server) {
            server.to_string()
        } else {
            format!("https://{server}")
        };
        let authorization = match credentials {
            Credentials::Basic { user, password } => basic_auth(user, password),
            Credentials::Bearer { token } => bearer_auth(token),
        };
        let base = origin(&server).to_string();
        HttpRemote {
            transport,
            place: Mutex::new(Place {
                trusted: vec![canonical(&base)],
                base,
            }),
            server,
            authorization,
            integration: integration.to_string(),
            zones,
            floating,
            clock: system_now,
        }
    }

    /// What time DTSTAMP says, instead of the system's.
    #[must_use]
    pub fn with_clock(mut self, clock: fn() -> Instant) -> HttpRemote<T, Z> {
        self.clock = clock;
        self
    }
}

fn system_now() -> Instant {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    Instant(i64::try_from(seconds).unwrap_or(i64::MAX))
}

// What it shows of itself leaves the credentials out.
impl<T, Z> fmt::Debug for HttpRemote<T, Z> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HttpRemote({}, {})", self.integration, self.server)
    }
}

fn refused(response: &Response) -> RemoteError {
    let message = || {
        let text = String::from_utf8_lossy(&response.body);
        let described = xml::parse(&response.body).ok().and_then(|root| {
            root.child(dav::DAV, "responsedescription")
                .map(|why| why.trimmed().to_string())
                .or_else(|| root.children.first().map(|first| first.name.local.clone()))
        });
        let message = described.unwrap_or_else(|| text.trim().chars().take(200).collect());
        if message.is_empty() {
            format!("status {}", response.status)
        } else {
            message
        }
    };
    match response.status {
        401 => RemoteError::Unauthorized,
        403 => RemoteError::Forbidden(message()),
        404 | 410 => RemoteError::NotFound,
        412 => RemoteError::PreconditionFailed,
        status => RemoteError::Rejected {
            status,
            message: message(),
        },
    }
}

fn multistatus(response: &Response) -> Result<Multistatus, RemoteError> {
    if response.status != 207 {
        return Err(refused(response));
    }
    Multistatus::parse(&response.body).map_err(|why| RemoteError::BadResponse(why.to_string()))
}

impl<T: Transport, Z: Zones + Send + Sync> HttpRemote<T, Z> {
    fn place(&self) -> std::sync::MutexGuard<'_, Place> {
        self.place.lock().expect("nothing panics holding the place")
    }

    /// A full URL for a path or a URL.
    fn url_of(&self, href: &str) -> String {
        if is_absolute(href) {
            href.to_string()
        } else {
            format!("{}{href}", self.place().base)
        }
    }

    /// The path of an href, whichever way the server wrote it.
    fn path_of(href: &str) -> String {
        path(href).to_string()
    }

    /// An href the server named for the next requests (a principal, a home):
    /// on another host, that host is where paths go from now on, and gets
    /// the credentials, if the connection is encrypted.
    fn adopt(&self, href: &str) {
        if is_absolute(href) && href.starts_with("https://") {
            let host = origin(href);
            let mut place = self.place();
            if canonical(host) != canonical(&place.base) {
                place.base = host.to_string();
            }
            if !place.trusted.contains(&canonical(host)) {
                place.trusted.push(canonical(host));
            }
        }
    }

    fn trusts(&self, url: &str) -> bool {
        self.place().trusted.contains(&canonical(origin(url)))
    }

    /// Send, following redirects. The credentials go only where they are trusted.
    async fn send(&self, request: Request) -> Result<Response, RemoteError> {
        let mut url = request.url.clone();
        for _ in 0..=REDIRECTS {
            let mut sending = request.clone();
            sending.url.clone_from(&url);
            if self.trusts(&url) {
                sending.headers.push(("Authorization".to_string(), self.authorization.clone()));
            }
            let response = self.transport.send(sending).await.map_err(|why| RemoteError::Unreachable(why.0))?;
            if matches!(response.status, 301 | 302 | 307 | 308)
                && let Some(location) = response.header("Location")
            {
                url = resolve(&url, location);
                continue;
            }
            return Ok(response);
        }
        Err(RemoteError::BadResponse("too many redirects".into()))
    }

    async fn propfind(&self, url: &str, depth: &str, props: &[Name]) -> Result<Multistatus, RemoteError> {
        let request = Request::new("PROPFIND", url)
            .with_header("Depth", depth)
            .with_body(XML, dav::propfind_body(props));
        multistatus(&self.send(request).await?)
    }

    async fn report(&self, url: &str, depth: &str, report: &Report) -> Result<Response, RemoteError> {
        let request = Request::new("REPORT", url)
            .with_header("Depth", depth)
            .with_body(XML, dav::report_body(report));
        self.send(request).await
    }

    // ── discovery ───────────────────────────────────────────────────────

    /// The calendar home: from the principal the server names for us, found
    /// at `/.well-known/caldav` or at the address we were given.
    async fn home(&self) -> Result<String, RemoteError> {
        let well_known = format!("{}/.well-known/caldav", origin(&self.server));
        let given_a_path = !path(&self.server).trim_matches('/').is_empty();
        let order = if given_a_path {
            [self.server.clone(), well_known]
        } else {
            [well_known, self.server.clone()]
        };
        let mut last = RemoteError::BadResponse("the server names no calendar home".into());
        for url in order {
            match self.home_at(&url).await {
                Ok(Some(home)) => return Ok(home),
                Ok(None) => {}
                Err(RemoteError::Unauthorized) => return Err(RemoteError::Unauthorized),
                Err(why) => last = why,
            }
        }
        Err(last)
    }

    async fn home_at(&self, url: &str) -> Result<Option<String>, RemoteError> {
        let props = [dav_name("current-user-principal"), caldav_name("calendar-home-set")];
        let found = self.propfind(url, "0", &props).await?;
        let Some(entry) = found.entries.first() else { return Ok(None) };
        if let Some(home) = entry.hrefs(&caldav_name("calendar-home-set")).first() {
            self.adopt(home);
            return Ok(Some(home.clone()));
        }
        let Some(principal) = entry.hrefs(&dav_name("current-user-principal")).first() else {
            return Ok(None);
        };
        self.adopt(principal);
        let at_principal = self.propfind(&self.url_of(principal), "0", &props[1..]).await?;
        let home = at_principal
            .entries
            .first()
            .and_then(|entry| entry.hrefs(&caldav_name("calendar-home-set")).first());
        if let Some(home) = home {
            self.adopt(home);
        }
        Ok(home.cloned())
    }

    // ── pulling ─────────────────────────────────────────────────────────

    async fn ctag(&self, calendar: &str) -> Result<Option<String>, RemoteError> {
        let found = self.propfind(&self.url_of(calendar), "0", &[calendarserver("getctag")]).await?;
        Ok(found
            .entries
            .first()
            .and_then(|entry| entry.text(&calendarserver("getctag")))
            .map(str::to_string))
    }

    /// What `sync-collection` says since `token` (none: everything). None when
    /// the server won't say: it doesn't know the token any more, or the report.
    async fn sync_report(&self, calendar: &str, token: Option<&str>) -> Result<Option<Listing>, RemoteError> {
        let url = self.url_of(calendar);
        let mut listing = Listing::default();
        let mut token = token.map(str::to_string);
        for _ in 0..PAGES {
            let asked = Report::SyncCollection {
                token: token.clone(),
                props: vec![dav_name("getetag")],
            };
            let response = self.report(&url, "0", &asked).await?;
            match response.status {
                207 => {}
                401 => return Err(RemoteError::Unauthorized),
                // valid-sync-token (403, 409, 410, 412), or no such report.
                403 | 405 | 409 | 410 | 412 | 501 => return Ok(None),
                _ => return Err(refused(&response)),
            }
            let found = Multistatus::parse(&response.body).map_err(|why| RemoteError::BadResponse(why.to_string()))?;
            let mut cut_short = false;
            for entry in &found.entries {
                let href = Self::path_of(&entry.href);
                if href.trim_end_matches('/') == calendar.trim_end_matches('/') {
                    cut_short |= entry.status == Some(507);
                    continue;
                }
                if entry.is_gone() {
                    listing.changed.remove(&href);
                    listing.removed.push(href);
                } else if !entry.is_a(&dav_name("collection"))
                    && let Some(etag) = entry.text(&dav_name("getetag"))
                {
                    listing.removed.retain(|gone| gone != &href);
                    listing.changed.insert(href, etag.to_string());
                }
            }
            let moved = found.sync_token.is_some() && found.sync_token != token;
            token = found.sync_token.or(token);
            listing.token.clone_from(&token);
            if !(cut_short && moved) {
                return Ok(Some(listing));
            }
        }
        Err(RemoteError::BadResponse("the server's changes never ended".into()))
    }

    /// Every resource and its version, for a server that can't list changes.
    async fn listing(&self, calendar: &str) -> Result<Listing, RemoteError> {
        let props = [dav_name("resourcetype"), dav_name("getetag")];
        let found = self.propfind(&self.url_of(calendar), "1", &props).await?;
        let mut listing = Listing::default();
        for entry in &found.entries {
            let href = Self::path_of(&entry.href);
            if href.trim_end_matches('/') == calendar.trim_end_matches('/') || entry.is_a(&dav_name("collection")) {
                continue;
            }
            if let Some(etag) = entry.text(&dav_name("getetag")) {
                listing.changed.insert(href, etag.to_string());
            }
        }
        Ok(listing)
    }

    /// The resources at these paths (with their versions), whole: by
    /// `calendar-multiget`, and by `GET` for any it leaves out. One the
    /// server fails to give doesn't keep the others from coming in.
    async fn load(&self, calendar: &str, wanted: &BTreeMap<String, String>) -> Result<Loaded, RemoteError> {
        let mut have = self.multiget(calendar, wanted).await?;
        let mut loaded = Loaded::default();
        for (href, listed) in wanted {
            let (etag, text) = match have.remove(&decode(href)) {
                Some(found) => found,
                None => match self.get(href).await {
                    Ok(Some(found)) => found,
                    // Removed between the listing and now.
                    Ok(None) => continue,
                    Err(why) if stops(&why) || loaded.failed_at_the_start() => return Err(why),
                    Err(why) => {
                        loaded.failed.push((href.clone(), why.to_string()));
                        continue;
                    }
                },
            };
            let etag = etag.unwrap_or_else(|| listed.clone());
            match self.read(calendar, href, &etag, &text) {
                Ok(resource) => loaded.resources.push(resource),
                Err(why) => loaded.unreadable.push((href.clone(), why)),
            }
        }
        Ok(loaded)
    }

    /// What `calendar-multiget` gives of these paths, by path as it reads
    /// decoded: each one's version and text. A batch the server won't answer
    /// (one bad event in it can do that) is left for asking one by one.
    async fn multiget(&self, calendar: &str, wanted: &BTreeMap<String, String>) -> Result<BTreeMap<String, Held>, RemoteError> {
        let data = caldav_name("calendar-data");
        let mut have = BTreeMap::new();
        let hrefs: Vec<&String> = wanted.keys().collect();
        for chunk in hrefs.chunks(MULTIGET) {
            let asked = Report::Multiget {
                hrefs: chunk.iter().map(|href| (*href).clone()).collect(),
                props: vec![dav_name("getetag"), data.clone()],
            };
            let found = match multistatus(&self.report(&self.url_of(calendar), "1", &asked).await?) {
                Ok(found) => found,
                Err(why) if stops(&why) => return Err(why),
                Err(_) => continue,
            };
            for entry in &found.entries {
                if let Some(text) = entry.text(&data) {
                    let etag = entry.text(&dav_name("getetag")).map(str::to_string);
                    have.insert(decode(&Self::path_of(&entry.href)), (etag, text.to_string()));
                }
            }
        }
        Ok(have)
    }

    /// A resource's version and text; none if it isn't there.
    async fn get(&self, href: &str) -> Result<Option<Held>, RemoteError> {
        let response = self.send(Request::new("GET", &self.url_of(href))).await?;
        match response.status {
            200 => Ok(Some((response.header("ETag").map(str::to_string), response.text()))),
            404 | 410 => Ok(None),
            _ => Err(refused(&response)),
        }
    }

    async fn etag_of(&self, href: &str) -> Result<String, RemoteError> {
        let found = self.propfind(&self.url_of(href), "0", &[dav_name("getetag")]).await?;
        found
            .entries
            .first()
            .and_then(|entry| entry.text(&dav_name("getetag")))
            .map(str::to_string)
            .ok_or_else(|| RemoteError::BadResponse("the server gave no ETag".into()))
    }

    /// Send a write, only if the resource is still at version `etag`.
    ///
    /// A weak one (`W/"5"`) never matches in `If-Match` (RFC 9110, 13.1.1).
    /// The part in quotes does, on a server behind something that weakens
    /// its ETags; on one whose own are weak nothing can, so there the
    /// version is asked for and the write follows at once.
    async fn at_version(&self, href: &str, etag: &str, request: Request) -> Result<Response, RemoteError> {
        let strong = opaque(etag);
        if strong == etag {
            return self.send(request.with_header("If-Match", etag)).await;
        }
        self.check_version(href, etag).await?;
        let response = self.send(request.clone().with_header("If-Match", strong)).await?;
        if response.status != 412 {
            return Ok(response);
        }
        self.check_version(href, etag).await?;
        self.send(request).await
    }

    /// Whether the resource is still at version `etag`, compared weakly.
    async fn check_version(&self, href: &str, etag: &str) -> Result<(), RemoteError> {
        match self.etag_of(href).await {
            Ok(now) if opaque(&now) == opaque(etag) => Ok(()),
            Ok(_) | Err(RemoteError::NotFound) => Err(RemoteError::PreconditionFailed),
            Err(why) => Err(why),
        }
    }

    /// What the server keeps of a write it answered with no ETag: it may have
    /// changed what it was sent.
    async fn kept(&self, calendar: &str, href: &str) -> Result<Stored, RemoteError> {
        let found = self.get(href).await?;
        let (etag, text) = match found {
            Some((Some(etag), text)) => (etag, Some(text)),
            Some((None, text)) => (self.etag_of(href).await?, Some(text)),
            None => (self.etag_of(href).await?, None),
        };
        Ok(Stored {
            href: href.to_string(),
            // What can't be read back as events is what we sent, as far as we know.
            kept: text.and_then(|text| self.read(calendar, href, &etag, &text).ok()),
            etag,
        })
    }

    /// A calendar file as one resource's events.
    fn read(&self, calendar: &str, href: &str, etag: &str, text: &str) -> Result<Resource, String> {
        let origin = ical::Origin {
            integration: self.integration.clone(),
            calendar: calendar.to_string(),
            href: href.to_string(),
            etag: Some(etag.to_string()),
        };
        let reading = ical::Reading {
            zones: &self.zones,
            floating: self.floating.clone(),
        };
        let mut found = ical::parse(text, &reading, &origin).map_err(|why| why.to_string())?;
        match (found.pop(), found.is_empty()) {
            (Some(one), true) => Ok(Resource {
                href: href.to_string(),
                etag: etag.to_string(),
                events: one.events,
            }),
            (None, _) => Err("no events in it".into()),
            (Some(_), false) => Err("more than one UID in it".into()),
        }
    }
}

/// A resource as the server gives it: its version, if it says, and its text.
type Held = (Option<String>, String);

/// The part of an ETag in quotes, without the `W/` of a weak one.
fn opaque(etag: &str) -> &str {
    etag.strip_prefix("W/").unwrap_or(etag)
}

/// Whether there is no use in asking the server for anything more now.
fn stops(why: &RemoteError) -> bool {
    matches!(why, RemoteError::Unauthorized | RemoteError::Unreachable(_))
}

/// The resources a pull asked for.
#[derive(Default)]
struct Loaded {
    resources: Vec<Resource>,
    /// Read, and not events: they are left until they change.
    unreadable: Vec<(String, String)>,
    /// Not given, this time: they are asked for again.
    failed: Vec<(String, String)>,
}

impl Loaded {
    fn failed_at_the_start(&self) -> bool {
        self.resources.is_empty() && self.unreadable.is_empty() && self.failed.len() >= FAILURES
    }
}

/// What a listing found: the paths with versions, and the ones that are gone.
#[derive(Default)]
struct Listing {
    changed: BTreeMap<String, String>,
    removed: Vec<String>,
    token: Option<String>,
}

impl Listing {
    /// The same, with each path written the way it is in `known`: a server may
    /// list as `a%40b.ics` what was put at `a@b.ics`, and it is one resource.
    fn spelled_as(self, known: &BTreeMap<String, String>) -> Listing {
        let spelled: BTreeMap<String, &String> = known.keys().map(|href| (decode(href), href)).collect();
        let spell = |href: String| match spelled.get(&decode(&href)) {
            Some(known) => (*known).clone(),
            None => href,
        };
        Listing {
            changed: self.changed.into_iter().map(|(href, etag)| (spell(href), etag)).collect(),
            removed: self.removed.into_iter().map(spell).collect(),
            token: self.token,
        }
    }

    /// What changed to another version than the one in `known`.
    fn news(self, known: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        self.changed
            .into_iter()
            .filter(|(href, etag)| known.get(href).is_none_or(|have| opaque(have) != opaque(etag)))
            .collect()
    }
}

fn title_of(href: &str) -> String {
    let name = href.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    decode(name)
}

impl<T: Transport + 'static, Z: Zones + Send + Sync + 'static> Remote for HttpRemote<T, Z> {
    async fn calendars(&self) -> Result<Vec<RemoteCalendar>, RemoteError> {
        let home = self.home().await?;
        let props = [
            dav_name("resourcetype"),
            dav_name("displayname"),
            calendarserver("getctag"),
            dav_name("sync-token"),
            apple("calendar-color"),
            caldav_name("supported-calendar-component-set"),
            dav_name("current-user-privilege-set"),
        ];
        let found = self.propfind(&self.url_of(&home), "1", &props).await?;
        let mut calendars = Vec::new();
        for entry in &found.entries {
            if !entry.is_a(&caldav_name("calendar")) {
                continue;
            }
            if let Some(dav::Value::Components(components)) = entry.prop(&caldav_name("supported-calendar-component-set"))
                && !components.iter().any(|name| name.eq_ignore_ascii_case("VEVENT"))
            {
                continue;
            }
            let href = Self::path_of(&entry.href);
            let writable = match entry.prop(&dav_name("current-user-privilege-set")) {
                Some(dav::Value::Privileges(privileges)) => privileges.iter().any(|privilege| {
                    privilege.ns == dav::DAV && matches!(privilege.local.as_str(), "write" | "write-content" | "bind" | "all")
                }),
                _ => true,
            };
            calendars.push(RemoteCalendar {
                name: entry
                    .text(&dav_name("displayname"))
                    .filter(|name| !name.is_empty())
                    .map_or_else(|| title_of(&href), str::to_string),
                color: entry
                    .text(&apple("calendar-color"))
                    .filter(|color| !color.is_empty())
                    .map(str::to_string),
                ctag: entry.text(&calendarserver("getctag")).map(str::to_string),
                sync_token: entry.text(&dav_name("sync-token")).map(str::to_string),
                writable,
                href,
            });
        }
        Ok(calendars)
    }

    async fn pull(&self, calendar: String, since: Since) -> Result<Pulled, RemoteError> {
        let calendar = Self::path_of(&calendar);
        let ctag = self.ctag(&calendar).await?;
        let incremental = match since.sync_token.as_deref() {
            Some(token) => self.sync_report(&calendar, Some(token)).await?,
            None => None,
        };
        let (changed, removed, token) = if let Some(listing) = incremental {
            let mut listing = listing.spelled_as(&since.known);
            let (removed, token) = (std::mem::take(&mut listing.removed), listing.token.take());
            (listing.news(&since.known), removed, token)
        } else {
            // No token, or one the server has forgotten: if it has no way to
            // list changes and the calendar's version is the one we saw,
            // nothing happened. Otherwise list everything and compare.
            if since.sync_token.is_none() && ctag.is_some() && since.ctag == ctag {
                return Ok(Pulled { ctag, ..Pulled::default() });
            }
            let all = match self.sync_report(&calendar, None).await? {
                Some(all) => all,
                None => self.listing(&calendar).await?,
            };
            let mut all = all.spelled_as(&since.known);
            let removed = since
                .known
                .keys()
                .filter(|href| !all.changed.contains_key(*href))
                .cloned()
                .collect();
            let token = all.token.take();
            (all.news(&since.known), removed, token)
        };
        let loaded = self.load(&calendar, &changed).await?;
        // With something still to get, the next pull asks from the same point.
        let (sync_token, ctag) = if loaded.failed.is_empty() {
            (token, ctag)
        } else {
            (since.sync_token, None)
        };
        Ok(Pulled {
            changed: loaded.resources,
            removed,
            sync_token,
            ctag,
            unreadable: loaded.unreadable.into_iter().chain(loaded.failed).collect(),
        })
    }

    async fn fetch(&self, calendar: String, href: String) -> Result<Option<Resource>, RemoteError> {
        let calendar = Self::path_of(&calendar);
        let href = Self::path_of(&href);
        let Some((etag, text)) = self.get(&href).await? else {
            return Ok(None);
        };
        let etag = match etag {
            Some(etag) => etag,
            None => self.etag_of(&href).await?,
        };
        self.read(&calendar, &href, &etag, &text)
            .map(Some)
            .map_err(RemoteError::BadResponse)
    }

    async fn push(&self, calendar: String, outgoing: Outgoing) -> Result<Stored, RemoteError> {
        let calendar = Self::path_of(&calendar);
        let nothing = || RemoteError::Rejected {
            status: 400,
            message: "nothing to write".into(),
        };
        let uid = uid_of(&outgoing.events).ok_or_else(nothing)?;
        let href = outgoing
            .href
            .as_deref()
            .map_or_else(|| resource_href(&calendar, &uid), Self::path_of);
        let text = ical::render(
            &outgoing.events,
            &ical::Writing {
                zones: &self.zones,
                stamp: (self.clock)(),
            },
        )
        .map_err(|why| RemoteError::Rejected {
            status: 400,
            message: why.to_string(),
        })?;
        let request = Request::new("PUT", &self.url_of(&href)).with_body(ICS, text);
        let response = match &outgoing.etag {
            Some(etag) => self.at_version(&href, etag, request).await?,
            None => self.send(request.with_header("If-None-Match", "*")).await?,
        };
        if !matches!(response.status, 200 | 201 | 204) {
            return Err(refused(&response));
        }
        match response.header("ETag") {
            Some(etag) => Ok(Stored {
                href,
                etag: etag.to_string(),
                kept: None,
            }),
            None => self.kept(&calendar, &href).await,
        }
    }

    async fn remove(&self, _calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError> {
        let href = Self::path_of(&href);
        let request = Request::new("DELETE", &self.url_of(&href));
        let response = match etag {
            Some(etag) => self.at_version(&href, &etag, request).await?,
            None => self.send(request).await?,
        };
        if matches!(response.status, 200 | 202 | 204) {
            Ok(())
        } else {
            Err(refused(&response))
        }
    }
}
