//! Task's documents carried through Drive, live.
//!
//! [`DriveDocuments`] is a [`DocumentSource`]: it hands out the Loro document
//! called `task:capture` (and `task:todo`, `task:event`, `task:timer`,
//! `project:<id>`) as `<org>/task:capture` on a Drive node, through
//! `drive-client`. Everything else (what is in a document, how an edit is
//! written) is the document crates' and `document-items`'.
//!
//! # How a change travels
//!
//! - **Out.** A document crate writes to its [`Document`] and calls
//!   [`Document::commit`]; the commit hook here is `Drive::commit(id)`, which
//!   commits the Loro document and sends the change to the node (or queues it
//!   while offline, and keeps this device's copy on disk).
//! - **In.** The node passes every other device's change to this client,
//!   which imports it into the same `LoroDoc`. Loro fires the document's
//!   root subscription on every import, and that is what `subscribe` (the
//!   contracts' `changes()`) is built on in `document-items`. Nothing here
//!   has to tell a document that something arrived.
//! - **Lost messages.** On every connect the client joins each document with
//!   its version vector and the node answers with exactly what it lacks (and
//!   asks for what the node lacks), so a dropped update, a long offline
//!   spell and a restart all end the same way.
//! - **Names.** `names("project:")` and `watch_names` follow the node's
//!   live listing of the org's documents under a prefix, which is how a
//!   project another device made shows up here.
//!
//! The listing arrives as client events. [`DriveDocuments::run_events`] reads
//! them on a thread (what an app does); a test without a thread calls
//! [`DriveDocuments::process_events`] when it chooses.
//!
//! [`fake`] is a Drive node in memory, driven by hand, for tests that need no
//! network and no clock.

pub mod fake;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    thread::JoinHandle,
    time::{Duration, Instant},
};

use document_items::{Document, DocumentSource};
#[cfg(not(target_arch = "wasm32"))]
use drive_client::DocState;
use drive_client::{Drive, Event, EventStream, Status, Transport};
use drive_proto::{qualify, unqualify};
#[cfg(not(target_arch = "wasm32"))]
use futures_executor::block_on;
use futures_util::StreamExt;

/// A wait that gave up polls this often.
#[cfg(not(target_arch = "wasm32"))]
const POLL: Duration = Duration::from_millis(10);

/// Keep this device's copies of the documents in `dir` (the client's folder is
/// one for the whole process, so call this before connecting). Without it
/// they go to `DRIVE_CLIENT_DIR`, else the user's data folder. A browser
/// keeps them in its own storage.
#[cfg(not(target_arch = "wasm32"))]
pub fn keep_copies_in(dir: &std::path::Path) {
    drive_client::set_data_dir(dir);
}

type Watcher = Arc<dyn Fn() + Send + Sync>;

/// Task's documents in one org on a Drive node.
#[derive(Clone)]
pub struct DriveDocuments {
    shared: Arc<Shared>,
}

/// The client. A browser runs one thread, so its client is not `Send`; it is
/// handed to the (`Send`) document traits behind a wrapper that is, and that
/// panics if another thread ever touched it (none exists).
#[cfg(target_arch = "wasm32")]
type Client = send_wrapper::SendWrapper<Drive>;
#[cfg(not(target_arch = "wasm32"))]
type Client = Drive;

fn client(drive: Drive) -> Client {
    #[cfg(target_arch = "wasm32")]
    {
        send_wrapper::SendWrapper::new(drive)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        drive
    }
}

struct Shared {
    drive: Client,
    org: String,
    events: Mutex<Option<EventStream>>,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    opened: BTreeMap<String, Document>,
    /// By the prefix as callers say it (`project:`).
    listings: BTreeMap<String, Listing>,
}

