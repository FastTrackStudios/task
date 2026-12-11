//! CalDAV on the wire, for both ends of it.
//!
//! - [`xml`]: the XML WebDAV speaks, read into a tree of namespaced elements.
//! - [`dav`]: what a `PROPFIND` and a `REPORT` ask, and the multistatus that
//!   answers them, as values: a server writes them, a client reads them.
//! - [`http`]: a request, a response and a [`http::Transport`], so a client
//!   works the same over a real connection, a server in the same process
//!   or a recording.
//! - [`serve`]: a server's handler over a [`serve::Store`]: discovery,
//!   `PROPFIND`, the three reports, `GET`, `PUT` and `DELETE` with ETags.
//!   The Task peer and the fake server used in tests both answer through it,
//!   so a client that works against the fake works against the peer.
//!
//! No sockets and no clock here: a request in, a response out.

pub mod dav;
pub mod http;
pub mod serve;
pub mod xml;
