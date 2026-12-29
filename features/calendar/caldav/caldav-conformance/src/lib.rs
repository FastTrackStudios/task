//! What every [`Remote`] promises, and every [`Accounts`] store. A
//! server-facing implementation runs `caldav_conformance::suite!(<make a
//! remote on an empty server>)` in a test; an account store runs
//! `caldav_conformance::suite!(accounts: <make an empty store>)`. Only UTC is
//! used, so none needs a tz database.
//!
//! The promises are what makes a stale write safe: a server that doesn't
//! refuse an old ETag would let a sync overwrite someone else's edit.

use std::collections::BTreeMap;

use caldav::{Account, AccountError, AccountId, Accounts, Outgoing, Pulled, Remote, RemoteCalendar, RemoteError, Since};
use event::{Event, EventId, Outside, Recurrence, Replaces};
use futures_executor::block_on;
use time::{Date, Duration, Instant, When, Zoned};

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn date(text: &str) -> Date {
    text.parse().expect("a date")
}

fn hour(start: &str) -> When {
    let start = Zoned::utc(at(start));
    When::Timed {
        end: start.plus(Duration::hours(1)),
        start,
    }
}

/// An event as Task writes one that is new: with the identity it asks the
/// server to keep it under, and no version.
fn event(uid: &str, title: &str, start: &str) -> Event {
    let mut event = Event::new(uid, title, hour(start));
    event.outside = Some(Outside {
        integration: "caldav".into(),
        calendar: String::new(),
        href: String::new(),
        etag: None,
        uid: uid.into(),
        extra: Vec::new(),
    });
    event
}

fn new_one(events: Vec<Event>) -> Outgoing {
    Outgoing {
        href: None,
        etag: None,
        events,
    }
}

/// The events without where they came from: what the server was given.
fn bare(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .map(|event| Event {
            outside: None,
            ..event.clone()
        })
        .collect()
}

fn first_calendar(remote: &impl Remote) -> RemoteCalendar {
    block_on(remote.calendars())
        .expect("the server lists its calendars")
        .into_iter()
        .find(|calendar| calendar.writable)
        .expect("a writable calendar to test with")
}

/// What a client knows after each pull, to ask for only what is new.
#[derive(Default)]
struct Client {
    known: BTreeMap<String, String>,
    last: Option<Pulled>,
}

impl Client {
    fn pull(&mut self, remote: &impl Remote, calendar: &RemoteCalendar) -> Pulled {
        let since = Since {
            sync_token: self.last.as_ref().and_then(|last| last.sync_token.clone()),
            ctag: self.last.as_ref().and_then(|last| last.ctag.clone()),
            known: self.known.clone(),
        };
        let pulled = block_on(remote.pull(calendar.href.clone(), since)).expect("a pull");
        for resource in &pulled.changed {
            self.known.insert(resource.href.clone(), resource.etag.clone());
        }
        for href in &pulled.removed {
            self.known.remove(href);
        }
        self.last = Some(pulled.clone());
        pulled
    }
}

fn hrefs(pulled: &Pulled) -> Vec<&str> {
    let mut hrefs: Vec<&str> = pulled.changed.iter().map(|resource| resource.href.as_str()).collect();
    hrefs.sort_unstable();
    hrefs
}

/// A server lists the calendars of the account, each with where it is, a
/// name, and whether it can be written.
pub fn it_lists_its_calendars<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendars = block_on(remote.calendars()).expect("it lists them");
    assert!(!calendars.is_empty(), "an account has a calendar");
    for calendar in &calendars {
        assert!(!calendar.href.is_empty() && !calendar.name.is_empty(), "{calendar:?}");
    }
    assert!(calendars.iter().any(|calendar| calendar.writable), "one to write to");
}

