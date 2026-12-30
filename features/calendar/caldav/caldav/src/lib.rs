//! Syncing an outside calendar account over CalDAV, both ways.
//!
//! - [`Account`] and [`CalendarState`]: the small record kept for each
//!   account, in Task's documents through [`Accounts`] (a trait, so the
//!   documents worker plugs in the Loro one and tests use a map). It says
//!   where the account is and, per calendar, how far the sync has come
//!   (`ctag`, sync token, each resource's `href`, `etag` and what it said).
//!   It names its credential by a `secret_ref` and never holds one.
//!   Each synced event keeps its own identity in [`event::Outside`].
//! - [`Remote`]: what a server offers one account, in Task's events:
//!   discover calendars, pull what changed (by sync token, or by ctag and
//!   the ETags already known), fetch one, push with the version it expects
//!   (`If-Match`), remove. A stale write is [`RemoteError::PreconditionFailed`].
//!   `caldav-client` is the real one, `caldav-fake` an in-memory server that
//!   refuses stale ETags, `caldav-conformance` what both must do.
//! - [`sync`]: the rule for how the server's changes and Task's meet, as
//!   pure functions. **Two edits of different parts of an event both stay.
//!   Of one part changed on both sides the outside's stays, and what was
//!   dropped is written in the event's history. An event is removed from the
//!   server only when it is certain a person deleted it here.**
//! - [`Credentials`]: basic (user and app password) or an OAuth bearer
//!   token, handed to a client when it is made. Never stored, serialized or
//!   logged.
//!
//! Only the always-on peer talks to an outside account: two devices syncing
//! one Google calendar would each send the same change and fight over its
//! ETag.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod account;
mod merge;
mod remote;
pub mod sync;

pub use account::{Account, AccountError, AccountId, Accounts, AccountsRef, CalendarState, Credentials, Synced};
pub use remote::{Outgoing, Pulled, Remote, RemoteCalendar, RemoteError, Resource, Since, Stored};

#[cfg(test)]
mod tests;
