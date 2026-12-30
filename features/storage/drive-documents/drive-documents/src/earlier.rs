//! Earlier copies on this device, brought over to the ones in use.
//!
//! What changed in them and is not here ([`DriveDocuments::compare`]), and
//! adding it ([`DriveDocuments::take_in`]). They are read and never written:
//! whatever goes wrong half way, they are still there, and the next try adds
//! what is missing. Merging is the documents' own, so adding twice changes
//! nothing.

use std::{collections::BTreeSet, time::Duration};

use drive_client::{Owner, kept};
use drive_proto::{org_of, unqualify};
use loro::{ExportMode, ID, LoroDoc, LoroValue, VersionVector};

use crate::DriveDocuments;

/// How long this device and the node have to answer before giving up.
const PATIENCE: Duration = Duration::from_secs(30);
/// How often to look.
const LOOK_MS: u32 = 100;

/// What earlier copies hold that the ones in use don't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Difference {
    /// How many items (a to-do, a capture, a timer entry) adding them would
    /// add or change.
    pub items: usize,
    /// When the last of it was written, in seconds since the epoch, if the
    /// copies say.
    pub last: Option<i64>,
    /// Some change is in both: they are copies of one server's documents.
    pub related: bool,
}

/// Everybody with copies on this device.
pub async fn owners_here() -> Vec<Owner> {
    kept::owners().await
}

/// Which of them to bring over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The documents of the org in use.
    ThisOrg,
    /// Every org's.
    Every,
}

/// Some of an app's documents, by what their names start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    /// Each holds collections of items.
    Collections(&'a str),
    /// Each is one item itself.
    Single(&'a str),
}

impl Named<'_> {
    fn is(&self, name: &str) -> bool {
        let (Named::Collections(start) | Named::Single(start)) = self;
        name.starts_with(start)
    }
}

impl DriveDocuments {
    /// What `from` (the one set from before copies were kept per owner, if
    /// `None`) has in this org's documents that is not here, once the node
    /// has said what it has. Only documents
    /// `names` names are looked at.
    ///
    /// # Errors
    ///
    /// When that can't be said now: no answer from the node, or nothing found
    /// but a copy that can't be read.
    pub async fn compare(&self, from: Option<&Owner>, names: &[Named<'_>]) -> Result<Difference, String> {
        let mut difference = Difference::default();
        let mut unread = None;
        for (id, kind) in self.earlier(from, names, Which::ThisOrg).await? {
            let old = match kept::read(from, &id).await {
                Ok(Some(old)) => old,
                Ok(None) => continue,
                Err(why) => {
                    unread = Some(why);
                    continue;
                }
            };
            let here = self.shared.drive.open(&id);
            let ready = || self.shared.drive.is_restored(&id) && self.shared.drive.is_synced(&id);
            if !eventually(ready).await {
                return Err("the node has not answered yet".into());
            }
            let (items, last) = missing(&old, &here)?;
            difference.related |= related(&old, &here);
            difference.items += if matches!(kind, Named::Single(_)) { items.min(1) } else { items };
            difference.last = difference.last.max(last);
        }
        match unread {
            Some(why) if difference.items == 0 => Err(why),
            _ => Ok(difference),
        }
    }

    /// Add what `from` has to the documents here, and send it as edits made
    /// here. Done when it is in this device's own copies.
    ///
    /// # Errors
    ///
    /// When some of it is not: everything else is, and it can be tried again.
    pub async fn take_in(&self, from: Option<&Owner>, names: &[Named<'_>], which: Which) -> Result<(), String> {
        let mut failed = Ok(());
        for (id, _) in self.earlier(from, names, which).await? {
            if let Err(why) = self.take_in_one(from, &id).await {
                failed = Err(why);
            }
        }
        failed
    }

    async fn take_in_one(&self, from: Option<&Owner>, id: &str) -> Result<(), String> {
        let Some(old) = kept::read(from, id).await? else { return Ok(()) };
        let wanted = old.oplog_vv();
        if wanted.is_empty() {
            return Ok(());
        }
        let Some(owner) = &self.shared.owner else {
            return Err("these documents have no owner".into());
        };
        if org_of(id) != Some(self.org()) {
            return kept::add(owner, id, &export(&old, &VersionVector::default())?).await;
        }
        // Opened by name, so whoever follows the names hears of it.
        let here = document_items::DocumentSource::open(self, unqualify(self.org(), id)).doc;
        let drive = &self.shared.drive;
        if !eventually(|| drive.is_restored(id)).await {
            return Err("this device's own copy could not be read".into());
        }
        if !here.oplog_vv().includes_vv(&wanted) {
            drive.import_local(id, &export(&old, &here.oplog_vv())?);
        }
        drive.save_now();
        // Written down, not only in memory: read back.
        for _ in 0..tries() {
            let saved = kept::read(Some(owner), id).await?.unwrap_or_default();
            if saved.oplog_vv().includes_vv(&wanted) {
                return Ok(());
            }
            drive_client::sleep(LOOK_MS).await;
            drive.save_now();
        }
        Err("this device could not keep the copy".into())
    }

    /// The ids of the documents `from` has, and how each was named.
    async fn earlier<'n>(&self, from: Option<&Owner>, names: &[Named<'n>], which: Which) -> Result<Vec<(String, Named<'n>)>, String> {
        let ids = kept::ids(from).await?;
        Ok(ids
            .into_iter()
            .filter_map(|id| {
                let org = org_of(&id)?;
                let kind = *names.iter().find(|kind| kind.is(unqualify(org, &id)))?;
                (which == Which::Every || org == self.org()).then_some((id, kind))
            })
            .collect())
    }
}

