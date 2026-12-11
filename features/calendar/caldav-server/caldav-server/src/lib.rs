//! Task's events over CalDAV, for iPhone and Mac Calendar and DAVx5. Does
//! no contract's job: it is a front end to `event::Events`, the way the CLI
//! is, and only an assembly depends on it.
//!
//! - [`TaskStore`] is the calendar: Task's events as resources with ETags,
//!   a log of changes for `sync-collection`, and writes that go through
//!   `Events::execute` like every other edit.
//! - [`router`] is the HTTP side: an axum `Router` over the store, asking an
//!   auth-check closure who is calling before anything else.
//!
//! What is answered (by `caldav_wire::serve`, which the test server of
//! `caldav-fake` shares): `OPTIONS`; `PROPFIND` for discovery and listings;
//! the `sync-collection`, `calendar-multiget` and `calendar-query` reports;
//! `GET`, `HEAD`, `PUT` and `DELETE` with `If-Match` and `If-None-Match`;
//! and `/.well-known/caldav`. What is not: scheduling (invitations, the
//! inbox and outbox, free-busy), access control, making or renaming
//! calendars from the phone, locks, and `VTODO`.

mod http;
mod store;

pub use http::{Config, router};
pub use store::{DEVICE, SLUG, Shown, TaskStore};
