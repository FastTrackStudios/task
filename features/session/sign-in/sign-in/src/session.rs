//! What an app keeps between runs about being signed in, and which org it
//! opens.

use serde::{Deserialize, Serialize};

use crate::{AccountId, NodeInfo, Tokens};

/// Where this app is signed in, as it keeps it on the device. A secret
/// (it holds the tokens): `Debug` leaves them out.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Session {
    /// The Drive node's address (`https://drive.example`). Empty: this
    /// computer's own node, which needs no sign-in.
    #[serde(default)]
    pub node: String,
    /// The org whose documents are opened (`<org>/task:capture`).
    #[serde(default)]
    pub org: String,
    /// Who the node says we are.
    #[serde(default)]
    pub who: Option<String>,
    #[serde(default)]
    pub tokens: Option<Tokens>,
    /// Whose documents are open: the account the tokens are for. It stays
    /// when the issuer ends a sign-in, so its copies stay open offline.
    #[serde(default)]
    pub account: Option<AccountId>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("node", &self.node)
            .field("org", &self.org)
            .field("who", &self.who)
            .field("signed_in", &self.tokens.is_some())
            .finish()
    }
}

impl Session {
    /// The org used when none was ever chosen and none can be asked for: a
    /// device's own folder of documents, which syncs once it is signed in.
    pub const PERSONAL: &'static str = "personal";

    /// The org to open: the chosen one, else the personal one.
    pub fn org_or_personal(&self) -> &str {
        if self.org.is_empty() { Session::PERSONAL } else { &self.org }
    }

    /// Signed in at a node: it has a token to present.
    pub fn is_signed_in(&self) -> bool {
        self.tokens.is_some()
    }

    /// The issuer ended the sign-in: the person goes on working with their
    /// copies here, and signs in again to sync them.
    pub fn ended(&self) -> Session {
        Session {
            tokens: None,
            ..self.clone()
        }
    }

    /// Signed out: the node and the org stay (the next sign-in starts from
    /// them), the person and the tokens go.
    pub fn signed_out(&self) -> Session {
        Session {
            who: None,
            tokens: None,
            account: None,
            ..self.clone()
        }
    }
}

/// Which org opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// This one.
    Org(String),
    /// The person is in none: nothing can be opened at this node.
    None,
}

/// The org to open after the node said which ones the person is in: the one
/// already chosen if they are still in it, else the node's default, else
/// the first.
pub fn pick_org(chosen: &str, info: &NodeInfo) -> Pick {
    let in_it = |slug: &str| !slug.is_empty() && info.orgs.iter().any(|org| org == slug);
    if in_it(chosen) {
        return Pick::Org(chosen.to_string());
    }
    if in_it(&info.default) {
        return Pick::Org(info.default.clone());
    }
    info.orgs.first().map_or(Pick::None, |first| Pick::Org(first.clone()))
}