fn tries() -> u128 {
    PATIENCE.as_millis() / u128::from(LOOK_MS)
}

async fn eventually(ready: impl Fn() -> bool) -> bool {
    for _ in 0..tries() {
        if ready() {
            return true;
        }
        drive_client::sleep(LOOK_MS).await;
    }
    ready()
}

fn export(doc: &LoroDoc, lacking: &VersionVector) -> Result<Vec<u8>, String> {
    doc.export(ExportMode::updates(lacking)).map_err(|why| why.to_string())
}

/// Whether the two hold a change in common.
fn related(old: &LoroDoc, here: &LoroDoc) -> bool {
    let has = here.oplog_vv();
    old.oplog_vv()
        .iter()
        .any(|(peer, end)| *end > 0 && has.get(peer).is_some_and(|here| *here > 0))
}

/// How many items adding `old` to `here` would add or change, and when the
/// last change `here` lacks was made.
pub(crate) fn missing(old: &LoroDoc, here: &LoroDoc) -> Result<(usize, Option<i64>), String> {
    let has = here.oplog_vv();
    if has.includes_vv(&old.oplog_vv()) {
        return Ok((0, None));
    }
    let both = LoroDoc::new();
    let add = |bytes: Vec<u8>| both.import(&bytes).map(|_| ()).map_err(|why| why.to_string());
    add(export(here, &VersionVector::default())?)?;
    let before = both.get_deep_value();
    add(export(old, &has)?)?;
    Ok((changed_items(&before, &both.get_deep_value()), last_written(old, &has)))
}

/// Every entry of every collection that is different. A collection is a map
/// at the document's root; anything else there counts as one.
fn changed_items(before: &LoroValue, after: &LoroValue) -> usize {
    let nothing = LoroValue::Map(Default::default());
    each_different(before, after)
        .into_iter()
        .map(|root| {
            let (was, is) = (entry(before, &root).unwrap_or(&nothing), entry(after, &root).unwrap_or(&nothing));
            match (was, is) {
                (LoroValue::Map(_), LoroValue::Map(_)) => each_different(was, is).len(),
                _ => 1,
            }
        })
        .sum()
}

fn entry<'a>(map: &'a LoroValue, key: &str) -> Option<&'a LoroValue> {
    match map {
        LoroValue::Map(map) => map.get(key),
        _ => None,
    }
}

/// The keys whose values are not the same in both maps.
fn each_different(before: &LoroValue, after: &LoroValue) -> Vec<String> {
    let keys = |value: &LoroValue| match value {
        LoroValue::Map(map) => map.keys().cloned().collect::<BTreeSet<String>>(),
        _ => BTreeSet::new(),
    };
    keys(before)
        .union(&keys(after))
        .filter(|key| entry(before, key) != entry(after, key))
        .cloned()
        .collect()
}

/// When the last change that `has` lacks was made, if any of them says.
fn last_written(old: &LoroDoc, has: &VersionVector) -> Option<i64> {
    let mut last = None;
    for (peer, end) in old.oplog_vv().iter() {
        let mut counter = has.get(peer).copied().unwrap_or(0);
        while counter < *end {
            let Some(change) = old.get_change(ID::new(*peer, counter)) else {
                break;
            };
            last = last.max(Some(change.timestamp).filter(|at| *at > 0));
            counter = change.id.counter + i32::try_from(change.len).unwrap_or(i32::MAX - change.id.counter);
        }
    }
    last
}