/// What is pushed is kept, and handed back with where it is and its version.
pub fn it_keeps_what_is_pushed_and_hands_it_back<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let mine = event("council-1", "Council; second floor, 10:00", "2026-12-14T10:00:00Z");
    let stored = block_on(remote.push(calendar.href.clone(), new_one(vec![mine.clone()]))).expect("a new event is kept");
    assert!(!stored.href.is_empty() && !stored.etag.is_empty(), "{stored:?}");

    let back = block_on(remote.fetch(calendar.href.clone(), stored.href.clone()))
        .expect("a fetch")
        .expect("it is there");
    assert_eq!(
        (back.href.as_str(), back.etag.as_str()),
        (stored.href.as_str(), stored.etag.as_str())
    );
    assert_eq!(bare(&back.events), bare(&[mine]), "what comes back is what was sent");
    let outside = back.events[0].outside.as_ref().expect("it says where it came from");
    assert_eq!(
        (
            outside.uid.as_str(),
            outside.href.as_str(),
            outside.etag.as_deref(),
            outside.calendar.as_str()
        ),
        (
            "council-1",
            stored.href.as_str(),
            Some(stored.etag.as_str()),
            calendar.href.as_str()
        )
    );
}

/// A write to something changed since it was read is refused, and so is
/// making something that is already there.
pub fn it_refuses_a_stale_write<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let first = block_on(remote.push(calendar.href.clone(), new_one(vec![event("u1", "First", "2026-12-14T10:00:00Z")]))).expect("kept");

    let edit = |etag: &str, title: &str| Outgoing {
        href: Some(first.href.clone()),
        etag: Some(etag.to_string()),
        events: vec![event("u1", title, "2026-12-14T10:00:00Z")],
    };
    let second = block_on(remote.push(calendar.href.clone(), edit(&first.etag, "Second"))).expect("at the version it expected");
    assert_ne!(second.etag, first.etag, "every write is a new version");
    assert_eq!(second.href, first.href);

    let stale = block_on(remote.push(calendar.href.clone(), edit(&first.etag, "Third")));
    assert_eq!(stale, Err(RemoteError::PreconditionFailed), "someone changed it after that version");
    let kept = block_on(remote.fetch(calendar.href.clone(), first.href.clone()))
        .expect("a fetch")
        .expect("there");
    assert_eq!(kept.events[0].title, "Second", "a refused write changes nothing");

    let again = block_on(remote.push(calendar.href.clone(), new_one(vec![event("u1", "Again", "2026-12-14T10:00:00Z")])));
    assert_eq!(
        again,
        Err(RemoteError::PreconditionFailed),
        "a new event may not overwrite one that is there"
    );
}

/// A pull gives the first time everything, then only what is new, changed or
/// gone since.
pub fn it_lists_what_changed_since_the_last_pull<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let mut client = Client::default();
    let empty = client.pull(&remote, &calendar);
    assert!(empty.changed.is_empty() && empty.removed.is_empty());

    let a = block_on(remote.push(calendar.href.clone(), new_one(vec![event("a", "A", "2026-12-14T10:00:00Z")]))).expect("kept");
    let b = block_on(remote.push(calendar.href.clone(), new_one(vec![event("b", "B", "2026-12-15T10:00:00Z")]))).expect("kept");
    let both = client.pull(&remote, &calendar);
    assert_eq!(hrefs(&both), {
        let mut want = vec![a.href.as_str(), b.href.as_str()];
        want.sort_unstable();
        want
    });

    let quiet = client.pull(&remote, &calendar);
    assert!(
        quiet.changed.is_empty() && quiet.removed.is_empty(),
        "nothing changed, nothing listed: {quiet:?}"
    );

    let a2 = block_on(remote.push(
        calendar.href.clone(),
        Outgoing {
            href: Some(a.href.clone()),
            etag: Some(a.etag.clone()),
            events: vec![event("a", "A, renamed", "2026-12-14T10:00:00Z")],
        },
    ))
    .expect("kept");
    let changed = client.pull(&remote, &calendar);
    assert_eq!(hrefs(&changed), [a.href.as_str()], "only what changed");
    assert_eq!(changed.changed[0].etag, a2.etag);
    assert_eq!(changed.changed[0].events[0].title, "A, renamed");

    // A client that has been away: it only knows the version of each.
    let mut late = Client::default();
    late.known.insert(a.href.clone(), a2.etag.clone());
    late.known.insert(b.href.clone(), b.etag.clone());
    late.known.insert("/gone.ics".into(), "\"old\"".into());
    let caught_up = late.pull(&remote, &calendar);
    assert!(caught_up.changed.is_empty(), "it already has these versions: {caught_up:?}");
    assert_eq!(caught_up.removed, ["/gone.ics"], "and it is told what it knew that is gone");
}

