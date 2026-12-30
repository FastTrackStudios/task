//! Signing in to a Drive node, as Drive's own apps do (`docs/auth.md`).
//!
//! A node says whether it needs a sign-in and where the issuer is (`GET
//! /orgs`: `signed_in`, `orgs`, `default`, `auth: {issuer, client_id}`). The
//! app signs in at that issuer with OIDC authorization code and PKCE (S256),
//! as the client `task` on every platform (the node's own client is Drive's), in the system's browser: back on
//! a loopback port of its own natively (RFC 8252), back on `/auth/callback`
//! of its page on the web. The access token goes to the node in the sync
//! handshake, and is refreshed with the refresh token before it runs out.
//!
//! This crate is the part that is only rules: what is asked of the issuer,
//! how its answers are read, what a session keeps, which org opens. Sending
//! the requests, opening the browser and keeping the file are the app's, so
//! everything here is tested with plain values and no network.
//!
//! **Tokens are secrets.** [`Tokens`] and [`Session`] print as `Debug`
//! without them, and nothing here logs one.
#![forbid(unsafe_code)]

mod attempt;
mod copies;
mod node;
mod session;
mod tokens;
mod web;

pub use attempt::{Attempt, CallbackError, authorize_url, callback_state, code_body, encode_component, parse_callback, refresh_body};
pub use copies::{AccountId, Origin, Place, Register, Whose};
pub use node::{CLIENT_ID, DEFAULT_ISSUER, HOSTED_NODE, Issuer, NodeInfo, default_node, node_info, orgs_url, sync_url};
pub use session::{Pick, Session, pick_org};
pub use tokens::{Refreshed, TokenError, Tokens, refreshed};
pub use web::{APP, CALLBACK, WebConfig, api_base, callback_url, on_origin, parse_config};

#[cfg(test)]
mod tests;
