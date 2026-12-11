//! One sign-in's secrets, the issuer's page, and what comes back to the
//! callback.

use sha2::{Digest, Sha256};

use crate::Issuer;

/// What Task asks the issuer for: who and which orgs (`openid email
/// profile`), and a refresh token so the sign-in outlives one access token.
pub const SCOPE: &str = "openid email profile offline_access";

/// One sign-in's secrets: the PKCE verifier, and the `state` the issuer
/// must hand back.
#[derive(Clone, PartialEq, Eq)]
pub struct Attempt {
    pub verifier: String,
    pub state: String,
}

impl std::fmt::Debug for Attempt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Attempt(..)")
    }
}

impl Attempt {
    /// A new attempt from two draws of `random` (each 32 random bytes, hex).
    /// `None` without randomness: a guessable verifier is no PKCE.
    pub fn new(mut random: impl FnMut() -> String) -> Option<Attempt> {
        let (verifier, state) = (random(), random());
        (verifier.len() >= 43 && state.len() >= 16).then_some(Attempt { verifier, state })
    }

    /// The S256 challenge the issuer is shown (RFC 7636 section 4.2).
    pub fn challenge(&self) -> String {
        base64_url(&Sha256::digest(self.verifier.as_bytes()))
    }
}

/// The issuer's page that signs in and comes back to `redirect_uri`.
pub fn authorize_url(issuer: &Issuer, redirect_uri: &str, attempt: &Attempt) -> String {
    format!(
        "{}/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
        issuer.issuer.trim_end_matches('/'),
        encode_component(&issuer.client_id),
        encode_component(redirect_uri),
        encode_component(SCOPE),
        encode_component(&attempt.challenge()),
        encode_component(&attempt.state)
    )
}

/// The token request that trades a code for tokens (a form body).
pub fn code_body(code: &str, redirect_uri: &str, issuer: &Issuer, attempt: &Attempt) -> String {
    format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        encode_component(code),
        encode_component(redirect_uri),
        encode_component(&issuer.client_id),
        encode_component(&attempt.verifier)
    )
}

/// The token request that trades a refresh token for a new access token.
pub fn refresh_body(refresh_token: &str, issuer: &Issuer) -> String {
    format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        encode_component(refresh_token),
        encode_component(&issuer.client_id)
    )
}

/// Why the issuer's answer at the callback is not a code to trade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackError {
    /// Nothing here started a sign-in.
    NotStarted,
    /// A `state` other than the one this sign-in sent: another attempt's,
    /// or someone else's.
    StateMismatch,
    /// The person declined.
    Denied,
    /// The issuer answered with another `error`.
    Failed(String),
    /// Neither a code nor an error.
    NoCode,
}

impl std::fmt::Display for CallbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallbackError::NotStarted => f.write_str("this app did not start that sign-in"),
            CallbackError::StateMismatch => f.write_str("the sign-in does not match the one this app started"),
            CallbackError::Denied => f.write_str("the sign-in was declined"),
            CallbackError::Failed(why) => write!(f, "the sign-in was not completed ({why})"),
            CallbackError::NoCode => f.write_str("the issuer sent no code"),
        }
    }
}

impl std::error::Error for CallbackError {}

/// The `state` the issuer sent back in `search` (`?code=…&state=…`), so a
/// page can find which of its attempts this answer is for.
pub fn callback_state(search: &str) -> Option<String> {
    query_param(search, "state").filter(|state| !state.is_empty())
}

/// The code in the issuer's answer at the callback (`search`, its query),
/// checked against the `state` this sign-in sent (`None`: none started). The
/// state is checked first, so an answer that is not this sign-in's, even a
/// refusal, never ends it.
///
/// # Errors
///
/// [`CallbackError`]: why the answer is not a code to trade.
pub fn parse_callback(search: &str, expected_state: Option<&str>) -> Result<String, CallbackError> {
    let param = |name| query_param(search, name);
    let expected = expected_state.ok_or(CallbackError::NotStarted)?;
    if param("state").as_deref() != Some(expected) {
        return Err(CallbackError::StateMismatch);
    }
    match param("error") {
        Some(error) if error == "access_denied" => return Err(CallbackError::Denied),
        Some(error) => return Err(CallbackError::Failed(error)),
        None => {}
    }
    param("code").filter(|code| !code.is_empty()).ok_or(CallbackError::NoCode)
}

/// `encodeURIComponent`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )`
/// percent-encoded as UTF-8.
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `decodeURIComponent`, leaving a malformed escape as it is.
fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len()
            && let Some(byte) = text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
        at += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// A query parameter of `search` (`?a=1&b=2`), decoded.
fn query_param(search: &str, name: &str) -> Option<String> {
    search.trim_start_matches('?').split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| decode_component(value))
    })
}

fn base64_url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let triple = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(triple[0]) << 16) | (u32::from(triple[1]) << 8) | u32::from(triple[2]);
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

#[cfg(test)]
pub(crate) fn base64_url_for_tests(bytes: &[u8]) -> String {
    base64_url(bytes)
}
