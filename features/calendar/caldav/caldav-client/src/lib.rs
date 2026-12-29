//! Another calendar's CalDAV server, as Task's events. Does the job of
//! `caldav::Remote`: finds an account's calendars, pulls what changed (by
//! sync token, or by ctag and ETags when the server can't list changes),
//! and writes with `If-Match`, so a stale write is refused and never
//! silently wins. Only an assembly depends on it.
//!
//! - [`HttpRemote`] speaks CalDAV over any `caldav_wire::http::Transport`.
//! - [`ReqwestTransport`] is the real one (reqwest, rustls).
//! - [`sync_account`] is the sync itself: the rules of `caldav::sync`, in
//!   order, against a `Remote`, the `Events` and the `Accounts` records.
//!
//! The credentials are given to [`HttpRemote::new`] and live in it as the
//! `Authorization` header it sends: they are never part of a record, a
//! return value, or anything printed (`Debug` hides them). They go to the
//! server named in the account and to hosts that server's own home-set
//! names over HTTPS, never to a host a redirect points at.

mod driver;
mod remote;
mod transport;
mod url;

pub use driver::{AccountReport, Kept, SyncError, SyncOutcome, sync_account, sync_calendar};
pub use remote::HttpRemote;
pub use transport::ReqwestTransport;

#[cfg(test)]
mod tests;
