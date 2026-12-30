//! A Drive node in memory, driven by hand, for tests that need no network
//! and no clock.
//!
//! It speaks Drive's protocol (`drive-proto`) to real `drive-client`
//! clients: it answers a join with what the client lacks, keeps each
//! document as a Loro document of its own, passes every update to the other
//! devices in the room, and keeps a live listing of its documents. Nothing
//! moves until [`FakeNode::pump`] is called, so a test says exactly when a
//! message arrives (and the client's own locks are never held while it does).
//!
//! It can also lose what it should pass on ([`FakeNode::lose_next`]) and cut
//! a device's connection ([`FakeNode::cut`]), which is what a phone going
//! through a tunnel does.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, Waker},
    time::Duration,
};

use drive_client::{Connection, Transport, Wire};
use drive_proto::{DocInfo, ToClient, ToNode, decode, encode, under};
use loro::{ExportMode, LoroDoc, VersionVector};

use crate::DriveDocuments;

/// The node. Cloning it is the same node.
#[derive(Clone, Default)]
pub struct FakeNode {
    state: Arc<Mutex<State>>,
    address: Option<String>,
}

#[derive(Default)]
struct State {
    rooms: BTreeMap<String, LoroDoc>,
    connections: BTreeMap<u64, Link>,
    queue: VecDeque<Delivery>,
    next_connection: u64,
    next_device: usize,
    /// How many of the updates the node would pass on are lost instead.
    lose: usize,
}

struct Link {
    device: usize,
    wire: Wire,
    open: bool,
    joined: BTreeSet<String>,
    listing: BTreeSet<String>,
}