#[derive(Default)]
struct Listing {
    /// The names the node lists, once it has said.
    names: Option<Vec<String>>,
    watchers: Vec<Watcher>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DriveDocuments {
    /// Connect to the node at `url` (`ws://host:port/sync`; `None` is
    /// `DRIVE_NODE`, else this computer's own node) as org `org`.
    ///
    /// The documents' copies on this device are kept where `drive-client`
    /// keeps them (`drive_client::set_data_dir`, else `DRIVE_CLIENT_DIR`,
    /// else the user's data folder).
    pub fn connect(org: &str, url: Option<String>, token: Option<String>) -> DriveDocuments {
        let (drive, events) = Drive::connect_with(url, token);
        DriveDocuments::with(org, drive, events)
    }

    /// Connect through any transport: [`fake::FakeNode::transport`] in a test.
    pub fn connect_via(org: &str, transport: impl Transport, token: Option<String>) -> DriveDocuments {
        let (drive, events) = Drive::connect_via(transport, token);
        DriveDocuments::with(org, drive, events)
    }

    fn with(org: &str, drive: Drive, events: EventStream) -> DriveDocuments {
        DriveDocuments {
            shared: Arc::new(Shared {
                drive: client(drive),
                org: org.to_string(),
                events: Mutex::new(Some(events)),
                kept: Mutex::new(Kept::default()),
            }),
        }
    }

    /// The org every document name is qualified with.
    pub fn org(&self) -> &str {
        &self.shared.org
    }

    /// The full id of a document on the node (`<org>/task:capture`).
    pub fn id(&self, name: &str) -> String {
        qualify(&self.shared.org, name)
    }

    /// Whether this client is connected to the node now.
    pub fn online(&self) -> bool {
        self.shared.drive.status() == Status::Online
    }

    /// Use this access token from the next handshake on (`None`: none). A
    /// new one reconnects, so the node sees it; what was edited meanwhile
    /// is kept and sent. An app calls it each time the token is refreshed.
    pub fn set_token(&self, token: Option<String>) {
        self.shared.drive.set_token(token);
    }

    /// Read the node's events for as long as this client lives: on a thread
    /// of its own natively, on the page's own task in a browser (which has
    /// no threads). An app calls this once, instead of [`run_events`].
    ///
    /// [`run_events`]: DriveDocuments::run_events
    ///
    /// # Panics
    ///
    /// If the events are being read already.
    pub fn follow_events(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        drop(self.run_events());
        #[cfg(target_arch = "wasm32")]
        {
            let mut events = lock(&self.shared.events)
                .take()
                .expect("the events are read once: follow_events, or process_events");
            let shared = Arc::downgrade(&self.shared);
            wasm_bindgen_futures::spawn_local(async move {
                while let Some(event) = events.next().await {
                    let Some(shared) = Weak::upgrade(&shared) else { return };
                    DriveDocuments { shared }.handle(event);
                }
            });
        }
    }

    /// Read the node's events on a thread of its own, for as long as this
    /// client lives. An app calls this once. The thread ends when the
    /// connection is dropped for good.
    ///
    /// # Panics
    ///
    /// If the events are being read already (this or [`process_events`]).
    ///
    /// [`process_events`]: DriveDocuments::process_events
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_events(&self) -> JoinHandle<()> {
        let mut events = lock(&self.shared.events)
            .take()
            .expect("the events are read once: run_events, or process_events");
        let shared = Arc::downgrade(&self.shared);
        std::thread::Builder::new()
            .name("drive-documents-events".into())
            .spawn(move || {
                while let Some(event) = block_on(events.next()) {
                    // The client is gone when nothing holds it: end with it.
                    let Some(shared) = Weak::upgrade(&shared) else { return };
                    DriveDocuments { shared }.handle(event);
                }
            })
            .expect("a thread can be started")
    }

    /// Handle every event that has arrived, and return how many there were.
    /// For a test (or an app) that has no thread reading them.
    ///
    /// # Panics
    ///
    /// If [`run_events`](DriveDocuments::run_events) has the events.
    pub fn process_events(&self) -> usize {
        let mut handled = 0;
        loop {
            let event = {
                let mut events = lock(&self.shared.events);
                let events = events.as_mut().expect("the events are read once: run_events, or process_events");
                events.try_recv()
            };
            match event {
                Ok(event) => {
                    self.handle(event);
                    handled += 1;
                }
                // Nothing yet, or the client is gone.
                Err(_) => return handled,
            }
        }
    }

    fn handle(&self, event: Event) {
        let Event::Docs { prefix, docs } = event else {
            // Status and per-document changes need no handling here: a
            // document's own subscription hears its changes, and callers ask
            // `status` and `flush` when they care.
            return;
        };
        let org = &self.shared.org;
        let told: Vec<Watcher> = {
            let mut kept = lock(&self.shared.kept);
            let mut told = Vec::new();
            for (short, listing) in &mut kept.listings {
                if qualify(org, short) != prefix {
                    continue;
                }
                let names: Vec<String> = docs.iter().map(|doc| unqualify(org, &doc.id).to_string()).collect();
                if listing.names.as_ref() != Some(&names) {
                    listing.names = Some(names);
                    told.extend(listing.watchers.iter().cloned());
                }
            }
            told
        };
        for told in told {
            told();
        }
    }

    /// Follow the node's listing under `prefix`, once.
    fn follow(&self, prefix: &str) {
        let first = {
            let mut kept = lock(&self.shared.kept);
            let fresh = !kept.listings.contains_key(prefix);
            kept.listings.entry(prefix.to_string()).or_default();
            fresh
        };
        if first {
            self.shared.drive.subscribe_list(&qualify(&self.shared.org, prefix));
        }
    }

    /// Wait until this device's copy of every document opened so far is read
    /// and, when there is a node to ask, the node has answered for each: what
    /// a command-line run does before it reads. `false` if `timeout` passed
    /// first (offline, say): what is here is this device's copy.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_synced(&self, timeout: Duration) -> bool {
        until(timeout, || {
            let kept = lock(&self.shared.kept);
            kept.opened.keys().all(|name| {
                let id = self.id(name);
                self.shared.drive.is_restored(&id) && self.shared.drive.is_synced(&id)
            })
        })
    }

