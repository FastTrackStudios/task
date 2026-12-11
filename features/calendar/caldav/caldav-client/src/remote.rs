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
    clock: fn() -> Instant,
    place: Mutex<Place>,
}

impl<T> HttpRemote<T, FixedZones> {
    /// An account at `server` (where discovery starts: `https://caldav.fastmail.com/`).
    /// `integration` is what its events say in `Outside::integration`.
    pub fn new(transport: T, server: &str, credentials: &Credentials, integration: &str) -> HttpRemote<T, FixedZones> {
        HttpRemote::with_zones(transport, server, credentials, integration, FixedZones)
    }
}

impl<T, Z> HttpRemote<T, Z> {
    /// With a tz database, so a `TZID` the file doesn't define still means something.
    pub fn with_zones(transport: T, server: &str, credentials: &Credentials, integration: &str, zones: Z) -> HttpRemote<T, Z> {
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
    /// `calendar-multiget`, and by `GET` for any it leaves out.
    async fn load(&self, calendar: &str, wanted: &BTreeMap<String, String>) -> Result<(Vec<Resource>, Vec<(String, String)>), RemoteError> {
        let data = caldav_name("calendar-data");
        let mut have: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
        let hrefs: Vec<&String> = wanted.keys().collect();
        for chunk in hrefs.chunks(MULTIGET) {
            let asked = Report::Multiget {
                hrefs: chunk.iter().map(|href| (*href).clone()).collect(),
                props: vec![dav_name("getetag"), data.clone()],
            };
            let found = multistatus(&self.report(&self.url_of(calendar), "1", &asked).await?)?;
            for entry in &found.entries {
                if let Some(text) = entry.text(&data) {
                    let etag = entry.text(&dav_name("getetag")).map(str::to_string);
                    have.insert(decode(&Self::path_of(&entry.href)), (etag, text.to_string()));
                }
            }
        }
        let mut resources = Vec::new();
        let mut unreadable = Vec::new();
        for (href, listed) in wanted {
            let (etag, text) = match have.remove(&decode(href)) {
                Some((etag, text)) => (etag.unwrap_or_else(|| listed.clone()), text),
                None => match self.get(href).await? {
                    Some((etag, text)) => (etag.unwrap_or_else(|| listed.clone()), text),
                    None => continue,
                },
            };
            match self.read(calendar, href, &etag, &text) {
                Ok(resource) => resources.push(resource),
                Err(why) => unreadable.push((href.clone(), why)),
            }
        }
        Ok((resources, unreadable))
    }

    /// A resource's version and text; none if it isn't there.
    async fn get(&self, href: &str) -> Result<Option<(Option<String>, String)>, RemoteError> {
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
            floating: Zone::utc(),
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

/// What a listing found: the paths with versions, and the ones that are gone.
#[derive(Default)]
struct Listing {
    changed: BTreeMap<String, String>,
    removed: Vec<String>,
    token: Option<String>,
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
            let changed = listing
                .changed
                .into_iter()
                .filter(|(href, etag)| since.known.get(href) != Some(etag))
                .collect();
            (changed, listing.removed, listing.token)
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
            let removed = since
                .known
                .keys()
                .filter(|href| !all.changed.contains_key(*href))
                .cloned()
                .collect();
            let changed = all
                .changed
                .into_iter()
                .filter(|(href, etag)| since.known.get(href) != Some(etag))
                .collect();
            (changed, removed, all.token)
        };
        let (changed, unreadable) = self.load(&calendar, &changed).await?;
        Ok(Pulled {
            changed,
            removed,
            sync_token: token,
            ctag,
            unreadable,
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
        let request = match &outgoing.etag {
            Some(etag) => request.with_header("If-Match", etag),
            None => request.with_header("If-None-Match", "*"),
        };
        let response = self.send(request).await?;
        if !matches!(response.status, 200 | 201 | 204) {
            return Err(refused(&response));
        }
        // A server that changed what it stored gives no ETag: ask for it.
        let etag = match response.header("ETag") {
            Some(etag) => etag.to_string(),
            None => self.etag_of(&href).await?,
        };
        Ok(Stored { href, etag })
    }

    async fn remove(&self, _calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError> {
        let request = Request::new("DELETE", &self.url_of(&Self::path_of(&href)));
        let request = match etag {
            Some(etag) => request.with_header("If-Match", &etag),
            None => request,
        };
        let response = self.send(request).await?;
        if matches!(response.status, 200 | 202 | 204) {
            Ok(())
        } else {
            Err(refused(&response))
        }
    }
}