enum Delivery {
    Opened(u64),
    Frame(u64, Vec<u8>),
    Closed(u64),
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeNode {
    pub fn new() -> FakeNode {
        FakeNode::default()
    }

    /// A node that says it is at `address`, for a test with more than one.
    pub fn at(address: &str) -> FakeNode {
        FakeNode {
            address: Some(address.to_string()),
            ..FakeNode::default()
        }
    }

    /// The same node, at another address.
    #[must_use]
    pub fn also_at(&self, address: &str) -> FakeNode {
        FakeNode {
            address: Some(address.to_string()),
            state: self.state.clone(),
        }
    }

    /// A new device: its number (for [`FakeNode::cut`]) and the transport its
    /// client connects through.
    pub fn device(&self) -> (usize, FakeTransport) {
        let mut state = lock(&self.state);
        let device = state.next_device;
        state.next_device += 1;
        (
            device,
            FakeTransport {
                node: self.clone(),
                device,
            },
        )
    }

    /// Deliver everything that is waiting, and what that makes the clients
    /// send in turn, until nothing is. Returns how many messages that was.
    pub fn pump(&self) -> usize {
        let mut delivered = 0;
        loop {
            // The lock is not held while a client hears: it answers by
            // sending, which comes back here.
            let next = {
                let mut state = lock(&self.state);
                let Some(delivery) = state.queue.pop_front() else {
                    return delivered;
                };
                match delivery {
                    Delivery::Opened(id) => state.connections.get_mut(&id).map(|link| {
                        link.open = true;
                        (link.wire.clone(), Delivery::Opened(id))
                    }),
                    Delivery::Frame(id, frame) => state
                        .connections
                        .get(&id)
                        .map(|link| (link.wire.clone(), Delivery::Frame(id, frame))),
                    Delivery::Closed(id) => state.connections.remove(&id).map(|link| (link.wire, Delivery::Closed(id))),
                }
            };
            let Some((wire, delivery)) = next else { continue };
            delivered += 1;
            match delivery {
                Delivery::Opened(_) => wire.opened(),
                Delivery::Frame(_, frame) => wire.message(&frame),
                Delivery::Closed(_) => wire.closed(),
            }
        }
    }

    /// The next `count` updates the node would pass on to another device are
    /// lost instead (the node keeps them: a join gets them back).
    pub fn lose_next(&self, count: usize) {
        lock(&self.state).lose = count;
    }

    /// Cut every connection of `device`: it hears that it closed on the next
    /// [`FakeNode::pump`], and its client connects again a moment later.
    pub fn cut(&self, device: usize) {
        let mut state = lock(&self.state);
        let ids: Vec<u64> = state
            .connections
            .iter()
            .filter(|(_, link)| link.device == device)
            .map(|(id, _)| *id)
            .collect();
        state.queue.extend(ids.into_iter().map(Delivery::Closed));
    }

    /// The documents the node holds that have anything in them.
    pub fn documents(&self) -> Vec<String> {
        listed(&lock(&self.state)).into_iter().map(|info| info.id).collect()
    }

    fn receive(&self, connection: u64, message: ToNode) {
        let mut state = lock(&self.state);
        match message {
            ToNode::Hello { .. } => {
                send(&mut state, connection, &ToClient::Welcome { peer: connection });
            }
            ToNode::Join { doc, version_vector } => {
                let room = state.rooms.entry(doc.clone()).or_default();
                let theirs = VersionVector::decode(&version_vector).unwrap_or_default();
                let bytes = room.export(ExportMode::updates(&theirs)).unwrap_or_default();
                let reply = ToClient::Synced {
                    doc: doc.clone(),
                    bytes,
                    version_vector: room.oplog_vv().encode(),
                };
                if let Some(link) = state.connections.get_mut(&connection) {
                    link.joined.insert(doc);
                }
                send(&mut state, connection, &reply);
            }
            ToNode::Update { doc, bytes } => {
                let room = state.rooms.entry(doc.clone()).or_default();
                let was_empty = room.oplog_vv().is_empty();
                if room.import(&bytes).is_err() {
                    return;
                }
                let info = info(&doc, room);
                let others: Vec<u64> = state
                    .connections
                    .iter()
                    .filter(|(id, link)| **id != connection && link.joined.contains(&doc))
                    .map(|(id, _)| *id)
                    .collect();
                for other in others {
                    if state.lose > 0 {
                        state.lose -= 1;
                        continue;
                    }
                    send(
                        &mut state,
                        other,
                        &ToClient::Update {
                            doc: doc.clone(),
                            bytes: bytes.clone(),
                        },
                    );
                }
                if was_empty {
                    tell_listeners(&mut state, &info);
                }
            }
            ToNode::Leave { doc } => {
                if let Some(link) = state.connections.get_mut(&connection) {
                    link.joined.remove(&doc);
                }
            }
            ToNode::List { prefix } => {
                let docs = listed_under(&state, &prefix);
                send(&mut state, connection, &ToClient::Docs { prefix, docs });
            }
            ToNode::ListSubscribe { prefix } => {
                if let Some(link) = state.connections.get_mut(&connection) {
                    link.listing.insert(prefix.clone());
                }
                let docs = listed_under(&state, &prefix);
                send(&mut state, connection, &ToClient::Docs { prefix, docs });
            }
            ToNode::ListUnsubscribe { prefix } => {
                if let Some(link) = state.connections.get_mut(&connection) {
                    link.listing.remove(&prefix);
                }
            }
            // Presence, agents and files: nothing a document needs.
            _ => {}
        }
    }
}

fn info(id: &str, room: &LoroDoc) -> DocInfo {
    DocInfo {
        id: id.to_string(),
        peers: 0,
        bytes: room.export(ExportMode::Snapshot).map_or(0, |b| b.len() as u64),
    }
}

fn listed(state: &State) -> Vec<DocInfo> {
    state
        .rooms
        .iter()
        .filter(|(_, room)| !room.oplog_vv().is_empty())
        .map(|(id, room)| info(id, room))
        .collect()
}

fn listed_under(state: &State, prefix: &str) -> Vec<DocInfo> {
    listed(state).into_iter().filter(|info| under(prefix, &info.id)).collect()
}

fn send(state: &mut State, connection: u64, message: &ToClient) {
    state.queue.push_back(Delivery::Frame(connection, encode(message)));
}

/// A document got its first content: everyone following a listing it is
/// under is told.
fn tell_listeners(state: &mut State, info: &DocInfo) {
    let told: Vec<(u64, String)> = state
        .connections
        .iter()
        .flat_map(|(id, link)| {
            link.listing
                .iter()
                .filter(|prefix| under(prefix, &info.id))
                .map(|prefix| (*id, prefix.clone()))
        })
        .collect();
    for (id, prefix) in told {
        let message = ToClient::Listed {
            prefix,
            docs: vec![info.clone()],
            removed: Vec::new(),
        };
        send(state, id, &message);
    }
}

/// What a client connects through to reach a [`FakeNode`].
pub struct FakeTransport {
    node: FakeNode,
    device: usize,
}

impl Transport for FakeTransport {
    fn open(&self, wire: Wire) -> Option<Box<dyn Connection>> {
        let mut state = lock(&self.node.state);
        let id = state.next_connection;
        state.next_connection += 1;
        state.connections.insert(
            id,
            Link {
                device: self.device,
                wire,
                open: false,
                joined: BTreeSet::new(),
                listing: BTreeSet::new(),
            },
        );
        state.queue.push_back(Delivery::Opened(id));
        Some(Box::new(FakeConnection {
            node: self.node.clone(),
            id,
        }))
    }