    /// Wait until the node has every change made here to every document
    /// opened, after keeping this device's copies: what a command-line run
    /// does before it exits. `false` if `timeout` passed first.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn flush(&self, timeout: Duration) -> bool {
        self.shared.drive.save_now();
        until(timeout, || {
            let kept = lock(&self.shared.kept);
            kept.opened
                .keys()
                .all(|name| self.shared.drive.state(&self.id(name)) == DocState::Saved)
        })
    }
}

/// Poll `ready` until it is true or `timeout` passes.
#[cfg(not(target_arch = "wasm32"))]
fn until(timeout: Duration, ready: impl Fn() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if ready() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

impl DocumentSource for DriveDocuments {
    fn open(&self, name: &str) -> Document {
        let told: Vec<Watcher> = {
            let mut kept = lock(&self.shared.kept);
            if let Some(document) = kept.opened.get(name) {
                return document.clone();
            }
            let id = self.id(name);
            let doc = self.shared.drive.open(&id);
            let (drive, taking) = (self.shared.drive.clone(), self.shared.drive.clone());
            let taking_id = id.clone();
            let document = Document::new(doc, Arc::new(move || drive.commit(&id)))
                .with_merge(Arc::new(move |change| taking.import_local(&taking_id, change)));
            kept.opened.insert(name.to_string(), document.clone());
            kept.listings
                .iter()
                .filter(|(prefix, _)| name.starts_with(prefix.as_str()))
                .flat_map(|(_, listing)| listing.watchers.iter().cloned())
                .collect()
        };
        for told in told {
            told();
        }
        lock(&self.shared.kept).opened[name].clone()
    }

    fn names(&self, prefix: &str) -> Vec<String> {
        self.follow(prefix);
        let kept = lock(&self.shared.kept);
        let mut names: Vec<String> = kept.opened.keys().filter(|name| name.starts_with(prefix)).cloned().collect();
        if let Some(listed) = kept.listings.get(prefix).and_then(|l| l.names.as_ref()) {
            names.extend(listed.iter().filter(|name| name.starts_with(prefix)).cloned());
        }
        names.sort();
        names.dedup();
        names
    }

    fn watch_names(&self, prefix: &str, changed: Watcher) {
        self.follow(prefix);
        lock(&self.shared.kept)
            .listings
            .get_mut(prefix)
            .expect("`follow` made the listing")
            .watchers
            .push(changed);
    }
}

#[cfg(test)]
mod tests;
