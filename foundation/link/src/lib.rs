//! A link from a to-do or an event to something else.
//!
//! Task **links instead of holding**: a to-do about a chart has a link to the
//! chart, and opening it opens Studio or Keyflow. A link is a target (a Drive
//! key, a path on the node, or an app's deep link), what to call it, and how it
//! relates (`for`, `venue`, `chart`), so a note, a reference or a page is
//! never copied into Task.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a link was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("a link needs a target")]
    NoTarget,
    #[error("\"{0}\" is not a relation (lower case words joined by dashes)")]
    BadRelation(String),
}

/// One link.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    /// What it points at: `doc:<id>`, `content:<hash>`, a Drive path
    /// (`drive:Studio/Charts/Know Me.kf`), an app's deep link
    /// (`/studio/set/main_2026-11-29`), or a web address. Opaque to Task.
    target: String,
    /// How it is shown; the target when empty.
    #[serde(default)]
    label: String,
    /// How it relates to what holds it (`for`, `venue`, `chart`); empty: just linked.
    #[serde(default)]
    relation: String,
}

impl Link {
    pub fn new(target: &str, label: &str, relation: &str) -> Result<Link, LinkError> {
        let target = target.trim();
        if target.is_empty() {
            return Err(LinkError::NoTarget);
        }
        let relation = relation.trim();
        let word = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if !relation.is_empty() && !relation.split(['-', '_']).all(word) {
            return Err(LinkError::BadRelation(relation.to_string()));
        }
        Ok(Link {
            target: target.to_string(),
            label: label.trim().to_string(),
            relation: relation.to_string(),
        })
    }

    /// A link with only a target.
    pub fn to(target: &str) -> Result<Link, LinkError> {
        Link::new(target, "", "")
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn relation(&self) -> &str {
        &self.relation
    }

    /// What to show: the label, or the target.
    pub fn shown(&self) -> &str {
        if self.label.is_empty() { &self.target } else { &self.label }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_points_at_something_and_says_how_it_relates() {
        let chart = Link::new("doc:chart1", "Know Me chart", "chart").unwrap();
        assert_eq!(
            (chart.target(), chart.shown(), chart.relation()),
            ("doc:chart1", "Know Me chart", "chart")
        );
        assert_eq!(Link::to("content:9f").unwrap().shown(), "content:9f");
        assert_eq!(Link::to("  "), Err(LinkError::NoTarget));
        assert_eq!(
            Link::new("doc:x", "", "Bad Relation"),
            Err(LinkError::BadRelation("Bad Relation".into()))
        );
        assert!(Link::new("doc:x", "", "rehearsal-for").is_ok());
    }

    #[test]
    fn a_link_round_trips() {
        let link = Link::new("drive:Studio/a.kf", "A", "for").unwrap();
        let json = serde_json::to_string(&link).unwrap();
        assert_eq!(serde_json::from_str::<Link>(&json).unwrap(), link);
    }
}
