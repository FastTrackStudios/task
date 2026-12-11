//! The tokens a sign-in gives, and what the issuer's token answers mean.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Issuer;

/// An access token and what keeps it fresh. A secret: `Debug` leaves the
/// tokens out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub issuer: String,
    pub client_id: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// When the access token runs out, in seconds since the epoch.
    pub expires_at: i64,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("issuer", &self.issuer)
            .field("expires_at", &self.expires_at)
            .field("refresh", &self.refresh_token.is_some())
            .finish_non_exhaustive()
    }
}

/// Why a token request did not give tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenError {
    /// For the person.
    pub message: String,
    /// The issuer said the grant itself is spent or revoked: only a new
    /// sign-in helps. Anything else (an outage, a 5xx) is worth retrying.
    pub rejected_grant: bool,
}

impl TokenError {
    /// The issuer could not be reached, or sent something unusable.
    pub fn unavailable(message: &str) -> TokenError {
        TokenError {
            message: message.to_string(),
            rejected_grant: false,
        }
    }

    /// The issuer answered `status` with `body`, and it was not tokens.
    pub fn response(status: u16, body: &Value) -> TokenError {
        let error = body["error"].as_str();
        let description = body["error_description"].as_str().or(error).unwrap_or("");
        TokenError {
            message: format!("the issuer refused ({status}): {description}"),
            rejected_grant: matches!(status, 400 | 401) && error == Some("invalid_grant"),
        }
    }
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TokenError {}

/// The issuer's answer at `/oauth2/token`, as tokens issued at `now`.
/// `old_refresh` is the refresh token a refresh was made with: an answer
/// that does not rotate keeps it.
///
/// # Errors
///
/// [`TokenError`]: a refusal, or an answer with no access token.
pub fn refreshed(issuer: &Issuer, status: u16, body: &Value, now: i64, old_refresh: Option<&str>) -> Result<Tokens, TokenError> {
    if status != 200 {
        return Err(TokenError::response(status, body));
    }
    let access = body["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| TokenError::unavailable("the issuer sent no access token"))?;
    let lifetime = body["expires_in"].as_f64().filter(|seconds| *seconds > 0.0).unwrap_or(3600.0);
    Ok(Tokens {
        issuer: issuer.issuer.clone(),
        client_id: issuer.client_id.clone(),
        access_token: access.to_string(),
        refresh_token: body["refresh_token"]
            .as_str()
            .filter(|token| !token.is_empty())
            .or(old_refresh)
            .map(str::to_string),
        expires_at: now.saturating_add(lifetime as i64),
    })
}

/// What a refresh came to: the name for [`Tokens::next`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refreshed {
    /// Good for at least the margin: use it as it is.
    Fresh,
    /// Ask the issuer with this refresh token.
    Ask(String),
    /// Past its time and nothing to refresh with: sign in again.
    SignedOut,
    /// No refresh token, but the access token has not run out yet: use it.
    UntilItRunsOut,
}

impl Tokens {
    /// Whether, at `now`, these are good for another `margin` seconds, or
    /// what to do about it.
    pub fn next(&self, now: i64, margin: i64) -> Refreshed {
        if self.expires_at - now > margin {
            return Refreshed::Fresh;
        }
        match &self.refresh_token {
            Some(refresh) => Refreshed::Ask(refresh.clone()),
            None if self.expires_at > now => Refreshed::UntilItRunsOut,
            None => Refreshed::SignedOut,
        }
    }
}
