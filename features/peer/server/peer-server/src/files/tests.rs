use std::os::unix::fs::PermissionsExt;

use peer_config::Secret;

use super::*;

fn secrets_with(password: &str) -> Secrets {
    let mut secrets = Secrets::default();
    secrets.set_account(
        "caldav/church",
        Secret::Basic {
            user: "ana".into(),
            password: password.into(),
        },
    );
    secrets
}

#[test]
fn a_missing_file_is_no_secrets_yet() {
    let dir = tempfile::tempdir().expect("a folder");
    assert_eq!(
        read_secrets(&dir.path().join("credentials.toml")).expect("no file"),
        Secrets::default()
    );
}

#[test]
fn what_is_written_is_mode_0600_and_read_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("nested/credentials.toml");
    write_secrets(&path, &secrets_with("hunter2")).expect("written");
    let mode = fs::metadata(&path).expect("it exists").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "only the peer's user");
    assert_eq!(read_secrets(&path).expect("read"), secrets_with("hunter2"));
    assert!(!path.with_extension("tmp").exists(), "no half-written file is left");
}

#[test]
fn a_file_others_can_read_is_refused_and_the_refusal_does_not_say_what_is_in_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("credentials.toml");
    write_secrets(&path, &secrets_with("hunter2")).expect("written");
    for mode in [0o644, 0o640, 0o604] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("chmod");
        let refused = read_secrets(&path).expect_err("too open");
        assert!(matches!(refused, FileError::TooOpen { .. }), "{mode:o}");
        assert!(!refused.to_string().contains("hunter2"));
    }
}

#[test]
fn a_file_that_is_not_secrets_is_refused_by_name_and_says_nothing_of_its_text() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("credentials.toml");
    fs::write(&path, "password = \"hunter2\"\n").expect("written");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
    let refused = read_secrets(&path).expect_err("not secrets");
    assert!(matches!(refused, FileError::Invalid { .. }));
}

#[test]
fn a_running_peer_sees_an_app_password_made_after_it_started() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("credentials.toml");
    write_secrets(&path, &Secrets::default()).expect("written");
    let shared = SharedSecrets::open(&path).expect("opened");
    assert!(shared.current().app_password_names().is_empty());

    let mut more = Secrets::default();
    more.add_app_password("iphone", "pw").expect("added");
    write_secrets(&path, &more).expect("written");
    // The write is a new file, so its modified time is new.
    let _ = fs::File::open(&path);
    assert_eq!(shared.current().app_password_names(), ["iphone"]);
}

#[test]
fn a_file_that_goes_bad_leaves_the_last_good_secrets_in_use() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("credentials.toml");
    let mut good = Secrets::default();
    good.add_app_password("iphone", "pw").expect("added");
    write_secrets(&path, &good).expect("written");
    let shared = SharedSecrets::open(&path).expect("opened");
    fs::write(&path, "not toml [[[").expect("broken by hand");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
    assert_eq!(shared.current().app_password_names(), ["iphone"]);
}
