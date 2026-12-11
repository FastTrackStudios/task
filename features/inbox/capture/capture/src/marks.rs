//! The marks in a capture's words: `#tag` and `@context`, read without
//! changing the words.

use alloc::{string::String, vec::Vec};

use people::Person;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A mark, without its sigil.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mark", content = "name", rename_all = "snake_case")]
pub enum Mark {
    Tag(String),
    /// `@something`: where or with whom. A person's handle is one too: see
    /// [`Mark::names`].
    Context(String),
}

impl Mark {
    /// Whether this mark is `person` named by handle or first name.
    pub fn names(&self, person: &Person) -> bool {
        let Mark::Context(name) = self else { return false };
        let person_name = person.name();
        let first = person_name.split_whitespace().next().unwrap_or(person_name);
        name.eq_ignore_ascii_case(first) || name.eq_ignore_ascii_case(&person_name.replace(' ', ""))
    }
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '/')
}

/// The marks in `words`, in the order written. A mark starts at a sigil that
/// begins a word, so an email (`a@b.com`) or a url fragment (`x#y`) is not
/// one, and a bare number (`#12`) is an issue number, not a tag.
pub fn marks(words: &str) -> Vec<Mark> {
    let mut out = Vec::new();
    let mut previous: Option<char> = None;
    for (at, character) in words.char_indices() {
        let begins_a_word = previous.is_none_or(|before| !is_word(before) && before != '.');
        previous = Some(character);
        if !(character == '#' || character == '@') || !begins_a_word {
            continue;
        }
        let rest = &words[at + character.len_utf8()..];
        let name: String = rest.chars().take_while(|c| is_word(*c)).collect();
        let name = name.trim_end_matches(['-', '/']);
        if name.is_empty() {
            continue;
        }
        let bare_number = name.chars().all(|c| c.is_ascii_digit());
        if character == '#' {
            if !bare_number {
                out.push(Mark::Tag(name.into()));
            }
        } else {
            out.push(Mark::Context(name.into()));
        }
    }
    out
}
