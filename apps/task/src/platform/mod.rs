//! What differs between a desktop or a phone (native) and a page (web): where
//! the device keeps what it keeps, how it speaks HTTP, how it opens a link,
//! and how a person signs in at the issuer. Each target has one file with the
//! same names, so the rest of the app is the same.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;

#[cfg(target_os = "ios")]
mod ios;

use sign_in::Tokens;

/// How a browser sign-in ended.
#[derive(Debug)]
pub enum Browser {
    /// The person signed in: here are the tokens.
    Signed(Box<Tokens>),
    /// The page is on its way to the issuer and will come back to
    /// `/auth/callback`: nothing more to do until it does.
    Away,
}

/// This moment, in seconds since the epoch.
pub fn unix_seconds() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// 32 random bytes as hex (a PKCE verifier, a `state`), from the system's
/// randomness: two version-4 UUIDs.
pub fn random_hex() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}