/// A resource removed is listed as gone, and is no longer there.
pub fn it_lists_what_was_removed<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let mut client = Client::default();
    let a = block_on(remote.push(calendar.href.clone(), new_one(vec![event("a", "A", "2026-12-14T10:00:00Z")]))).expect("kept");
    client.pull(&remote, &calendar);

    block_on(remote.remove(calendar.href.clone(), a.href.clone(), Some(a.etag.clone()))).expect("removed at its version");
    let after = client.pull(&remote, &calendar);
    assert_eq!(after.removed, std::slice::from_ref(&a.href));
    assert!(after.changed.is_empty());
    assert_eq!(block_on(remote.fetch(calendar.href.clone(), a.href.clone())), Ok(None));
    let quiet = client.pull(&remote, &calendar);
    assert!(quiet.removed.is_empty(), "it is only told once");
}

/// Removing needs the version; a wrong one is refused, and nothing is lost.
pub fn it_refuses_to_remove_a_version_it_does_not_hold<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let a = block_on(remote.push(calendar.href.clone(), new_one(vec![event("a", "A", "2026-12-14T10:00:00Z")]))).expect("kept");
    let stale = block_on(remote.remove(calendar.href.clone(), a.href.clone(), Some("\"not-this-one\"".into())));
    assert_eq!(stale, Err(RemoteError::PreconditionFailed));
    assert!(
        block_on(remote.fetch(calendar.href.clone(), a.href.clone()))
            .expect("a fetch")
            .is_some(),
        "it is still there"
    );
    block_on(remote.remove(calendar.href.clone(), a.href.clone(), None)).expect("with no version asked, it goes");
    assert_eq!(
        block_on(remote.remove(calendar.href.clone(), a.href.clone(), None)),
        Err(RemoteError::NotFound),
        "and a second time there is nothing"
    );
}

/// A series and the meetings of it that were changed or left out are one
/// resource, and come back whole.
pub fn a_series_and_its_changed_meetings_are_one_resource<R: Remote>(new: impl Fn() -> R) {
    let remote = new();
    let calendar = first_calendar(&remote);
    let mut series = event("service", "Service", "2026-12-06T10:00:00Z");
    series.recurrence = Some(Recurrence::new("FREQ=WEEKLY;COUNT=8"));
    series.except.insert(date("2026-12-13"));
    let mut carols = event("service@2026-12-20", "Carols", "2026-12-20T18:00:00Z");
    carols.id = EventId("service@2026-12-20".into());
    carols.outside.as_mut().expect("it has one").uid = "service".into();
    carols.of = Some(Replaces {
        series: EventId("service".into()),
        occurrence: date("2026-12-20"),
    });
    let sent = vec![series, carols];
    let stored = block_on(remote.push(calendar.href.clone(), new_one(sent.clone()))).expect("kept");

    let pulled = block_on(remote.pull(calendar.href.clone(), Since::everything())).expect("a pull");
    assert_eq!(pulled.changed.len(), 1, "one resource, not two");
    let resource = &pulled.changed[0];
    assert_eq!(resource.href, stored.href);
    assert_eq!(
        bare(&resource.events),
        bare(&sent),
        "the rule, the left-out date and the changed meeting come back as sent"
    );
}

fn account(id: &str, name: &str) -> Account {
    Account {
        id: AccountId(id.into()),
        name: name.into(),
        integration: "caldav".into(),
        server: "https://caldav.example.org/".into(),
        username: "me".into(),
        secret_ref: "caldav/example".into(),
        calendars: BTreeMap::new(),
    }
}

