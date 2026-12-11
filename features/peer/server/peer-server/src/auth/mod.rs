//! Who may call the peer.
//!
//! Two kinds of sign-in, and nothing else:
//!
//! - **Basic, with an app password.** iOS Calendar, macOS Calendar and DAVx5
//!   send HTTP Basic; they can't send a bearer token. Each device is given its
//!   own password (`task-peer app-password add <name>`, shown once, kept as a
//!   hash), so one lost phone is signed out alone. The user name a person types
//!   doesn't matter; the password says which device.
//! - **Bearer, with the central auth issuer's access token**, for assistants
//!   (MCP) and the web version: checked here against the issuer's published
//!   keys ([`crate::keys`]), the way every Drive checks them. The person must be
//!   a member of the peer's org.
//!
//! Either way the answer is the owner's name: the one person this peer is for.

use std::sync::Arc;

use caldav::Credentials;
use issuer_token::{Refusal, verify};

use crate::{clock::Clock, files::SharedSecrets, keys::KeyCache};

/// Checks what a caller sent.
pub struct Authenticator {
    org: String,
    owner: String,
    issuer: String,
    secrets: Arc<SharedSecrets>,
    keys: Arc<KeyCache>,
    clock: Arc<dyn Clock>,
}

impl Authenticator {
    /// For the peer of `org`, whose owner is called `owner`, accepting tokens
    /// of `issuer`.
    pub fn new(
        org: &str,
        owner: &str,
        issuer: &str,
        secrets: Arc<SharedSecrets>,
        keys: Arc<KeyCache>,
        clock: Arc<dyn Clock>,
    ) -> Authenticator {
        Authenticator {
            org: org.to_string(),
            owner: owner.to_string(),
            issuer: issuer.trim_end_matches('/').to_string(),
            secrets,
            keys,
            clock,
        }
    }

    /// The owner's name when `credentials` are good, and `None` to turn the
    /// caller away.
    pub fn check(&self, credentials: &Credentials) -> Option<String> {
        match credentials {
            Credentials::Basic { password, .. } => self.secrets.current().app_password_owner(password).map(|_| self.owner.clone()),
            Credentials::Bearer { token } => {
                let now = u64::try_from(self.clock.now().0).unwrap_or(0);
                match verify(token, &self.keys.keys(), &self.issuer, now) {
                    Ok(principal) => principal.is_in(&self.org).then(|| self.owner.clone()),
                    Err(Refusal::UnknownKey { .. }) => {
                        self.keys.want_fresh();
                        None
                    }
                    Err(_) => None,
                }
            }
        }
    }

    /// [`Authenticator::check`] for an `Authorization` header's value.
    pub fn check_header(&self, header: Option<&str>) -> Option<String> {
        self.check(&credentials_of(header?)?)
    }
}

/// What an `Authorization` header holds.
pub fn credentials_of(header: &str) -> Option<Credentials> {
    let (scheme, rest) = header.split_once(' ')?;
    let rest = rest.trim();
    if scheme.eq_ignore_ascii_case("bearer") {
        return Some(Credentials::Bearer { token: rest.to_string() });
    }
    if scheme.eq_ignore_ascii_case("basic") {
        let decoded = String::from_utf8(decode_base64(rest)?).ok()?;
        let (user, password) = decoded.split_once(':')?;
        return Some(Credentials::Basic {
            user: user.to_string(),
            password: password.to_string(),
        });
    }
    None
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0_u32;
    let mut have = 0;
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push(u8::try_from((bits >> have) & 0xff).expect("masked to a byte"));
        }
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests;
