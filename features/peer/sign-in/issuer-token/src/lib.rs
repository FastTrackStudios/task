//! Checking an access token from the central auth issuer, here, with the
//! keys the issuer publishes, the way every Drive does (Drive's
//! `docs/auth.md`, "Checked here"): no call to the issuer per request, and
//! it works offline for as long as the token and the kept keys are good.
//!
//! The issuer signs access tokens with Ed25519 (`EdDSA`) and lists the public
//! keys in its JWKS. [`verify`] is a pure function of the token, the keys, the
//! issuer's address and the time:
//!
//! - a device statement (`typ: device-statement+jwt`) and `alg: none` are
//!   refused outright;
//! - **the algorithm comes from the key, never the header**: a token naming a
//!   listed Ed25519 `kid` with any `alg` but `EdDSA` (HS256 keyed with the
//!   public key, say) is refused;
//! - then the signature, `iss` equal to the issuer, `aud` (or one of them)
//!   `architect-auth`, `token_use` `access`, `sub` set, and `exp`, `nbf` and
//!   `iat` good with 60 seconds of clock skew;
//! - the answer is who it is and which orgs they are in (`orgs`), the flat
//!   claim first-party tokens carry. A token with none is refused: a peer for
//!   one org lets in a member of that org.
//!
//! Getting the keys (fetching the JWKS, keeping it on disk) is the caller's:
//! [`Keys::from_jwks`] reads the document the issuer publishes, and
//! [`Refusal::UnknownKey`] tells the caller to fetch it again.

mod base64;

use std::collections::BTreeMap;

use ring::signature::{ED25519, UnparsedPublicKey};
use serde_json::Value;

/// The audience of every access token the issuer mints.
pub const AUDIENCE: &str = "architect-auth";

/// Clock skew allowed on `exp`, `nbf` and `iat`, in seconds.
pub const SKEW: u64 = 60;

/// The `typ` of the issuer's device statements: never an access token.
const DEVICE_STATEMENT: &str = "device-statement+jwt";

/// The issuer's Ed25519 public keys, by `kid`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys {
    keys: BTreeMap<String, [u8; 32]>,
}

/// A JWKS that isn't one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeysError {
    #[error("the JWKS is not JSON: {0}")]
    NotJson(String),
    #[error("the JWKS has no keys list")]
    NoKeys,
}

impl Keys {
    /// The Ed25519 signing keys of a JWKS document. Keys of any other kind
    /// are left out (public parts only are ever in a JWKS).
    ///
    /// # Errors
    ///
    /// [`KeysError`] when it isn't a JWKS.
    pub fn from_jwks(text: &str) -> Result<Keys, KeysError> {
        let set: Value = serde_json::from_str(text).map_err(|why| KeysError::NotJson(why.to_string()))?;
        let list = set["keys"].as_array().ok_or(KeysError::NoKeys)?;
        Ok(Keys {
            keys: list.iter().filter_map(ed25519).collect(),
        })
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn has(&self, kid: &str) -> bool {
        self.keys.contains_key(kid)
    }
}

/// An Ed25519 signing key from a JWK, or `None` for any other kind.
fn ed25519(key: &Value) -> Option<(String, [u8; 32])> {
    let is = |field: &str, want: &str| key[field].as_str() == Some(want);
    let absent_or = |field: &str, want: &str| key[field].is_null() || is(field, want);
    if !(is("kty", "OKP") && is("crv", "Ed25519") && absent_or("alg", "EdDSA") && absent_or("use", "sig")) {
        return None;
    }
    let kid = key["kid"].as_str().filter(|kid| !kid.is_empty())?;
    let bytes = base64::decode_url(key["x"].as_str()?)?;
    Some((kid.to_string(), bytes.try_into().ok()?))
}

/// How long a JWKS is good for, from its `Cache-Control` header's `max-age`.
pub fn max_age(cache_control: &str) -> Option<u64> {
    cache_control
        .split(',')
        .find_map(|directive| directive.trim().strip_prefix("max-age=")?.trim().parse().ok())
}

/// Who a good token is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// The email, else the name, else the subject.
    pub who: String,
    /// The slugs of the orgs they are in.
    pub orgs: Vec<String>,
}

impl Principal {
    pub fn is_in(&self, org: &str) -> bool {
        self.orgs.iter().any(|slug| slug == org)
    }
}

