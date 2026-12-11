//! What a Drive node says about itself (`GET /orgs`), and its addresses.

use serde_json::Value;

/// The one client Task signs in as, on every platform: the issuer has its
/// redirects registered for `task` (the app's own scheme on a phone, a
/// loopback address on a desktop, `/app/auth/callback` of its page). A node's
/// `/orgs` names a client of its own (`drive`); that one is Drive's.
pub const CLIENT_ID: &str = "task";

/// The issuer, when the node does not say where it is.
pub const DEFAULT_ISSUER: &str = "https://auth.fasttrackstudio.app";

/// The owner's hosted Drive node: where a device with no Drive of its own
/// (an iPhone) syncs. Its sync socket is `wss://drive.fasttrackstudio.app/sync`.
pub const HOSTED_NODE: &str = "https://drive.fasttrackstudio.app";

/// How to reach the issuer, as the node says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    pub issuer: String,
    pub client_id: String,
}

impl Issuer {
    /// The issuer at `issuer`, as Task signs in to it.
    pub fn task(issuer: &str) -> Issuer {
        Issuer {
            issuer: issuer.to_string(),
            client_id: CLIENT_ID.to_string(),
        }
    }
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
    /// Where the node says to sign in, as the `task` client. `None`: it names
    /// no issuer (see [`NodeInfo::issuer_or_default`]).
    pub issuer: Option<Issuer>,
}

impl NodeInfo {
    /// Where to sign in: the node's issuer, else [`DEFAULT_ISSUER`].
    pub fn issuer_or_default(&self) -> Issuer {
        self.issuer.clone().unwrap_or_else(|| Issuer::task(DEFAULT_ISSUER))
    }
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
        // The node's `client_id` is Drive's own: Task is always `task`.
        issuer: text(&answer["auth"]["issuer"])
            .filter(|issuer| !issuer.is_empty())
            .map(|issuer| Issuer::task(&issuer)),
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

/// The node a device opens when none was chosen: `DRIVE_NODE` (`env`) if
/// set; else this computer's own (`local`) when it has a Drive agent
/// (`has_agent`); else the owner's [`HOSTED_NODE`]. An iPhone never has an
/// agent.
pub fn default_node(env: Option<&str>, has_agent: bool, local: &str) -> String {
    match env.map(str::trim).filter(|node| !node.is_empty()) {
        Some(node) => node.to_string(),
        None if has_agent => local.to_string(),
        None => HOSTED_NODE.to_string(),
    }
}
