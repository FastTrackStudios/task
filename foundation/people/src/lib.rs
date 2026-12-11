//! The people on a to-do and the person who made one.
//!
//! - [`Person`]: someone a to-do is waiting on, or a project is for: a Drive
//!   contact ([`ContactKey`], the `doc:<id>` / `content:<hash>` key Drive
//!   gives anything it holds) with the name as it was when it was linked, or
//!   just a name. Task holds no contact card: it links, and Drive has the
//!   phone number.
//! - [`Creator`]: who made a capture or a to-do, written once. An assistant's
//!   capture shows as its own because its creator says so.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a person or a contact key was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PeopleError {
    #[error("a person needs a name")]
    NoName,
    #[error("\"{0}\" is not a Drive key (like doc:abc123 or content:9f2c)")]
    NotAKey(String),
}

/// The key Drive knows a thing by: `doc:<id>` for a page or document,
/// `content:<hash>` for a file's content. Anything `kind:rest`, with no
/// spaces and something after the colon.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct ContactKey(String);

impl ContactKey {
    pub fn parse(text: &str) -> Result<ContactKey, PeopleError> {
        let text = text.trim();
        let valid = text.split_once(':').is_some_and(|(kind, rest)| {
            !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !rest.is_empty()
        }) && !text.contains(char::is_whitespace);
        if valid {
            Ok(ContactKey(text.to_string()))
        } else {
            Err(PeopleError::NotAKey(text.to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ContactKey {
    type Error = PeopleError;

    fn try_from(text: String) -> Result<ContactKey, PeopleError> {
        ContactKey::parse(&text)
    }
}

impl From<ContactKey> for String {
    fn from(key: ContactKey) -> String {
        key.0
    }
}

impl fmt::Display for ContactKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A person: always a name, and a Drive contact when there is one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Person {
    name: String,
    #[serde(default)]
    contact: Option<ContactKey>,
}

impl Person {
    /// Just a name ("Sam", "the landlord").
    pub fn named(name: &str) -> Result<Person, PeopleError> {
        let name = name.trim();
        if name.is_empty() {
            Err(PeopleError::NoName)
        } else {
            Ok(Person {
                name: name.to_string(),
                contact: None,
            })
        }
    }

    /// A Drive contact, with the name it had when it was linked.
    pub fn contact(key: ContactKey, name: &str) -> Result<Person, PeopleError> {
        Ok(Person {
            contact: Some(key),
            ..Person::named(name)?
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn contact_key(&self) -> Option<&ContactKey> {
        self.contact.as_ref()
    }

    /// The same person: the same contact, or (with no contact) the same name
    /// ignoring case. How a report groups what was waited on.
    pub fn is_same_as(&self, other: &Person) -> bool {
        match (&self.contact, &other.contact) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.name.eq_ignore_ascii_case(&other.name),
            _ => false,
        }
    }
}

/// Who made a thing, written once and never changed by an edit, a stale
/// copy, an upsert or a merge. Both halves empty: nobody said.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Creator {
    /// A stable reference (`user:<id>`, `bot:<id>`), stamped by whoever
    /// writes the record, never taken from what the person typed.
    #[serde(default)]
    pub key: Option<String>,
    /// The name shown.
    #[serde(default)]
    pub name: Option<String>,
}

impl Creator {
    pub fn nobody() -> Creator {
        Creator::default()
    }

    pub fn new(key: &str, name: &str) -> Creator {
        Creator {
            key: Some(key.to_string()),
            name: Some(name.to_string()),
        }
    }

    pub fn is_nobody(&self) -> bool {
        self.key.is_none() && self.name.is_none()
    }

    /// What the creator is once `later` wants to replace it: this, unless
    /// nobody was written yet. The write-once rule, in one place.
    pub fn written_once(&self, later: &Creator) -> Creator {
        if self.is_nobody() { later.clone() } else { self.clone() }
    }

    /// What two devices' copies of a creator become when they meet: the
    /// one that says something beats nobody, and two that disagree settle
    /// on the same one whichever copy is `self` (the smaller key, then name),
    /// so a merge converges.
    pub fn merged_with(&self, other: &Creator) -> Creator {
        match (self.is_nobody(), other.is_nobody()) {
            (true, _) => other.clone(),
            (_, true) => self.clone(),
            _ => {
                let mine = (&self.key, &self.name);
                let theirs = (&other.key, &other.name);
                if mine <= theirs { self.clone() } else { other.clone() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_key_is_drives_key_for_a_thing() {
        assert_eq!(ContactKey::parse("doc:abc123").unwrap().as_str(), "doc:abc123");
        assert!(ContactKey::parse("content:9f2c").is_ok());
        for bad in ["", "abc", "doc:", ":x", "doc: abc", "Doc:abc"] {
            assert!(ContactKey::parse(bad).is_err(), "{bad}");
        }
        assert!(
            serde_json::from_str::<ContactKey>("\"not a key\"").is_err(),
            "a bad key never loads"
        );
    }

    #[test]
    fn a_person_is_a_name_and_perhaps_a_contact() {
        let sam = Person::named(" Sam ").unwrap();
        assert_eq!((sam.name(), sam.contact_key()), ("Sam", None));
        let linked = Person::contact(ContactKey::parse("doc:p1").unwrap(), "Samuel").unwrap();
        assert_eq!(linked.contact_key().map(ContactKey::as_str), Some("doc:p1"));
        assert_eq!(Person::named("  "), Err(PeopleError::NoName));
        assert!(!sam.is_same_as(&linked), "a name and a contact are not assumed the same person");
        assert!(sam.is_same_as(&Person::named("sam").unwrap()));
        assert!(
            linked.is_same_as(&Person::contact(ContactKey::parse("doc:p1").unwrap(), "Sam").unwrap()),
            "a contact is the same whatever it was called"
        );
        let json = serde_json::to_string(&linked).unwrap();
        assert_eq!(serde_json::from_str::<Person>(&json).unwrap(), linked);
    }

    #[test]
    fn a_creator_is_written_once() {
        let mine = Creator::new("user:1", "Cody");
        let assistant = Creator::new("bot:7", "Hermes");
        assert_eq!(mine.written_once(&assistant), mine, "a later write does not take the credit");
        assert_eq!(Creator::nobody().written_once(&assistant), assistant, "the first one to say does");
        assert!(Creator::nobody().is_nobody());
    }
}