/// Why a token was not taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("not a JWT")]
    NotAToken,
    #[error("a device statement is not an access token")]
    DeviceStatement,
    #[error("an unsigned token")]
    Unsigned,
    #[error("no published key {kid:?}: fetch the keys again")]
    UnknownKey { kid: String },
    #[error("{alg} under an Ed25519 key")]
    WrongAlgorithm { alg: String },
    #[error("the signature does not verify")]
    BadSignature,
    #[error("the claims can't be read")]
    BadClaims,
    #[error("another issuer")]
    WrongIssuer,
    #[error("another audience")]
    WrongAudience,
    #[error("not an access token")]
    NotAnAccessToken,
    #[error("no subject")]
    NoSubject,
    #[error("expired")]
    Expired,
    #[error("not valid yet")]
    NotYet,
    #[error("the token carries no orgs")]
    NoOrgs,
}

/// Check `token` against `keys`: issued by `issuer` (its address, no trailing
/// slash), good at `now` (Unix seconds).
///
/// # Errors
///
/// [`Refusal`] saying why the token is not to be taken.
pub fn verify(token: &str, keys: &Keys, issuer: &str, now: u64) -> Result<Principal, Refusal> {
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(Refusal::NotAToken);
    };
    let head: Value = base64::decode_url(header)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(Value::is_object)
        .ok_or(Refusal::NotAToken)?;
    if head["typ"].as_str().is_some_and(|typ| typ.eq_ignore_ascii_case(DEVICE_STATEMENT)) {
        return Err(Refusal::DeviceStatement);
    }
    let alg = head["alg"].as_str().ok_or(Refusal::Unsigned)?;
    if alg.eq_ignore_ascii_case("none") {
        return Err(Refusal::Unsigned);
    }
    let kid = head["kid"].as_str().unwrap_or_default();
    let key = keys.keys.get(kid);
    if alg != "EdDSA" {
        // Whatever the header says, a listed key is Ed25519's.
        return Err(if key.is_some() {
            Refusal::WrongAlgorithm { alg: alg.to_string() }
        } else {
            Refusal::UnknownKey { kid: kid.to_string() }
        });
    }
    let key = key.ok_or_else(|| Refusal::UnknownKey { kid: kid.to_string() })?;
    let signature = base64::decode_url(signature).unwrap_or_default();
    UnparsedPublicKey::new(&ED25519, key)
        .verify(format!("{header}.{payload}").as_bytes(), &signature)
        .map_err(|_| Refusal::BadSignature)?;
    let claims: Value = base64::decode_url(payload)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(Refusal::BadClaims)?;
    vouched(&claims, issuer, now)
}

/// Who a signed token's claims vouch for.
fn vouched(claims: &Value, issuer: &str, now: u64) -> Result<Principal, Refusal> {
    if claims["iss"].as_str().map(|iss| iss.trim_end_matches('/')) != Some(issuer.trim_end_matches('/')) {
        return Err(Refusal::WrongIssuer);
    }
    let audience = match &claims["aud"] {
        Value::String(aud) => aud == AUDIENCE,
        Value::Array(auds) => auds.iter().any(|aud| aud == AUDIENCE),
        _ => false,
    };
    if !audience {
        return Err(Refusal::WrongAudience);
    }
    if claims["token_use"] != "access" {
        return Err(Refusal::NotAnAccessToken);
    }
    let subject = claims["sub"].as_str().filter(|sub| !sub.is_empty()).ok_or(Refusal::NoSubject)?;
    let exp = claims["exp"].as_u64().ok_or(Refusal::BadClaims)?;
    let iat = claims["iat"].as_u64().ok_or(Refusal::BadClaims)?;
    if now > exp.saturating_add(SKEW) {
        return Err(Refusal::Expired);
    }
    let nbf = claims["nbf"].as_u64().unwrap_or(0);
    if iat > now.saturating_add(SKEW) || nbf > now.saturating_add(SKEW) {
        return Err(Refusal::NotYet);
    }
    let orgs: Vec<String> = claims["orgs"]
        .as_array()
        .map(|orgs| {
            orgs.iter()
                .filter_map(|org| org["slug"].as_str().or_else(|| org["id"].as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if orgs.is_empty() {
        return Err(Refusal::NoOrgs);
    }
    let who = ["email", "name"]
        .iter()
        .find_map(|field| claims[*field].as_str().filter(|text| !text.is_empty()))
        .unwrap_or(subject)
        .to_string();
    Ok(Principal { who, orgs })
}

#[cfg(test)]
mod tests;
