//! The peer's settings.

use std::{
    collections::BTreeMap,
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use serde::Deserialize;

/// Where the TOML file's settings are overridden by the environment.
const PREFIX: &str = "TASK_PEER_";

/// Why the settings can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("the settings file isn't valid: {0}")]
    Toml(String),
    #[error("{name} is {value:?}, which is not {wanted}")]
    Bad {
        name: &'static str,
        value: String,
        wanted: &'static str,
    },
    #[error("the Drive token couldn't be read from {path}: {why}")]
    TokenFile { path: PathBuf, why: String },
}

/// How the peer reaches Drive.
#[derive(Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drive {
    /// The node's websocket (`ws://127.0.0.1:8096/sync`); none is this
    /// computer's own node (`DRIVE_NODE`).
    #[serde(default)]
    pub node: Option<String>,
    /// A file holding the access token (one line), when the node asks for one.
    #[serde(default)]
    pub token_file: Option<PathBuf>,
    /// The token itself, from the environment (`TASK_PEER_DRIVE_TOKEN`): never
    /// from the file, which holds no secret.
    #[serde(skip)]
    pub token: Option<String>,
}

impl fmt::Debug for Drive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Drive")
            .field("node", &self.node)
            .field("token_file", &self.token_file)
            .field("token", &self.token.as_ref().map(|_| "****"))
            .finish()
    }
}

/// Outside calendars are synced this often.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sync {
    #[serde(default = "default_sync_seconds")]
    pub every_seconds: u64,
}

impl Default for Sync {
    fn default() -> Sync {
        Sync {
            every_seconds: default_sync_seconds(),
        }
    }
}

fn default_sync_seconds() -> u64 {
    300
}

/// The clock that raises reminders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reminders {
    /// How often it looks.
    #[serde(default = "default_check_seconds")]
    pub check_every_seconds: u64,
    /// An event is raised this many minutes before it starts.
    #[serde(default = "default_lead_minutes")]
    pub event_lead_minutes: i64,
    /// ... and up to this many minutes after, for a peer that was down.
    #[serde(default = "default_grace_minutes")]
    pub event_grace_minutes: i64,
    /// A timer running this many hours is raised.
    #[serde(default = "default_timer_hours")]
    pub timer_limit_hours: i64,
}

impl Default for Reminders {
    fn default() -> Reminders {
        Reminders {
            check_every_seconds: default_check_seconds(),
            event_lead_minutes: default_lead_minutes(),
            event_grace_minutes: default_grace_minutes(),
            timer_limit_hours: default_timer_hours(),
        }
    }
}

fn default_check_seconds() -> u64 {
    30
}
fn default_lead_minutes() -> i64 {
    10
}
fn default_grace_minutes() -> i64 {
    15
}
fn default_timer_hours() -> i64 {
    8
}

/// The web build, when there is one to serve.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Web {
    /// The folder the web build was put in (it has an `index.html`). Without
    /// one the peer serves no web version.
    #[serde(default)]
    pub dir: Option<PathBuf>,
}

/// What is read from the file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    org: Option<String>,
    owner: Option<String>,
    bind: Option<String>,
    data_dir: Option<PathBuf>,
    zone: Option<String>,
    issuer: Option<String>,
    credentials_file: Option<PathBuf>,
    #[serde(default)]
    drive: Drive,
    #[serde(default)]
    sync: Sync,
    #[serde(default)]
    reminders: Reminders,
    #[serde(default)]
    web: Web,
}

/// The peer's settings, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The org whose documents it holds (`<org>/task:event`).
    pub org: String,
    /// The name phones' calendar apps see their calendars under.
    pub owner: String,
    /// Where it listens.
    pub bind: SocketAddr,
    /// Where it keeps what is its own: copies of the documents, the issuer's
    /// keys.
    pub data_dir: PathBuf,
    /// The owner's time zone (`Europe/London`): which day it is, what a time
    /// with no zone means.
    pub zone: String,
    /// The central auth issuer's address, whose published keys check the
    /// tokens (`https://auth.fasttrackstudio.app`).
    pub issuer: String,
    /// Where the secrets file is.
    pub credentials_file: PathBuf,
    pub drive: Drive,
    pub sync: Sync,
    pub reminders: Reminders,
    pub web: Web,
}

