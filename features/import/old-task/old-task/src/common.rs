//! Reading that every kind of old record shares: who made it, when, and
//! under what id.

use people::Creator;
use serde_yaml::Mapping;
use time::{Instant, Zones};
use uuid::Uuid;

use crate::{clock::Clock, front, report::Note};

/// A record's id: the `id:` in the file when it is a UUID, otherwise the
/// version 5 UUID of its path, which is what old Task derived (and which
/// changes if the file moves, so a note says it happened).
pub(crate) fn uuid_id(map: &Mapping, path: &str) -> (String, Option<Note>) {
    match front::str_at(map, "id") {
        Some(text) => match Uuid::parse_str(&text) {
            Ok(id) => (id.to_string(), None),
            Err(_) => (from_path(path), Some(Note::IdNotAUuid)),
        },
        None => (from_path(path), Some(Note::IdFromPath)),
    }
}

fn from_path(path: &str) -> String {
    Uuid::new_v5(&Uuid::NAMESPACE_URL, path.as_bytes()).to_string()
}

/// When a record was made: the first of `keys` that holds a moment, then
/// the file's last change, then the start of 1970. The note says which
/// of the last two it was.
pub(crate) fn created<Z: Zones>(map: &Mapping, keys: &[&str], modified: Option<Instant>, clock: &Clock<'_, Z>) -> (Instant, Option<Note>) {
    if let Some(at) = keys
        .iter()
        .find_map(|key| front::str_at(map, key).and_then(|text| clock.instant(&text)))
    {
        return (at, None);
    }
    match modified {
        Some(at) => (at, Some(Note::CreatedFromLastChange)),
        None => (Instant(0), Some(Note::CreatedUnknown)),
    }
}

/// Who made a record, from its two keys. Written once, and only what the
/// file says: never guessed.
pub(crate) fn creator(map: &Mapping, key: &str, name: &str) -> Creator {
    Creator {
        key: front::str_at(map, key),
        name: front::str_at(map, name),
    }
}
