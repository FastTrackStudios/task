//! What a Drive node says about itself (`GET /orgs`), and its addresses.

use serde_json::Value;

/// How to reach the issuer, as the node says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    pub issuer: String,
    pub client_id: String,
}

/// A node's answer at `/orgs`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeInfo {
    /// Whether the token sent (or this computer's own standing) is let in.
    pub signed_in: bool,
    /// Who the node says it is.
    pub who: Option<String>,
    /// The orgs this person is in, by slug.
    pub orgs: Vec<String>,
    /// The one the node opens by default (empty: none).
    pub default: String,
    /// Where to sign in. `None`: the node has no issuer, nothing to sign in to.
    pub issuer: Option<Issuer>,
}

/// Read a node's `/orgs` answer. Anything missing reads as nothing.
pub fn node_info(answer: &Value) -> NodeInfo {
    let text = |value: &Value| value.as_str().map(str::to_string);
    NodeInfo {
        signed_in: answer["signed_in"].as_bool().unwrap_or(false),
        who: text(&answer["who"]).filter(|who| !who.is_empty()),
        orgs: answer["orgs"]
            .as_array()
            .map(|orgs| orgs.iter().filter_map(text).collect())
            .unwrap_or_default(),
        default: text(&answer["default"]).unwrap_or_default(),
        issuer: match (text(&answer["auth"]["issuer"]), text(&answer["auth"]["client_id"])) {
            (Some(issuer), Some(client_id)) if !issuer.is_empty() => Some(Issuer { issuer, client_id }),
            _ => None,
        },
    }
}

/// Where a node's `/orgs` is, from the node's address (`https://host`, with
/// or without a path to its API).
pub fn orgs_url(node: &str) -> String {
    format!("{}/orgs", http_base(node))
}

/// Where a node's sync socket is: `https://host` is `wss://host/sync`,
/// `http://127.0.0.1:8096` is `ws://127.0.0.1:8096/sync`; an address that
/// already is a socket is kept.
pub fn sync_url(node: &str) -> String {
    let base = node.trim().trim_end_matches('/');
    let base = base.strip_suffix("/sync").unwrap_or(base);
    let socket = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if base.starts_with("ws://") || base.starts_with("wss://") {
        base.to_string()
    } else {
        format!("wss://{base}")
    };
    format!("{socket}/sync")
}

/// The node's address as HTTP, with no trailing `/` and no `/sync`.
fn http_base(node: &str) -> String {
    let base = node.trim().trim_end_matches('/');
    let base = base.strip_suffix("/sync").unwrap_or(base);
    if let Some(rest) = base.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = base.strip_prefix("ws://") {
        format!("http://{rest}")
    } else if base.starts_with("http://") || base.starts_with("https://") {
        base.to_string()
    } else {
        format!("https://{base}")
    }
}