/// Records are kept whole and replaced whole, listed in id order, and one that
/// isn't an account is refused.
pub fn it_keeps_accounts<A: Accounts>(new: impl Fn() -> A) {
    let accounts = new();
    assert!(accounts.list().is_empty(), "a new store has none");
    accounts.put(account("b", "Second")).expect("kept");
    accounts.put(account("a", "First")).expect("kept");
    assert_eq!(
        accounts.list().iter().map(|account| account.id.0.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );

    let mut changed = account("a", "First, renamed");
    let mut state = caldav::CalendarState::new("/cal/work/", "Work");
    state.enabled = true;
    state.sync_token = Some("t1".into());
    state.synced.insert(
        "/cal/work/u1.ics".into(),
        caldav::Synced {
            etag: "\"e1\"".into(),
            fingerprint: "00ff".into(),
            id: Some(event::EventId("u1".into())),
            parts: [("series".to_string(), "a1 b2".to_string())].into(),
        },
    );
    changed.calendars.insert(state.href.clone(), state);
    accounts.put(changed.clone()).expect("replaced");
    assert_eq!(
        accounts.get(AccountId("a".into())),
        Some(changed),
        "the sync state comes back as it was kept"
    );
    assert_eq!(accounts.list().len(), 2);

    accounts.remove(AccountId("a".into())).expect("removed");
    assert!(accounts.get(AccountId("a".into())).is_none());
    assert_eq!(
        accounts.remove(AccountId("a".into())),
        Err(AccountError::NoSuchAccount { id: AccountId("a".into()) })
    );
}

/// An account needs a name, a server and an integration written like one.
pub fn it_refuses_what_is_not_an_account<A: Accounts>(new: impl Fn() -> A) {
    let accounts = new();
    for bad in [
        Account {
            name: " ".into(),
            ..account("a", "x")
        },
        Account {
            server: String::new(),
            ..account("a", "x")
        },
        Account {
            integration: "Google:work".into(),
            ..account("a", "x")
        },
        Account {
            id: AccountId(String::new()),
            ..account("a", "x")
        },
    ] {
        assert_eq!(accounts.put(bad), Err(AccountError::Invalid));
    }
    assert!(accounts.list().is_empty(), "a refused record is not kept");
}

/// Every promise above as a `#[test]` of its own. `suite!(<make a remote>)`
/// for a server, `suite!(accounts: <make an empty store>)` for the records.
/// One call per test file.
#[macro_export]
macro_rules! suite {
    (accounts: $new:expr) => {
        /// The account store's promises (`caldav-conformance`), one test each.
        #[allow(unused_imports)]
        mod accounts_conformance {
            use super::*;

            #[test]
            fn it_keeps_accounts() {
                $crate::it_keeps_accounts($new);
            }

            #[test]
            fn it_refuses_what_is_not_an_account() {
                $crate::it_refuses_what_is_not_an_account($new);
            }
        }
    };
    ($new:expr) => {
        /// The server's promises (`caldav-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_lists_its_calendars() {
                $crate::it_lists_its_calendars($new);
            }

            #[test]
            fn it_keeps_what_is_pushed_and_hands_it_back() {
                $crate::it_keeps_what_is_pushed_and_hands_it_back($new);
            }

            #[test]
            fn it_refuses_a_stale_write() {
                $crate::it_refuses_a_stale_write($new);
            }

            #[test]
            fn it_lists_what_changed_since_the_last_pull() {
                $crate::it_lists_what_changed_since_the_last_pull($new);
            }

            #[test]
            fn it_lists_what_was_removed() {
                $crate::it_lists_what_was_removed($new);
            }

            #[test]
            fn it_refuses_to_remove_a_version_it_does_not_hold() {
                $crate::it_refuses_to_remove_a_version_it_does_not_hold($new);
            }

            #[test]
            fn a_series_and_its_changed_meetings_are_one_resource() {
                $crate::a_series_and_its_changed_meetings_are_one_resource($new);
            }
        }
    };
}
