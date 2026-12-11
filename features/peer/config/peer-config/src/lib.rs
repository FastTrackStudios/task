//! What the always-on Task peer is told, and what it keeps secret.
//!
//! - [`Config`]: its settings, from a TOML file and `TASK_PEER_*` environment
//!   variables (the environment wins): the org, where Drive's node is, where
//!   to find the node's token, where the central auth issuer is, the address
//!   to listen on, the data folder, how often to sync and to look at the
//!   clock. Nothing secret is in the file: the node's token is named by a
//!   path (or given in the environment), never written in it.
//! - [`Secrets`]: the one file the peer reads at start that holds secrets,
//!   mode 0600: the credentials of each outside calendar account (named by
//!   the `secret_ref` of the account record, which is all the synced document
//!   holds) and the **app passwords** phones' calendar apps sign in with
//!   (iOS Calendar sends HTTP Basic, never a bearer token). An app password
//!   is shown once when it is made and kept only as a hash.
//!
//! - [`Command`]: what the `task-peer` program is asked to do (`serve`, `caldav
//!   add`, `app-password add`, …), read from its arguments.
//!
//! All are pure: text and a map of variables in, values out. Reading a file,
//! checking its mode and writing it are the peer's.

mod command;
mod config;
mod secrets;

pub use command::{Command, Invocation, USAGE, Usage, parse};
pub use config::{Config, ConfigError, Drive, Reminders, Sync, Web};
pub use secrets::{AppPassword, Secret, Secrets, SecretsError, generate_password};
