//! What the always-on Task peer adds to the Task every device runs: the part
//! that needs something awake. Only an assembly depends on it (the peer's).
//!
//! - [`router`]: the HTTP routes. `/dav` and `/.well-known/caldav` answer
//!   CalDAV for phones' calendar apps (`caldav-server`), `/mcp` is the same
//!   actions as `task mcp` over streamable HTTP, `/health` says it is up, and
//!   the web build, if there is one, is every other path. Who may call the
//!   first two is [`auth`]'s.
//! - [`auth`]: Basic with a device's **app password** (what iOS Calendar and
//!   DAVx5 send; kept as a hash in the peer's secrets file), or Bearer with
//!   the central auth issuer's access token, checked here against the
//!   issuer's published keys ([`keys`]) the way Drive checks them, and only
//!   for a member of the peer's org.
//! - [`sync`]: a round of syncing every outside calendar account, and the
//!   loop that runs one on a schedule. One peer talks to each account.
//! - [`clock`]: the reminder clock. Each tick it writes what came due into the
//!   documents (a "later" capture's day, an event or a placed to-do about to
//!   start, a timer left running) and takes back what is no longer so, and
//!   nothing outside Task is told.
//! - [`admin`]: what `task-peer caldav …` and `task-peer app-password …` do: keep
//!   an account's record in the synced document and its credential in the
//!   secrets file, make a device's app password and show it once.
//! - [`files`]: the secrets file (mode 0600, never printed) and the peer's
//!   other small files.
//!
//! Nothing here reads a clock, a network or a disk on its own: each is given
//! (a [`clock::Clock`], a [`keys::Fetch`], a path), so every test runs in
//! memory.

pub mod admin;
pub mod auth;
pub mod clock;
pub mod files;
pub mod keys;
pub mod router;
pub mod sync;
