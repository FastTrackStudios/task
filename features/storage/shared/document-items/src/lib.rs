//! Things kept in a Loro document, the way every Task document keeps them.
//!
//! Task's data is Loro documents synced through Drive. Four of the five
//! (captures, to-dos, events, timer entries) are a **collection of items**,
//! and this is the one way they are laid out and written:
//!
//! ```text
//! <root map: "captures", "todos", "events" or "entries">
//!   <item id>: a mergeable map
//!     <field>: a value (null, bool, number, string, or a whole nested value)
//!     <set field>: a map of <element as JSON> → true      (tags, contexts, …)
//!     <text field>: a text, once somebody wrote in it     (notes)
//! ```
//!
//! - **Field by field.** Two devices editing different fields of one item
//!   (the title on the phone, the due date on the laptop) both keep their
//!   edit. The same field edited on both is last writer wins, the same on
//!   every device. A value with structure of its own (a placed time slot, a
//!   person, a rule) is one field: it is edited as a unit.
//! - **Sets are sets.** A field the document is told is a set is a map of its
//!   elements, so two devices adding different tags both keep theirs, and a
//!   date completed on two devices is one date.
//! - **Texts are texts.** Two devices writing in the same notes both keep what
//!   they wrote ([`Items::with_texts`]). It reads as the string it is, so a
//!   version of Task that keeps notes as one value still reads them, and the
//!   string such a version writes is read here and is a text again after the
//!   next edit.
//! - **Mergeable maps.** An item is created with `ensure_mergeable_map`, so
//!   two devices that create the same id offline meet in one item instead of
//!   one hiding the other.
//! - **Written by diffing** ([`Items::write`]): a document crate asks the
//!   contract's `apply` what the list becomes, then writes only what differs
//!   between the list before and after. Storage names no action; a new
//!   action in a contract needs nothing here. Only fields that changed are
//!   written, so an edit never overwrites what another device changed in a
//!   field it did not touch.
//! - **Read whole** ([`Items::read`]): the items as the contract's values. An
//!   item that is not one (written by a newer version, or by hand) is
//!   skipped, never deleted, and the fields this version doesn't know are
//!   left as they are.
//! - **Told of every change** ([`Feed`]): a stream of the list as it is now,
//!   then again each time the document changes, here or on another device.
//!
//! Also here: [`Document`] (a Loro document and how to flush it to wherever
//! it is carried), [`DocumentSource`] (what hands out documents by name;
//! [`MemoryDocuments`] keeps them in memory), and [`lossy`], a network that
//! loses, repeats and reorders updates, for the convergence tests of every
//! document crate.

pub mod lossy;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

use futures_util::StreamExt;
use loro::{LoroDoc, LoroMap, LoroValue, UpdateOptions};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// How a document commits what was written to it: it commits the document,
/// then tells wherever it is carried (Drive) to send the change and keep a
/// copy. Drive commits through its own call, so it can stamp the change.
pub type Commit = Arc<dyn Fn() + Send + Sync>;

/// A Loro document, and how to flush it. Cheap to clone: every clone is the
/// same document.
#[derive(Clone)]
pub struct Document {
    pub doc: LoroDoc,
    commit: Commit,
}

impl Document {
    /// `doc`, committed by `commit` each time something was written to it.
    pub fn new(doc: LoroDoc, commit: Commit) -> Document {
        Document { doc, commit }
    }

    /// A document kept here and nowhere else.
    pub fn local() -> Document {
        let doc = LoroDoc::new();
        let committing = doc.clone();
        Document::new(doc, Arc::new(move || committing.commit()))
    }

    /// A document kept here and nowhere else, whose changes are by `peer`:
    /// the same number gives the same ordering of concurrent edits, so a test
    /// can say who wins.
    ///
    /// # Panics
    ///
    /// Never for a document nothing has been written to yet.
    pub fn local_peer(peer: u64) -> Document {
        let document = Document::local();
        document
            .doc
            .set_peer_id(peer)
            .expect("a document with no changes takes any peer id");
        document
    }

    /// Commit what was written, and flush it.
    pub fn commit(&self) {
        (self.commit)();
    }
}

/// What hands out documents by name. The org is the source's own: a name is
/// `task:capture`, which Drive qualifies as `<org>/task:capture`.
pub trait DocumentSource: Send + Sync {
    /// The document called `name`, opened (and empty, until what is kept of
    /// it arrives) if it wasn't yet. The same name is the same document.
    fn open(&self, name: &str) -> Document;

