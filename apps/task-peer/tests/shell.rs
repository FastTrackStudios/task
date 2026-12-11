//! The program, run as a person runs it: nothing but its own files and
//! standard output. (Anything that needs Drive is the assembly's tests.)

use std::{path::Path, process::Command};

fn peer(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_task-peer"))
        .args(args)
        .env_remove("TASK_PEER_CONFIG")
        .env("OTEL_SDK_DISABLED", "true")
        .env("TASK_PEER_CREDENTIALS_FILE", dir.join("credentials.toml"))
        .env("TASK_PEER_DATA_DIR", dir)
        .output()
        .expect("the program runs")
}

#[test]
fn an_app_password_is_printed_once_and_listed_by_name_only() {
    let dir = tempfile::tempdir().expect("a folder");
    let made = peer(dir.path(), &["app-password", "add", "iphone"]);
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let said = String::from_utf8_lossy(&made.stdout).into_owned();
    let password = said
        .lines()
        .find(|line| line.starts_with("    "))
        .expect("the password is shown")
        .trim()
        .to_string();

    let listed = peer(dir.path(), &["app-password", "list"]);
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert_eq!(listed, "iphone\n");
    assert!(!listed.contains(&password));
    assert!(
        !std::fs::read_to_string(dir.path().join("credentials.toml"))
            .expect("kept")
            .contains(&password)
    );
}

#[test]
fn a_command_that_is_not_one_prints_the_usage_and_exits_2() {
    let dir = tempfile::tempdir().expect("a folder");
    let said = peer(dir.path(), &["bake"]);
    assert_eq!(said.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&said.stderr).contains("usage: task-peer"));
}

#[test]
fn a_settings_file_that_is_not_settings_is_refused_by_name() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "bind = \"nowhere\"\n").expect("written");
    let said = peer(dir.path(), &["--config", file.to_str().expect("utf-8"), "app-password", "list"]);
    assert!(!said.status.success());
    assert!(
        String::from_utf8_lossy(&said.stderr).contains("bind"),
        "{}",
        String::from_utf8_lossy(&said.stderr)
    );
}
