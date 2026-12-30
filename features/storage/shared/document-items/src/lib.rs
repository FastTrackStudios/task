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
//!   next edit. The words a text begins with are one change, the same on
//!   every device that begins it with them, so an import run on two devices
//!   writes them once. Within a line words are merged as long as they were
//!   only added or only taken out; a line somebody rewrote is kept whole, so
//!   two people who each correct "10:00" get both times, never a mix of the
//!   two.
//! - **Mergeable maps.** An item is created with `ensure_mergeable_map`, so
//!   two devices that create the same id offline meet in one item instead of
//!   one hiding the other. One that starts as a copy both devices have (a
//!   meeting of a series, changed on its own) is begun as that copy
//!   ([`Items::begin`]), so only what each person changed competes.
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
use loro::{Container, ExportMode, LoroDoc, LoroMap, LoroText, LoroValue, UpdateOptions, ValueOrContainer};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// How a document commits what was written to it: it commits the document,
/// then tells wherever it is carried (Drive) to send the change and keep a
/// copy. Drive commits through its own call, so it can stamp the change.
pub type Commit = Arc<dyn Fn() + Send + Sync>;

/// How a document takes a change that was made beside it, as Loro bytes: it
/// imports them, and tells wherever it is carried to send them, as it would
/// an edit made here (an import alone is taken for news from elsewhere).
pub type Merge = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// A Loro document, and how to flush it. Cheap to clone: every clone is the
/// same document.
#[derive(Clone)]
pub struct Document {
    pub doc: LoroDoc,
    commit: Commit,
    merge: Merge,
}

impl Document {
    /// `doc`, committed by `commit` each time something was written to it.
    pub fn new(doc: LoroDoc, commit: Commit) -> Document {
        let taking = doc.clone();
        let merge: Merge = Arc::new(move |change| {
            taking.import(change).expect("a change this crate made is one, new here or not");
        });
        Document { doc, commit, merge }
    }

    /// The same document, carried somewhere that must be told of the changes
    /// made beside it.
    #[must_use]
    pub fn with_merge(self, merge: Merge) -> Document {
        Document { merge, ..self }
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
    together: &'static [&'static str],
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
            together: &[],
        }
    }

    /// The same items, with `texts` the fields people write longer words in:
    /// what two devices write in one of them at the same time is merged, not
    /// one kept and the other lost.
    #[must_use]
    pub fn with_texts(self, texts: &'static [&'static str]) -> Items {
        Items { texts, ..self }
    }

    /// The same items, with `together` the fields that mean something only
    /// with each other, the leading one first (a series' rule, and its start
    /// that the rule counts from): when the leading one of an item changes,
    /// all of them are written, so of two devices changing it one wins both.
    #[must_use]
    pub fn with_together(self, together: &'static [&'static str]) -> Items {
        Items { together, ..self }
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
        // Before anything else is written: taking a change ends the open one.
        self.begin_texts(&before, &after);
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

    /// Begin the item `id` as `agreed`, a copy of something every device has,
    /// unless there is or ever was such an item here. Devices that each begin
    /// it have made one change, older than any edit: what a person then
    /// writes in a field is kept over the copy another device began with.
    /// Returns whether it was begun; the first [`Items::write`] then goes from
    /// `agreed`.
    pub fn begin<T: Serialize>(&self, id: &str, agreed: &T) -> bool {
        let agreed = serde_json::to_value(agreed).expect("a contract value is JSON");
        let Value::Object(fields) = &agreed else { return false };
        let there = ensure_map(&self.document.doc.get_map(self.root), id);
        if !there.is_empty() {
            return false;
        }
        let copy = written_by(&[self.root, id, &agreed.to_string()]);
        let item = ensure_map(&copy.get_map(self.root), id);
        for (name, value) in fields.iter().filter(|(name, _)| !self.sets.contains(&name.as_str())) {
            item.insert(name, LoroValue::from(value.clone()))
                .expect("a map of a new document takes a value");
        }
        self.take(&copy);
        true
    }

    /// Begin the texts that `after` has and the document doesn't yet, each
    /// with a change that is the same on every device that begins it so. A
    /// plain string an older version wrote becomes the text's beginning.
    fn begin_texts(&self, before: &BTreeMap<String, Value>, after: &BTreeMap<String, Value>) {
        let root = self.document.doc.get_map(self.root);
        let mut begun: Option<LoroDoc> = None;
        for (id, item) in after.iter().filter(|(id, item)| before.get(*id) != Some(*item)) {
            for name in self.texts {
                let field = |of: Option<&Value>| of.and_then(|item| item.get(name)).cloned();
                let now = field(Some(item));
                let Some(Value::String(words)) = &now else { continue };
                if field(before.get(id)) == now {
                    continue;
                }
                let begins = match map_at(&root, id).and_then(|item| item.get(name)) {
                    Some(ValueOrContainer::Container(_)) => continue,
                    Some(ValueOrContainer::Value(LoroValue::String(held))) => held.to_string(),
                    _ => words.clone(),
                };
                if begins.is_empty() {
                    continue;
                }
                let alike = written_by(&[self.root, id, name, &begins]);
                ensure_map(&alike.get_map(self.root), id)
                    .ensure_mergeable_text(name)
                    .expect("a new map takes a text")
                    .insert(0, &begins)
                    .expect("an empty text takes words");
                begun
                    .get_or_insert_with(LoroDoc::new)
                    .import(&whole(&alike))
                    .expect("a change this crate made is one");
            }
        }
        if let Some(begun) = begun {
            self.take(&begun);
        }
    }

    /// Take what was written in `other` as written here.
    fn take(&self, other: &LoroDoc) {
        (self.document.merge)(&whole(other));
    }

    fn write_item(&self, root: &LoroMap, id: &str, was: Option<&serde_json::Map<String, Value>>, fields: &serde_json::Map<String, Value>) {
        let item = ensure_map(root, id);
        let written = |name: &str, value: &Value| {
            item.insert(name, LoroValue::from(value.clone()))
                .expect("a map of an open document takes a value");
        };
        let as_one = self.together.first().is_some_and(|leading| {
            let had = was.and_then(|was| was.get(*leading)).filter(|had| !had.is_null());
            had.is_some_and(|had| fields.get(*leading) != Some(had))
        });
        for (name, value) in fields {
            let was = was.and_then(|was| was.get(name));
            if as_one && self.together.contains(&name.as_str()) {
                // Out and in again, also when it stays as it was: writing the
                // same value again is no change to Loro, and wins nothing.
                item.delete(name).expect("a map of an open document takes a delete");
                written(name, value);
                continue;
            }
            if was == Some(value) {
                continue;
            }
            match value {
                _ if self.sets.contains(&name.as_str()) => write_set(&item, name, was, value),
                Value::String(words) if self.texts.contains(&name.as_str()) => {
                    write_text(&item, name, was.and_then(Value::as_str), words);
                }
                _ => written(name, value),
            }
        }
    }

    /// A feed of this document's changes.
    pub fn feed(&self) -> Feed {
        Feed::new(&self.document.doc)
    }
}

