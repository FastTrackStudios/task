use std::{collections::BTreeMap, io, path::Path};

use super::*;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

#[test]
fn nothing_at_all_is_a_peer_for_the_personal_org_on_localhost() {
    let config = Config::parse("", &env(&[])).expect("defaults");
    assert_eq!(config.org, "personal");
    assert_eq!(config.owner, "me");
    assert_eq!(config.bind.to_string(), "127.0.0.1:8780");
    assert_eq!(config.zone, "UTC");
    assert_eq!(config.issuer, "https://auth.fasttrackstudio.app");
    assert_eq!(config.credentials_file, Path::new("/var/lib/task-peer/credentials.toml"));
    assert_eq!(config.sync.every_seconds, 300);
    assert_eq!(config.reminders, Reminders::default());
    assert_eq!(config.web.dir, None);
    assert_eq!(config.drive.node, None);
}

const FILE: &str = r#"
org = "codywright"
owner = "cody"
bind = "0.0.0.0:9000"
data_dir = "/srv/task"
zone = "America/Chicago"
issuer = "https://auth.example.test/"
credentials_file = "/etc/task-peer/credentials.toml"

[drive]
node = "ws://127.0.0.1:8096/sync"
token_file = "/etc/task-peer/drive-token"

[sync]
every_seconds = 120

[reminders]
event_lead_minutes = 5
timer_limit_hours = 10

[web]
dir = "/srv/task/web"
"#;

#[test]
fn the_file_sets_everything() {
    let config = Config::parse(FILE, &env(&[])).expect("settings");
    assert_eq!(config.org, "codywright");
    assert_eq!(config.owner, "cody");
    assert_eq!(config.bind.port(), 9000);
    assert_eq!(config.data_dir, Path::new("/srv/task"));
    assert_eq!(config.zone, "America/Chicago");
    assert_eq!(config.issuer, "https://auth.example.test", "no trailing slash");
    assert_eq!(config.credentials_file, Path::new("/etc/task-peer/credentials.toml"));
    assert_eq!(config.drive.node.as_deref(), Some("ws://127.0.0.1:8096/sync"));
    assert_eq!(config.drive.token_file.as_deref(), Some(Path::new("/etc/task-peer/drive-token")));
    assert_eq!(config.sync.every_seconds, 120);
    assert_eq!(config.reminders.event_lead_minutes, 5);
    assert_eq!(config.reminders.event_grace_minutes, 15, "what the file doesn't say is the default");
    assert_eq!(config.reminders.timer_limit_hours, 10);
    assert_eq!(config.web.dir.as_deref(), Some(Path::new("/srv/task/web")));
    assert_eq!(config.issuer_keys_file(), Path::new("/srv/task/issuer-keys.json"));
    assert_eq!(config.documents_dir(), Path::new("/srv/task/documents"));
}

#[test]
fn the_credentials_file_sits_in_the_data_folder_unless_told_otherwise() {
    let config = Config::parse("data_dir = \"/srv/task\"", &env(&[])).expect("settings");
    assert_eq!(config.credentials_file, Path::new("/srv/task/credentials.toml"));
}

#[test]
fn the_environment_wins_over_the_file() {
    let config = Config::parse(
        FILE,
        &env(&[
            ("TASK_PEER_ORG", "band"),
            ("TASK_PEER_BIND", "127.0.0.1:1234"),
            ("TASK_PEER_DRIVE_NODE", "ws://10.0.0.2:8096/sync"),
            ("TASK_PEER_WEB_DIR", "/elsewhere"),
            ("TASK_PEER_SYNC_SECONDS", "60"),
            ("TASK_PEER_CREDENTIALS_FILE", "/run/secrets/task"),
            ("UNRELATED", "x"),
        ]),
    )
    .expect("settings");
    assert_eq!(config.org, "band");
    assert_eq!(config.bind.port(), 1234);
    assert_eq!(config.drive.node.as_deref(), Some("ws://10.0.0.2:8096/sync"));
    assert_eq!(config.web.dir.as_deref(), Some(Path::new("/elsewhere")));
    assert_eq!(config.sync.every_seconds, 60);
    assert_eq!(config.credentials_file, Path::new("/run/secrets/task"));
    assert_eq!(config.owner, "cody", "what the environment doesn't say stays");
}

#[test]
fn a_value_that_means_nothing_is_refused_by_name() {
    let refused = |file: &str, pairs: &[(&str, &str)]| Config::parse(file, &env(pairs)).expect_err("refused");
    assert!(matches!(refused("bind = \"nowhere\"", &[]), ConfigError::Bad { name: "bind", .. }));
    assert!(matches!(
        refused("", &[("TASK_PEER_SYNC_SECONDS", "soon")]),
        ConfigError::Bad {
            name: "sync.every_seconds",
            ..
        }
    ));
    assert!(matches!(
        refused("[sync]\nevery_seconds = 0", &[]),
        ConfigError::Bad {
            name: "sync.every_seconds",
            ..
        }
    ));
    assert!(matches!(
        refused("[reminders]\ntimer_limit_hours = 0", &[]),
        ConfigError::Bad {
            name: "reminders.timer_limit_hours",
            ..
        }
    ));
    assert!(matches!(refused("org = \"my org\"", &[]), ConfigError::Bad { name: "org", .. }));
    assert!(matches!(refused("org = \"a/b\"", &[]), ConfigError::Bad { name: "org", .. }));
    assert!(
        matches!(refused("tpyo = 1", &[]), ConfigError::Toml(_)),
        "a misspelled setting is not ignored"
    );
    assert!(
        matches!(refused("[drive]\ntoken = \"x\"", &[]), ConfigError::Toml(_)),
        "the file holds no token"
    );
}

#[test]
fn the_drive_token_is_the_environments_else_the_files_first_line_else_none() {
    let none = Config::parse("", &env(&[])).expect("settings");
    assert_eq!(none.drive_token(|_| unreachable!("no file is named")), Ok(None));

    let from_file = Config::parse(FILE, &env(&[])).expect("settings");
    let read = |path: &Path| {
        assert_eq!(path, Path::new("/etc/task-peer/drive-token"));
        Ok("  tok-from-file \nsecond line\n".to_string())
    };
    assert_eq!(from_file.drive_token(read), Ok(Some("tok-from-file".into())));
    assert_eq!(from_file.drive_token(|_| Ok("\n".into())), Ok(None), "an empty file is no token");
    assert!(matches!(
        from_file.drive_token(|_| Err(io::Error::new(io::ErrorKind::NotFound, "gone"))),
        Err(ConfigError::TokenFile { .. })
    ));

    let from_env = Config::parse(FILE, &env(&[("TASK_PEER_DRIVE_TOKEN", "tok-from-env\n")])).expect("settings");
    assert_eq!(
        from_env.drive_token(|_| unreachable!("the environment is enough")),
        Ok(Some("tok-from-env".into()))
    );
}

#[test]
fn the_token_is_not_printed() {
    let config = Config::parse("", &env(&[("TASK_PEER_DRIVE_TOKEN", "tok-secret-1")])).expect("settings");
    assert!(!format!("{config:?}").contains("tok-secret-1"));
}