    /// The names that start with `prefix` and exist now (`project:`).
    fn names(&self, prefix: &str) -> Vec<String>;

    /// Call `changed` whenever the names that start with `prefix` change (a
    /// document appeared, here or on another device).
    fn watch_names(&self, prefix: &str, changed: Arc<dyn Fn() + Send + Sync>);
}

/// Documents in memory: nothing is carried anywhere. For tests, and for an
/// app that runs with no Drive.
#[derive(Default)]
pub struct MemoryDocuments {
    kept: Mutex<MemoryKept>,
}

#[derive(Default)]
struct MemoryKept {
    documents: BTreeMap<String, Document>,
    watchers: Vec<(String, Arc<dyn Fn() + Send + Sync>)>,
}

impl MemoryDocuments {
    pub fn new() -> MemoryDocuments {
        MemoryDocuments::default()
    }
}

impl DocumentSource for MemoryDocuments {
    fn open(&self, name: &str) -> Document {
        let (document, told) = {
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(document) = kept.documents.get(name) {
                return document.clone();
            }
            let document = Document::local();
            kept.documents.insert(name.to_string(), document.clone());
            let told: Vec<_> = kept
                .watchers
                .iter()
                .filter(|(prefix, _)| name.starts_with(prefix.as_str()))
                .map(|(_, told)| told.clone())
                .collect();
            (document, told)
        };
        // Told outside the lock: a watcher may open a document.
        for told in told {
            told();
        }
        document
    }

    fn names(&self, prefix: &str) -> Vec<String> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.documents.keys().filter(|name| name.starts_with(prefix)).cloned().collect()
    }

    fn watch_names(&self, prefix: &str, changed: Arc<dyn Fn() + Send + Sync>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.watchers.push((prefix.to_string(), changed));
    }
}

/// A collection of items in one document. See the crate's docs.
#[derive(Clone)]
pub struct Items {
    document: Document,
    root: &'static str,
    sets: &'static [&'static str],
    texts: &'static [&'static str],
}

impl Items {
    /// The items under the root map `root` of `document`; `sets` are the
    /// fields that are sets.
    pub fn new(document: Document, root: &'static str, sets: &'static [&'static str]) -> Items {
        Items {
            document,
            root,
            sets,
            texts: &[],
        }
    }

    /// The same items, with `texts` the fields people write longer words in:
    /// what two devices write in one of them at the same time is merged, not
    /// one kept and the other lost.
    #[must_use]
    pub fn with_texts(self, texts: &'static [&'static str]) -> Items {
        Items { texts, ..self }
    }

    /// Every item that is one of `T`.
    pub fn read<T: DeserializeOwned>(&self) -> Vec<T> {
        let LoroValue::Map(items) = self.document.doc.get_map(self.root).get_deep_value() else {
            return Vec::new();
        };
        items.values().filter_map(|item| self.decode(item)).collect()
    }

    fn decode<T: DeserializeOwned>(&self, item: &LoroValue) -> Option<T> {
        let Value::Object(mut fields) = Value::from(item.clone()) else {
            return None;
        };
        for set in self.sets {
            if let Some(Value::Object(members)) = fields.get(*set) {
                let elements = members
                    .iter()
                    .filter(|(_, on)| **on == Value::Bool(true))
                    .filter_map(|(element, _)| serde_json::from_str(element).ok())
                    .collect();
                fields.insert((*set).to_string(), Value::Array(elements));
            }
        }
        serde_json::from_value(Value::Object(fields)).ok()
    }