/// An empty document written by whoever `parts` make: the same writer on every
/// device and in every version, so the same words written in one are the same
/// change.
fn written_by(parts: &[&str]) -> LoroDoc {
    // FNV-1a.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in parts.iter().flat_map(|part| part.bytes().chain([0])) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let doc = LoroDoc::new();
    // The one number that is no peer is the largest.
    doc.set_peer_id(hash >> 1).expect("a new document takes any peer id");
    doc
}

/// Everything written in `doc`, as bytes another document takes.
fn whole(doc: &LoroDoc) -> Vec<u8> {
    doc.commit();
    doc.export(ExportMode::all_updates()).expect("a document exports its own history")
}

/// The map at `key`, if there is one.
fn map_at(parent: &LoroMap, key: &str) -> Option<LoroMap> {
    match parent.get(key)? {
        ValueOrContainer::Container(Container::Map(map)) => Some(map),
        _ => None,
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
    // An item added again after it was deleted still has the set it had.
    let held = || map_at(item, name).map_or_else(BTreeSet::new, |set| set.keys().map(|element| element.to_string()).collect());
    let was = was.map_or_else(held, |was| elements(Some(was)));
    let now = elements(Some(now));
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

/// Make the text at `name` say `now`, an edit of what it said when it was
/// `was`: what arrived meanwhile stays, and so does what another device
/// writes in it at the same time.
fn write_text(item: &LoroMap, name: &str, was: Option<&str>, now: &str) {
    let held = match item.get(name) {
        Some(ValueOrContainer::Value(LoroValue::String(held))) => Some(held.to_string()),
        _ => None,
    };
    let text = item.ensure_mergeable_text(name).unwrap_or_else(|_| {
        // A plain string, as an older version writes it.
        item.delete(name).expect("a map of an open document takes a delete");
        item.ensure_mergeable_text(name)
            .expect("a key with nothing at it takes a mergeable text")
    });
    let mut here = text.to_string();
    if let Some(held) = held.filter(|held| *held != here) {
        // An older version wrote the string over a text there was: that text
        // is back with what it said then, and the string is what counts.
        keep_only(&text, &here, &held);
        here = held;
    }
    match was.filter(|was| *was != here) {
        Some(was) => reworded(&text, &here, &merged(was, &here, now)),
        None => reworded(&text, &here, now),
    }
}

/// Bring `text` from `here` to `held`, which most often is its end or its
/// beginning: the rest is taken out and nothing put in, so that two devices
/// doing this at once don't have the words twice.
fn keep_only(text: &LoroText, here: &str, held: &str) {
    let long = |words: &str| words.chars().count();
    let done = if let Some(rest) = here.strip_suffix(held) {
        text.delete(0, long(rest))
    } else if let Some(rest) = here.strip_prefix(held) {
        text.delete(long(held), long(rest))
    } else {
        reworded(text, here, held);
        Ok(())
    };
    done.expect("the words to take out are in the text");
}

/// What `was` says once both edits of it are made: `one` and `other`.
fn merged(was: &str, one: &str, other: &str) -> String {
    let base = LoroDoc::new();
    base.get_text("text").insert(0, was).expect("an empty text takes words");
    base.commit();
    let edited = |words: &str| {
        let doc = base.fork();
        reworded(&doc.get_text("text"), was, words);
        doc
    };
    let (first, second) = (edited(one), edited(other));
    first.import(&whole(&second)).expect("both are edits of one document");
    first.get_text("text").to_string()
}

/// Bring `text` from `here` to `now`. Word by word when words were only added
/// or only taken out; else a line that changed is replaced as a whole, so
/// that two corrections of one line never mix letter by letter.
fn reworded(text: &LoroText, here: &str, now: &str) {
    let within = |part: &str, whole: &str| {
        let mut words = whole.split_whitespace();
        part.split_whitespace().all(|word| words.any(|other| other == word))
    };
    if within(here, now) || within(now, here) {
        text.update(now, UpdateOptions::default())
    } else {
        text.update_by_line(now, UpdateOptions::default())
    }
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