    fn describe(&self) -> String {
        match &self.node.address {
            Some(address) => address.clone(),
            None => format!("fake node, device {}", self.device),
        }
    }
}

struct FakeConnection {
    node: FakeNode,
    id: u64,
}

impl Connection for FakeConnection {
    fn is_open(&self) -> bool {
        lock(&self.node.state).connections.get(&self.id).is_some_and(|link| link.open)
    }

    fn send(&self, frame: Vec<u8>) -> bool {
        if !self.is_open() {
            return false;
        }
        match decode::<ToNode>(&frame) {
            Ok(message) => {
                self.node.receive(self.id, message);
                true
            }
            Err(_) => false,
        }
    }

    fn close(&self) {
        lock(&self.node.state).queue.push_back(Delivery::Closed(self.id));
    }
}

/// Deliver everything, and let each client handle the events that made, until
/// a round does neither: what a test calls after it changed something.
///
/// # Panics
///
/// If it does not settle in a thousand rounds (two clients answering each
/// other for ever).
pub fn settle(node: &FakeNode, clients: &[&DriveDocuments]) {
    for _ in 0..1000 {
        let moved = node.pump() + clients.iter().map(|client| client.process_events()).sum::<usize>();
        if moved == 0 {
            return;
        }
    }
    panic!("the node and its clients never went quiet");
}

/// Run `work` to its end, [settling](settle) meanwhile: for what waits for
/// the node to answer.
///
/// # Panics
///
/// If it is not done in a minute.
pub fn settle_during<T>(node: &FakeNode, clients: &[&DriveDocuments], work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut context = Context::from_waker(Waker::noop());
    for _ in 0..60_000 {
        settle(node, clients);
        if let Poll::Ready(done) = work.as_mut().poll(&mut context) {
            return done;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("it was never done");
}

/// [Settle](settle) until `ready`: a copy is read from the disk on a thread
/// of its own, which no number of rounds waits for.
///
/// # Panics
///
/// If it is not ready in a minute.
pub fn settle_until(node: &FakeNode, clients: &[&DriveDocuments], ready: impl Fn() -> bool) {
    let looking = std::future::poll_fn(|_| if ready() { Poll::Ready(()) } else { Poll::Pending });
    settle_during(node, clients, looking);
}

/// An access token that says it is for the account `subject` of
/// `https://issuer.example`; nobody signed it.
pub fn token_for(subject: &str) -> String {
    const SIX: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let claims = format!(r#"{{"iss":"https://issuer.example","sub":"{subject}"}}"#);
    let mut token = String::from("e30.");
    for three in claims.as_bytes().chunks(3) {
        let bits = three
            .iter()
            .zip([16, 8, 0])
            .fold(0_u32, |bits, (byte, shift)| bits | u32::from(*byte) << shift);
        let sixes = [18, 12, 6, 0].map(|shift| char::from(SIX[(bits >> shift) as usize & 63]));
        token.extend(&sixes[..=three.len()]);
    }
    token + ".c2ln"
}