    /// Write what differs between `before` and `after`, then commit: an item
    /// that is gone is deleted, a new one written whole, a changed one only
    /// in the fields that changed. `id` says which item a value is.
    /// Returns whether anything was written.
    pub fn write<'a, T: Serialize + 'a>(
        &self,
        before: impl IntoIterator<Item = &'a T>,
        after: impl IntoIterator<Item = &'a T>,
        id: impl Fn(&T) -> String,
    ) -> bool {
        let keyed = |items: &mut dyn Iterator<Item = &'a T>| -> BTreeMap<String, Value> {
            items
                .map(|item| (id(item), serde_json::to_value(item).expect("a contract value is JSON")))
                .collect()
        };
        let before = keyed(&mut before.into_iter());
        let after = keyed(&mut after.into_iter());
        let root = self.document.doc.get_map(self.root);
        let mut wrote = false;
        for gone in before.keys().filter(|key| !after.contains_key(*key)) {
            root.delete(gone).expect("a map of an open document takes a delete");
            wrote = true;
        }
        for (key, item) in &after {
            let was = before.get(key);
            if was == Some(item) {
                continue;
            }
            if let Value::Object(fields) = item {
                let was = was.and_then(Value::as_object);
                self.write_item(&root, key, was, fields);
                wrote = true;
            }
        }
        if wrote {
            self.document.commit();
        }
        wrote
    }

    fn write_item(&self, root: &LoroMap, id: &str, was: Option<&serde_json::Map<String, Value>>, fields: &serde_json::Map<String, Value>) {
        let item = ensure_map(root, id);
        for (name, value) in fields {
            let was = was.and_then(|was| was.get(name));
            if was == Some(value) {
                continue;
            }
            match value {
                _ if self.sets.contains(&name.as_str()) => write_set(&item, name, was, value),
                Value::String(words) if self.texts.contains(&name.as_str()) && !(was.is_none() && words.is_empty()) => {
                    write_text(&item, name, words);
                }
                _ => item
                    .insert(name, LoroValue::from(value.clone()))
                    .expect("a map of an open document takes a value"),
            }
        }
    }

    /// A feed of this document's changes.
    pub fn feed(&self) -> Feed {
        Feed::new(&self.document.doc)
    }
}

/// The mergeable map at `key`; one that isn't (a plain value was there) is
/// replaced.
fn ensure_map(parent: &LoroMap, key: &str) -> LoroMap {
    parent.ensure_mergeable_map(key).unwrap_or_else(|_| {
        parent.delete(key).expect("a map of an open document takes a delete");
        parent
            .ensure_mergeable_map(key)
            .expect("a key with nothing at it takes a mergeable map")
    })
}

/// Bring the set at `name` from what `was` held to what `now` holds: the
/// elements added are added, the ones taken out are taken out, and every
/// other element, whoever added it, stays.
fn write_set(item: &LoroMap, name: &str, was: Option<&Value>, now: &Value) {
    let elements = |value: Option<&Value>| -> BTreeSet<String> {
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|element| element.to_string())
            .collect()
    };
    let (was, now) = (elements(was), elements(Some(now)));
    if was == now {
        return;
    }
    let set = ensure_map(item, name);
    for removed in was.difference(&now) {
        set.delete(removed).expect("a map of an open document takes a delete");
    }
    for added in now.difference(&was) {
        set.insert(added, true).expect("a map of an open document takes a value");
    }
}

/// Make the text at `name` say `now`, writing only where it differs, so what
/// another device writes in the same text at the same time stays.
fn write_text(item: &LoroMap, name: &str, now: &str) {
    let text = item.ensure_mergeable_text(name).unwrap_or_else(|_| {
        // A plain string: nobody wrote in it yet, or an older version did.
        item.delete(name).expect("a map of an open document takes a delete");
        item.ensure_mergeable_text(name)
            .expect("a key with nothing at it takes a mergeable text")
    });
    text.update(now, UpdateOptions::default())
        .expect("a text of an open document takes an edit, however long that takes");
}

/// Told of every change to a document, whoever made it.
pub struct Feed {
    ticks: Arc<watch::Sender<u64>>,
    _subscription: loro::Subscription,
}

impl Feed {
    /// Counts each commit and each import of `doc`.
    pub fn new(doc: &LoroDoc) -> Feed {
        let ticks = Arc::new(watch::Sender::new(0));
        let counting = ticks.clone();
        let subscription = doc.subscribe_root(Arc::new(move |_| {
            counting.send_modify(|count| *count += 1);
        }));
        Feed {
            ticks,
            _subscription: subscription,
        }
    }

    /// `read` now, then again each time the document changed and it reads
    /// differently. A late subscriber is told how things stand, not the
    /// history.
    pub fn stream<T: Clone + PartialEq + Send + 'static>(&self, read: impl Fn() -> T + Send + 'static) -> architect::Subscription<T> {
        let mut last: Option<T> = None;
        Box::pin(WatchStream::new(self.ticks.subscribe()).filter_map(move |_| {
            let now = read();
            let fresh = last.as_ref() != Some(&now);
            if fresh {
                last = Some(now.clone());
            }
            std::future::ready(fresh.then_some(now))
        }))
    }
}

/// A value of a document read as JSON, for tests and tools that look inside.
pub fn deep(doc: &LoroDoc) -> Value {
    Value::from(doc.get_deep_value())
}

#[cfg(test)]
mod tests;
