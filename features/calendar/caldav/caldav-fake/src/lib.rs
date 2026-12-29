//! A CalDAV server in memory, for tests.
//!
//! It keeps what a real server keeps: calendar objects as iCalendar text,
//! each with an ETag that changes on every write, and each calendar with a
//! change counter that is its `ctag` and its sync token. It **refuses a
//! stale write** (`If-Match` an old ETag, or `If-None-Match: *` over what is
//! there) with 412, and lists what changed or went since a token.
//!
//! One server, two faces, over the same state:
//!
//! - [`MemoryServer`] is a [`Remote`] (the `caldav` contract), answering in
//!   Task's events directly: what the sync driver is tested against.
//! - [`MemoryServer::http`] is a `Transport`: it answers HTTP requests
//!   (`PROPFIND`, `REPORT`, `PUT`…) through the same request handler the
//!   Task peer uses (`caldav_wire::serve`), so the real client is tested
//!   over the shapes it will meet, with no socket.
//!
//! A test makes "someone else" edit by using a clone of the server (they
//! share state) as another client.
//!
//! Knobs for what real servers vary in: [`MemoryServer::without_sync_collection`]
//! (a server that can't list changes by token, as many can't),
//! [`MemoryServer::requiring`] (answers 401 without the credentials),
//! [`MemoryServer::forget_sync_tokens`] (every token handed out is now too old),
//! [`MemoryServer::with_weak_etags`] (versions a write can't be tied to),
//! [`MemoryServer::rewriting`] (keeps something else than what it was sent, and
//! says so by giving no ETag), [`MemoryServer::break_item`] (a resource it
//! can't give).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard},
};

use caldav::{
    Account, AccountError, AccountId, Accounts, Credentials, Outgoing, Pulled, Remote, RemoteCalendar, RemoteError, Resource, Since, Stored,
};
use caldav_wire::{
    http::{Request, Response, Transport, TransportError, basic_auth, bearer_auth},
    serve::{CalendarInfo, Changes, ChangesError, Item, Meta, Precondition, Session, Store, WriteError, handle, matches},
};
use event::Event;
use time::{FixedZones, Instant, Zone, Zones};

/// The user the server is for, and where it is mounted.
const USER: &str = "me";
const PREFIX: &str = "/dav";

struct Row {
    etag: String,
    ics: String,
}

struct Calendar {
    name: String,
    color: Option<String>,
    /// Counts every change to the calendar.
    generation: u64,
    rows: BTreeMap<String, Row>,
    /// The generation each present resource last changed at.
    changed: BTreeMap<String, u64>,
    /// The generation each removed resource went at.
    removed: BTreeMap<String, u64>,
}

struct State {
    /// Changes when every token handed out stops being good.
    epoch: u32,
    /// Counts every write on the server, for versions.
    versions: u64,
    calendars: BTreeMap<String, Calendar>,
    required: Option<Credentials>,
    sync_collection: bool,
    weak_etags: bool,
    /// Text that is kept as another.
    rewritten: Option<(String, String)>,
    /// Paths of resources it answers 500 for.
    broken: BTreeSet<String>,
    /// Every request that came over HTTP, in order.
    seen: Vec<Request>,
}

impl State {
    /// Whether a request asks for the text of a broken resource: by its path,
    /// or by naming it in a `calendar-multiget`.
    fn is_broken(&self, request: &Request) -> bool {
        let body = String::from_utf8_lossy(&request.body);
        self.broken.iter().any(|href| match request.method.as_str() {
            "GET" => request.url.ends_with(href.as_str()),
            "REPORT" => body.contains(href.as_str()),
            _ => false,
        })
    }
}

struct Inner<Z> {
    zones: Z,
    session: Session,
    state: Mutex<State>,
}

/// A server in memory. Cloning shares it.
pub struct MemoryServer<Z = FixedZones> {
    inner: Arc<Inner<Z>>,
}