impl Config {
    /// The settings in `file` (TOML text; may be empty), with the variables of
    /// `env` laid over them.
    ///
    /// | Variable | Setting |
    /// |---|---|
    /// | `TASK_PEER_ORG`, `_OWNER`, `_BIND`, `_DATA_DIR`, `_ZONE`, `_ISSUER` | the same name in the file |
    /// | `TASK_PEER_CREDENTIALS_FILE` | `credentials_file` |
    /// | `TASK_PEER_DRIVE_NODE`, `_DRIVE_TOKEN_FILE`, `_DRIVE_TOKEN` | `drive.node`, `drive.token_file`, and the token itself |
    /// | `TASK_PEER_WEB_DIR` | `web.dir` |
    /// | `TASK_PEER_SYNC_SECONDS` | `sync.every_seconds` |
    ///
    /// # Errors
    ///
    /// [`ConfigError`] for a file that isn't settings or a value that doesn't
    /// mean anything (an address that isn't one, a zero interval).
    pub fn parse(file: &str, env: &BTreeMap<String, String>) -> Result<Config, ConfigError> {
        let raw: Raw = toml::from_str(file).map_err(|why| ConfigError::Toml(why.to_string()))?;
        let var = |name: &str| env.get(&format!("{PREFIX}{name}")).filter(|value| !value.is_empty()).cloned();
        let text = |name: &str, from_file: Option<String>, default: &str| var(name).or(from_file).unwrap_or_else(|| default.to_string());
        let path = |name: &str, from_file: Option<PathBuf>| var(name).map(PathBuf::from).or(from_file);

        let org = text("ORG", raw.org, "personal");
        let owner = text("OWNER", raw.owner, "me");
        let zone = text("ZONE", raw.zone, "UTC");
        let issuer = text("ISSUER", raw.issuer, "https://auth.fasttrackstudio.app")
            .trim_end_matches('/')
            .to_string();
        let bind = text("BIND", raw.bind, "127.0.0.1:8780");
        let bind: SocketAddr = bind.parse().map_err(|_| ConfigError::Bad {
            name: "bind",
            value: bind,
            wanted: "an address like 127.0.0.1:8780",
        })?;
        let is_name = |value: &str| !value.is_empty() && !value.contains(char::is_whitespace);
        for (name, value, fine) in [
            ("org", &org, is_name(&org) && !org.contains('/')),
            ("owner", &owner, is_name(&owner) && !owner.contains('/')),
            ("zone", &zone, is_name(&zone)),
        ] {
            if !fine {
                return Err(ConfigError::Bad {
                    name,
                    value: value.clone(),
                    wanted: "a name with no spaces",
                });
            }
        }
        let data_dir = path("DATA_DIR", raw.data_dir).unwrap_or_else(|| PathBuf::from("/var/lib/task-peer"));
        let credentials_file = path("CREDENTIALS_FILE", raw.credentials_file).unwrap_or_else(|| data_dir.join("credentials.toml"));

        let mut drive = raw.drive;
        drive.node = var("DRIVE_NODE").or(drive.node);
        drive.token_file = path("DRIVE_TOKEN_FILE", drive.token_file);
        drive.token = var("DRIVE_TOKEN");

        let mut sync = raw.sync;
        if let Some(seconds) = var("SYNC_SECONDS") {
            sync.every_seconds = seconds.parse().map_err(|_| ConfigError::Bad {
                name: "sync.every_seconds",
                value: seconds,
                wanted: "a number of seconds",
            })?;
        }
        let reminders = raw.reminders;
        let web = Web {
            dir: path("WEB_DIR", raw.web.dir),
        };
        for (name, value) in [
            ("sync.every_seconds", i64::try_from(sync.every_seconds).unwrap_or(0)),
            (
                "reminders.check_every_seconds",
                i64::try_from(reminders.check_every_seconds).unwrap_or(0),
            ),
            ("reminders.event_lead_minutes", reminders.event_lead_minutes + 1),
            ("reminders.event_grace_minutes", reminders.event_grace_minutes + 1),
            ("reminders.timer_limit_hours", reminders.timer_limit_hours),
        ] {
            if value <= 0 {
                return Err(ConfigError::Bad {
                    name,
                    value: value.to_string(),
                    wanted: "a positive number",
                });
            }
        }
        Ok(Config {
            org,
            owner,
            bind,
            data_dir,
            zone,
            issuer,
            credentials_file,
            drive,
            sync,
            reminders,
            web,
        })
    }

    /// The access token for Drive's node: the environment's, else the first
    /// line of the token file, else none. `read` reads a file (so this stays
    /// pure).
    ///
    /// # Errors
    ///
    /// [`ConfigError::TokenFile`] when the named file can't be read.
    pub fn drive_token(&self, read: impl FnOnce(&Path) -> std::io::Result<String>) -> Result<Option<String>, ConfigError> {
        if let Some(token) = &self.drive.token {
            return Ok(Some(token.trim().to_string()));
        }
        let Some(path) = &self.drive.token_file else {
            return Ok(None);
        };
        let text = read(path).map_err(|why| ConfigError::TokenFile {
            path: path.clone(),
            why: why.to_string(),
        })?;
        Ok(text
            .lines()
            .next()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty()))
    }

    /// Where the issuer's published keys are kept between runs.
    pub fn issuer_keys_file(&self) -> PathBuf {
        self.data_dir.join("issuer-keys.json")
    }

    /// Where this device's copies of the documents are kept.
    pub fn documents_dir(&self) -> PathBuf {
        self.data_dir.join("documents")
    }
}

#[cfg(test)]
mod tests;
