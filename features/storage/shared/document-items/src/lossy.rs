//! A network between copies of one document that loses messages, repeats
//! them and delivers them late and in any order: what every document crate's
//! convergence tests run its replicas over.
//!
//! Each replica's local commits become messages (one Loro update each). A
//! message goes to every other replica, and the network decides what
//! happens to it ([`Weather`]): lost for good, delivered twice, held back
//! for a later round, or delivered now, in a shuffled order. Nothing is
//! timed, nothing sleeps: a round is a function call, and the same seed
//! gives the same rounds.
//!
//! Loss is repaired the way Drive repairs it: [`Network::catch_up`] has every
//! replica tell every other the version it has, and answer with what the
//! other lacks (a join's `Synced`). After that, every replica must hold the
//! same document and every edit ever committed.

use std::sync::{Arc, Mutex, PoisonError};

use loro::{ExportMode, LoroDoc, VersionVector};

/// What the network does to messages, each as a percentage of every hundred.
#[derive(Debug, Clone, Copy, Default)]
pub struct Weather {
    /// Lost for good.
    pub lose: u32,
    /// Delivered twice.
    pub again: u32,
    /// Held back: not delivered this round.
    pub late: u32,
}

impl Weather {
    /// A quarter lost, a fifth repeated, a fifth late.
    pub const STORMY: Weather = Weather {
        lose: 25,
        again: 20,
        late: 20,
    };
}

struct Replica {
    doc: LoroDoc,
    outbox: Arc<Mutex<Vec<Vec<u8>>>>,
    _subscription: loro::Subscription,
}

struct Message {
    to: usize,
    bytes: Vec<u8>,
}

/// Replicas of one document and the messages between them.
pub struct Network {
    replicas: Vec<Replica>,
    flight: Vec<Message>,
    random: u64,
    lost: usize,
    delivered: usize,
}

impl Network {
    /// A network between `docs` (each already a replica of the same
    /// document, or all empty). `seed` fixes what happens to every message.
    pub fn new(docs: impl IntoIterator<Item = LoroDoc>, seed: u64) -> Network {
        let replicas = docs
            .into_iter()
            .map(|doc| {
                let outbox = Arc::new(Mutex::new(Vec::new()));
                let writing = outbox.clone();
                let subscription = doc.subscribe_local_update(Box::new(move |bytes| {
                    writing.lock().unwrap_or_else(PoisonError::into_inner).push(bytes.clone());
                    true
                }));
                Replica {
                    doc,
                    outbox,
                    _subscription: subscription,
                }
            })
            .collect();
        Network {
            replicas,
            flight: Vec::new(),
            random: seed | 1,
            lost: 0,
            delivered: 0,
        }
    }

    fn next(&mut self) -> u64 {
        // xorshift64: small, and the same on every machine.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.next() % 100 < u64::from(percent)
    }

    /// Everything each replica has committed since the last call goes in
    /// flight, to every other replica.
    pub fn send(&mut self) {
        let mut sent = Vec::new();
        for (from, replica) in self.replicas.iter().enumerate() {
            let made: Vec<Vec<u8>> = std::mem::take(&mut *replica.outbox.lock().unwrap_or_else(PoisonError::into_inner));
            for bytes in made {
                for to in (0..self.replicas.len()).filter(|to| *to != from) {
                    sent.push(Message { to, bytes: bytes.clone() });
                }
            }
        }
        self.flight.extend(sent);
    }

    /// One round: each message in flight is lost, held back, or delivered
    /// (once or twice), in a shuffled order. A message that arrives before
    /// the ones it follows waits in the replica until they come, as Loro
    /// holds such an update.
    pub fn deliver(&mut self, weather: Weather) {
        let mut flight = std::mem::take(&mut self.flight);
        // Fisher-Yates, so the order is the seed's.
        for at in (1..flight.len()).rev() {
            let other = usize::try_from(self.next() % (at as u64 + 1)).expect("an index fits");
            flight.swap(at, other);
        }
        for message in flight {
            if self.chance(weather.lose) {
                self.lost += 1;
                continue;
            }
            if self.chance(weather.late) {
                self.flight.push(message);
                continue;
            }
            let times = if self.chance(weather.again) { 2 } else { 1 };
            for _ in 0..times {
                // A repeat is refused or ignored by the document; either is fine.
                let _ = self.replicas[message.to].doc.import(&message.bytes);
                self.delivered += 1;
            }
        }
    }

    /// Every replica tells every other what it has and is answered with what
    /// it lacks: how a lost message is made good.
    pub fn catch_up(&mut self) {
        for asking in 0..self.replicas.len() {
            for answering in (0..self.replicas.len()).filter(|other| *other != asking) {
                let has = self.replicas[asking].doc.oplog_vv();
                let answer = answer(&self.replicas[answering].doc, &has);
                let _ = self.replicas[asking].doc.import(&answer);
            }
        }
    }

    /// Messages lost for good so far.
    pub fn lost(&self) -> usize {
        self.lost
    }

    /// Messages delivered so far (a repeat counts each time).
    pub fn delivered(&self) -> usize {
        self.delivered
    }

    /// Messages still in flight.
    pub fn in_flight(&self) -> usize {
        self.flight.len()
    }

    /// Whether every replica holds the same document. A root map nothing was
    /// ever written to (one replica read it, another didn't) is not a
    /// difference.
    pub fn same(&self) -> bool {
        let first = self.replicas.first().map(|replica| held(&replica.doc));
        self.replicas.iter().all(|replica| Some(held(&replica.doc)) == first)
    }
}

/// The roots of `doc` that hold something.
fn held(doc: &LoroDoc) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::Value::from(doc.get_deep_value()) {
        serde_json::Value::Object(roots) => roots
            .into_iter()
            .filter(|(_, root)| root.as_object().is_none_or(|fields| !fields.is_empty()))
            .collect(),
        other => panic!("a document is an object, not {other}"),
    }
}

/// What `doc` has that a copy at version `has` lacks, as one update.
fn answer(doc: &LoroDoc, has: &VersionVector) -> Vec<u8> {
    doc.export(ExportMode::updates(has)).expect("a document exports its own history")
}