impl<Z> Clone for MemoryServer<Z> {
    fn clone(&self) -> Self {
        MemoryServer {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl Default for MemoryServer<FixedZones> {
    fn default() -> Self {
        MemoryServer::with_zones(FixedZones)
    }
}

impl MemoryServer<FixedZones> {
    /// A server with one empty calendar, `work`.
    pub fn new() -> MemoryServer<FixedZones> {
        MemoryServer::default()
    }
}

impl<Z: Zones> MemoryServer<Z> {
    /// With a tz database (or a table), for the events in it that are in
    /// a named zone.
    pub fn with_zones(zones: Z) -> MemoryServer<Z> {
        let work = Calendar {
            name: "Work".into(),
            color: Some("#3366CCFF".into()),
            generation: 0,
            rows: BTreeMap::new(),
            changed: BTreeMap::new(),
            removed: BTreeMap::new(),
        };
        MemoryServer {
            inner: Arc::new(Inner {
                zones,
                session: Session {
                    user: USER.into(),
                    prefix: PREFIX.into(),
                },
                state: Mutex::new(State {
                    epoch: 1,
                    versions: 0,
                    calendars: BTreeMap::from([("work".to_string(), work)]),
                    required: None,
                    sync_collection: true,
                    weak_etags: false,
                    rewritten: None,
                    broken: BTreeSet::new(),
                    seen: Vec::new(),
                }),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().expect("a test thread panicked holding the server")
    }

    /// Another calendar.
    pub fn add_calendar(&self, slug: &str, name: &str) {
        self.state().calendars.insert(
            slug.to_string(),
            Calendar {
                name: name.into(),
                color: None,
                generation: 0,
                rows: BTreeMap::new(),
                changed: BTreeMap::new(),
                removed: BTreeMap::new(),
            },
        );
    }

    /// A server that can't list changes since a token (no `sync-collection`),
    /// so a client has to compare ETags.
    pub fn without_sync_collection(self) -> Self {
        self.state().sync_collection = false;
        self
    }

    /// A server that answers 401 to anything without these credentials.
    pub fn requiring(self, credentials: Credentials) -> Self {
        self.state().required = Some(credentials);
        self
    }

    /// A server whose ETags are weak (`W/"v1"`), so no `If-Match` ever
    /// matches one. Over HTTP only: the [`Remote`] face has no such trouble.
    pub fn with_weak_etags(self) -> Self {
        self.state().weak_etags = true;
        self
    }

    /// A server that keeps `from` as `to` in what it is sent, and gives no
    /// ETag for it (RFC 4791, 5.3.4).
    pub fn rewriting(self, from: &str, to: &str) -> Self {
        self.state().rewritten = Some((from.to_string(), to.to_string()));
        self
    }

    /// Answer 500 over HTTP to anything that asks for this resource's text,
    /// or stop doing that.
    pub fn break_item(&self, slug: &str, name: &str, broken: bool) {
        let href = self.item_href(slug, name);
        let mut state = self.state();
        if broken {
            state.broken.insert(href);
        } else {
            state.broken.remove(&href);
        }
    }

    /// Every sync token handed out so far is too old from now on.
    pub fn forget_sync_tokens(&self) {
        self.state().epoch += 1;
    }

    /// Where the server's calendar `slug` is, as a client sees it.
    pub fn calendar_href(&self, slug: &str) -> String {
        self.inner.session.calendar_href(slug)
    }

    /// Where a resource is, as a client sees it.
    pub fn item_href(&self, slug: &str, name: &str) -> String {
        self.inner.session.item_href(slug, name)
    }

    /// The names of a calendar's resources.
    pub fn names(&self, slug: &str) -> Vec<String> {
        self.state()
            .calendars
            .get(slug)
            .map(|calendar| calendar.rows.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// A resource's text, as the server holds it.
    pub fn ics(&self, slug: &str, name: &str) -> Option<String> {
        self.state().calendars.get(slug)?.rows.get(name).map(|row| row.ics.clone())
    }

    /// A resource's ETag.
    pub fn etag(&self, slug: &str, name: &str) -> Option<String> {
        self.state().calendars.get(slug)?.rows.get(name).map(|row| row.etag.clone())
    }

    /// The calendar's change counter, which is its `ctag`.
    pub fn generation(&self, slug: &str) -> u64 {
        self.state().calendars.get(slug).map_or(0, |calendar| calendar.generation)
    }

    /// Keep text as it is, whether or not it is a calendar a client can
    /// read: for what real servers hold that isn't an event.
    pub fn put_raw(&self, slug: &str, name: &str, ics: &str) -> String {
        let mut state = self.state();
        store(&mut state, slug, name, ics).expect("the calendar exists").0.etag
    }

    /// Every request that came over HTTP, in order.
    pub fn requests(&self) -> Vec<Request> {
        self.state().seen.clone()
    }

    /// This server as something that answers HTTP.
    pub fn http(&self) -> Http<Z> {
        Http { server: self.clone() }
    }

    fn origin(&self, slug: &str, name: &str, etag: &str) -> ical::Origin {
        ical::Origin {
            integration: "caldav".into(),
            calendar: self.calendar_href(slug),
            href: self.item_href(slug, name),
            etag: Some(etag.to_string()),
        }
    }

    fn reading(&self) -> ical::Reading<'_, Z> {
        ical::Reading {
            zones: &self.inner.zones,
            floating: Zone::utc(),
        }
    }

    /// A resource, read as Task's events.
    fn resource(&self, slug: &str, name: &str, row: &Row) -> Result<Resource, String> {
        let origin = self.origin(slug, name, &row.etag);
        let mut found = ical::parse(&row.ics, &self.reading(), &origin).map_err(|why| why.to_string())?;
        match (found.pop(), found.is_empty()) {
            (Some(one), true) => Ok(Resource {
                href: origin.href,
                etag: row.etag.clone(),
                events: one.events,
            }),
            (None, _) => Err("no events in it".into()),
            (Some(_), false) => Err("more than one UID in it".into()),
        }
    }
}

/// Keep text in a calendar: its new version, and whether it is new.
fn store(state: &mut State, slug: &str, name: &str, ics: &str) -> Option<(Meta, bool)> {
    state.versions += 1;
    let weak = if state.weak_etags { "W/" } else { "" };
    let etag = format!("{weak}\"v{}\"", state.versions);
    let calendar = state.calendars.get_mut(slug)?;
    calendar.generation += 1;
    let created = calendar
        .rows
        .insert(
            name.to_string(),
            Row {
                etag: etag.clone(),
                ics: ics.to_string(),
            },
        )
        .is_none();
    calendar.changed.insert(name.to_string(), calendar.generation);
    calendar.removed.remove(name);
    Some((
        Meta {
            name: name.to_string(),
            etag,
        },
        created,
    ))
}

fn token(epoch: u32, generation: u64) -> String {
    format!("sync-{epoch}-{generation}")
}

impl<Z: Zones> Store for MemoryServer<Z> {
    fn calendars(&self) -> Vec<CalendarInfo> {
        let state = self.state();
        state
            .calendars
            .iter()
            .map(|(slug, calendar)| CalendarInfo {
                slug: slug.clone(),
                name: calendar.name.clone(),
                color: calendar.color.clone(),
                description: None,
                ctag: format!("ctag-{}", calendar.generation),
                sync_token: state.sync_collection.then(|| token(state.epoch, calendar.generation)),
                writable: true,
            })
            .collect()
    }

    fn items(&self, calendar: &str) -> Option<Vec<Meta>> {
        let state = self.state();
        let calendar = state.calendars.get(calendar)?;
        Some(
            calendar
                .rows
                .iter()
                .map(|(name, row)| Meta {
                    name: name.clone(),
                    etag: row.etag.clone(),
                })
                .collect(),
        )
    }

    fn get(&self, calendar: &str, name: &str) -> Option<Item> {
        let state = self.state();
        let row = state.calendars.get(calendar)?.rows.get(name)?;
        Some(Item {
            meta: Meta {
                name: name.to_string(),
                etag: row.etag.clone(),
            },
            ics: row.ics.clone(),
        })
    }

    fn changes(&self, calendar: &str, since: Option<&str>) -> Result<Changes, ChangesError> {
        let state = self.state();
        let calendar = state.calendars.get(calendar).ok_or(ChangesError::NoSuchCalendar)?;
        if !state.sync_collection {
            return Err(ChangesError::StaleToken);
        }
        let after = match since {
            None => 0,
            Some(text) => {
                let mut parts = text.strip_prefix("sync-").ok_or(ChangesError::StaleToken)?.split('-');
                let epoch: u32 = parts.next().and_then(|n| n.parse().ok()).ok_or(ChangesError::StaleToken)?;
                let generation: u64 = parts.next().and_then(|n| n.parse().ok()).ok_or(ChangesError::StaleToken)?;
                if epoch != state.epoch {
                    return Err(ChangesError::StaleToken);
                }
                generation
            }
        };
        Ok(Changes {
            token: token(state.epoch, calendar.generation),
            changed: calendar
                .changed
                .iter()
                .filter(|(_, at)| **at > after)
                .filter_map(|(name, _)| {
                    calendar.rows.get(name).map(|row| Meta {
                        name: name.clone(),
                        etag: row.etag.clone(),
                    })
                })
                .collect(),
            removed: calendar
                .removed
                .iter()
                .filter(|(_, at)| **at > after)
                .map(|(name, _)| name.clone())
                .collect(),
        })
    }

    fn query(&self, calendar: &str, component: Option<&str>, range: Option<caldav_wire::dav::Range>) -> Option<Vec<Item>> {
        let rows: Vec<(String, String, String)> = {
            let state = self.state();
            state
                .calendars
                .get(calendar)?
                .rows
                .iter()
                .map(|(name, row)| (name.clone(), row.etag.clone(), row.ics.clone()))
                .collect()
        };
        Some(
            rows.into_iter()
                .filter(|(name, etag, ics)| {
                    let row = Row {
                        etag: etag.clone(),
                        ics: ics.clone(),
                    };
                    self.resource(calendar, name, &row)
                        .is_ok_and(|resource| matches(&resource.events, &self.inner.zones, component, range))
                })
                .map(|(name, etag, ics)| Item {
                    meta: Meta { name, etag },
                    ics,
                })
                .collect(),
        )
    }

    fn put(&self, calendar: &str, name: &str, ics: &str, precondition: &Precondition) -> Result<(Meta, bool), WriteError> {
        // What is kept is a calendar a client could read, with one UID.
        let origin = self.origin(calendar, name, "");
        let found = ical::parse(ics, &self.reading(), &origin).map_err(|why| WriteError::Invalid(why.to_string()))?;
        let [one] = found.as_slice() else {
            return Err(WriteError::Invalid("one UID to a resource".into()));
        };
        let mut state = self.state();
        let existing = state
            .calendars
            .get(calendar)
            .ok_or(WriteError::NotFound)?
            .rows
            .get(name)
            .map(|row| row.etag.clone());
        match (precondition, &existing) {
            (Precondition::Absent, Some(_)) => return Err(WriteError::PreconditionFailed),
            (Precondition::Version(wanted), have) if have.as_ref() != Some(wanted) => return Err(WriteError::PreconditionFailed),
            _ => {}
        }
        let clash = state.calendars[calendar].rows.iter().any(|(other, row)| {
            other != name && {
                let other_origin = ical::Origin {
                    href: other.clone(),
                    ..origin.clone()
                };
                ical::parse(&row.ics, &self.reading(), &other_origin).is_ok_and(|rows| rows.iter().any(|r| r.uid == one.uid))
            }
        });
        if clash {
            return Err(WriteError::Forbidden("no-uid-conflict: another resource has this UID".into()));
        }
        let kept = match &state.rewritten {
            Some((from, to)) => ics.replace(from.as_str(), to),
            None => ics.to_string(),
        };
        store(&mut state, calendar, name, &kept).ok_or(WriteError::NotFound)
    }

    fn delete(&self, calendar: &str, name: &str, if_match: Option<&str>) -> Result<(), WriteError> {
        let mut state = self.state();
        let cal = state.calendars.get_mut(calendar).ok_or(WriteError::NotFound)?;
        let row = cal.rows.get(name).ok_or(WriteError::NotFound)?;
        if if_match.is_some_and(|wanted| wanted != row.etag) {
            return Err(WriteError::PreconditionFailed);
        }
        cal.rows.remove(name);
        cal.generation += 1;
        cal.changed.remove(name);
        cal.removed.insert(name.to_string(), cal.generation);
        Ok(())
    }
}

// ── the server as Task's own view of it ─────────────────────────────────

fn from_write(why: WriteError) -> RemoteError {
    match why {
        WriteError::PreconditionFailed => RemoteError::PreconditionFailed,
        WriteError::NotFound => RemoteError::NotFound,
        WriteError::Forbidden(message) => RemoteError::Forbidden(message),
        WriteError::Invalid(message) => RemoteError::Rejected { status: 403, message },
    }
}

impl<Z: Zones + Send + Sync + 'static> Remote for MemoryServer<Z> {
    async fn calendars(&self) -> Result<Vec<RemoteCalendar>, RemoteError> {
        Ok(Store::calendars(self)
            .into_iter()
            .map(|info| RemoteCalendar {
                href: self.calendar_href(&info.slug),
                name: info.name,
                color: info.color,
                ctag: Some(info.ctag),
                sync_token: info.sync_token,
                writable: info.writable,
            })
            .collect())
    }

    async fn pull(&self, calendar: String, since: Since) -> Result<Pulled, RemoteError> {
        let slug = self.inner.session.calendar_of(&calendar).ok_or(RemoteError::NotFound)?;
        let info = Store::calendars(self)
            .into_iter()
            .find(|info| info.slug == slug)
            .ok_or(RemoteError::NotFound)?;
        let metas = self.items(&slug).unwrap_or_default();
        let (names, removed_hrefs, token) = match since.sync_token.as_deref().map(|t| self.changes(&slug, Some(t))) {
            Some(Ok(changes)) => (
                changes.changed.into_iter().map(|meta| meta.name).collect::<Vec<_>>(),
                changes
                    .removed
                    .iter()
                    .map(|name| self.item_href(&slug, name))
                    .collect::<Vec<String>>(),
                info.sync_token.clone(),
            ),
            // No token, or one the server doesn't know: by ctag, then by ETags.
            _ => {
                if since.ctag.as_deref() == Some(info.ctag.as_str()) {
                    return Ok(Pulled {
                        sync_token: info.sync_token,
                        ctag: Some(info.ctag),
                        ..Pulled::default()
                    });
                }
                let changed = metas
                    .iter()
                    .filter(|meta| since.known.get(&self.item_href(&slug, &meta.name)) != Some(&meta.etag))
                    .map(|meta| meta.name.clone())
                    .collect();
                let present: Vec<String> = metas.iter().map(|meta| self.item_href(&slug, &meta.name)).collect();
                let removed = since
                    .known
                    .keys()
                    .filter(|href| !present.contains(href))
                    .cloned()
                    .collect::<Vec<String>>();
                (changed, removed, info.sync_token.clone())
            }
        };
        let mut pulled = Pulled {
            sync_token: token,
            ctag: Some(info.ctag),
            removed: removed_hrefs,
            ..Pulled::default()
        };
        for name in names {
            let Some(item) = self.get(&slug, &name) else { continue };
            let row = Row {
                etag: item.meta.etag,
                ics: item.ics,
            };
            let href = self.item_href(&slug, &name);
            match self.resource(&slug, &name, &row) {
                Ok(resource) => pulled.changed.push(resource),
                Err(why) => pulled.unreadable.push((href, why)),
            }
        }
        Ok(pulled)
    }

    async fn fetch(&self, _calendar: String, href: String) -> Result<Option<Resource>, RemoteError> {
        let (slug, name) = self.inner.session.item_of(&href).ok_or(RemoteError::NotFound)?;
        let Some(item) = self.get(&slug, &name) else { return Ok(None) };
        let row = Row {
            etag: item.meta.etag,
            ics: item.ics,
        };
        self.resource(&slug, &name, &row).map(Some).map_err(RemoteError::BadResponse)
    }

    async fn push(&self, calendar: String, outgoing: Outgoing) -> Result<Stored, RemoteError> {
        let slug = self.inner.session.calendar_of(&calendar).ok_or(RemoteError::NotFound)?;
        let uid = caldav::sync::uid_of(&outgoing.events).ok_or_else(|| RemoteError::Rejected {
            status: 400,
            message: "nothing to write".into(),
        })?;
        let name = match &outgoing.href {
            Some(href) => self
                .inner
                .session
                .item_of(href)
                .map(|(_, name)| name)
                .ok_or(RemoteError::NotFound)?,
            None => format!("{uid}.ics"),
        };
        let text = ical::render(
            &outgoing.events,
            &ical::Writing {
                zones: &self.inner.zones,
                stamp: Instant(0),
            },
        )
        .map_err(|why| RemoteError::Rejected {
            status: 400,
            message: why.to_string(),
        })?;
        let precondition = match outgoing.etag {
            Some(etag) => Precondition::Version(etag),
            None => Precondition::Absent,
        };
        let (meta, _) = self.put(&slug, &name, &text, &precondition).map_err(from_write)?;
        let href = self.item_href(&slug, &name);
        let rewrites = self.state().rewritten.is_some();
        let kept = if rewrites {
            self.fetch(calendar, href.clone()).await?
        } else {
            None
        };
        Ok(Stored {
            href,
            etag: meta.etag,
            kept,
        })
    }

    async fn remove(&self, _calendar: String, href: String, etag: Option<String>) -> Result<(), RemoteError> {
        let (slug, name) = self.inner.session.item_of(&href).ok_or(RemoteError::NotFound)?;
        self.delete(&slug, &name, etag.as_deref()).map_err(from_write)
    }
}

// ── the server as HTTP ──────────────────────────────────────────────────

/// A server that answers HTTP, the way the Task peer does: the same handler
/// over this server's state.
pub struct Http<Z = FixedZones> {
    server: MemoryServer<Z>,
}

impl<Z: Zones + Send + Sync> Transport for Http<Z> {
    async fn send(&self, request: Request) -> Result<Response, TransportError> {
        let required = {
            let mut state = self.server.state();
            state.seen.push(request.clone());
            state.required.clone()
        };
        if let Some(required) = required {
            let wanted = match &required {
                Credentials::Basic { user, password } => basic_auth(user, password),
                Credentials::Bearer { token } => bearer_auth(token),
            };
            if request.header("Authorization") != Some(wanted.as_str()) {
                return Ok(Response::new(401).with_header("WWW-Authenticate", "Basic realm=\"fake\""));
            }
        }
        if self.server.state().is_broken(&request) {
            return Ok(Response::new(500));
        }
        if request.header("If-Match").is_some_and(|wanted| wanted.starts_with("W/")) {
            return Ok(Response::new(412));
        }
        let mut response = handle(&self.server, &self.server.inner.session, &request);
        if request.method == "PUT" && self.server.state().rewritten.is_some() {
            response.headers.retain(|(name, _)| !name.eq_ignore_ascii_case("ETag"));
        }
        Ok(response)
    }
}

// ── the account records ─────────────────────────────────────────────────

/// Account records in memory.
#[derive(Default)]
pub struct MemoryAccounts {
    accounts: Mutex<BTreeMap<AccountId, Account>>,
}

impl MemoryAccounts {
    pub fn new() -> MemoryAccounts {
        MemoryAccounts::default()
    }
}

impl Accounts for MemoryAccounts {
    fn list(&self) -> Vec<Account> {
        self.accounts
            .lock()
            .expect("no test panicked holding it")
            .values()
            .cloned()
            .collect()
    }

    fn get(&self, id: AccountId) -> Option<Account> {
        self.accounts.lock().expect("no test panicked holding it").get(&id).cloned()
    }

    fn put(&self, account: Account) -> Result<(), AccountError> {
        account.check()?;
        self.accounts
            .lock()
            .expect("no test panicked holding it")
            .insert(account.id.clone(), account);
        Ok(())
    }

    fn remove(&self, id: AccountId) -> Result<(), AccountError> {
        self.accounts
            .lock()
            .expect("no test panicked holding it")
            .remove(&id)
            .map(|_| ())
            .ok_or(AccountError::NoSuchAccount { id })
    }
}

/// Events the fake can be given directly: a convenience for tests that need a
/// server with something on it.
pub fn seed<Z: Zones + Send + Sync + 'static>(server: &MemoryServer<Z>, events: Vec<Event>) -> Stored {
    let calendar = server.calendar_href("work");
    let outgoing = Outgoing {
        href: None,
        etag: None,
        events,
    };
    ready(server.push(calendar, outgoing)).expect("the server takes it")
}

/// Runs a future that is ready at once (nothing in this crate waits).
fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => unreachable!("the fake never waits"),
    }
}
