use caldav::CalendarState;
use caldav_fake::MemoryAccounts;
use peer_config::parse;

use super::*;

struct Shell {
    dir: tempfile::TempDir,
    accounts: MemoryAccounts,
}

impl Shell {
    fn new() -> Shell {
        Shell {
            dir: tempfile::tempdir().expect("a folder"),
            accounts: MemoryAccounts::new(),
        }
    }

    fn file(&self) -> std::path::PathBuf {
        self.dir.path().join("credentials.toml")
    }

    /// `task-peer <args>`, with `stdin` on standard input.
    fn run(&self, args: &[&str], stdin: &str) -> Result<String, AdminError> {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let command = parse(&args).expect("a command").command;
        let file = self.file();
        run(
            &command,
            Some(&self.accounts),
            &Setting { secrets_file: &file },
            || Ok(stdin.to_string()),
            || [9; 16],
        )
    }

    fn secrets(&self) -> Secrets {
        files::read_secrets(&self.file()).expect("secrets")
    }
}

const ADD: [&str; 8] = [
    "caldav",
    "add",
    "church",
    "--server",
    "https://cloud.example.org/",
    "--user",
    "ana",
    "--name",
];

fn add_church(shell: &Shell, password: &str) -> Result<String, AdminError> {
    let mut args = ADD.to_vec();
    args.push("Church (Nextcloud)");
    shell.run(&args, password)
}

#[test]
fn an_account_goes_to_the_document_and_its_password_only_to_the_file() {
    let shell = Shell::new();
    let said = add_church(&shell, "hunter2\n").expect("added");
    assert!(said.starts_with("added account church"), "{said}");
    assert!(!said.contains("hunter2"), "the password is never printed");

    let account = shell.accounts.get(AccountId("church".into())).expect("the record");
    assert_eq!(account.name, "Church (Nextcloud)");
    assert_eq!(account.server, "https://cloud.example.org/");
    assert_eq!(account.username, "ana");
    assert_eq!(account.secret_ref, "caldav/church");
    assert!(
        !format!("{account:?}").contains("hunter2") && !serde_json_like(&account).contains("hunter2"),
        "the record holds no secret"
    );

    assert_eq!(
        shell.secrets().credentials("caldav/church"),
        Some(caldav::Credentials::Basic {
            user: "ana".into(),
            password: "hunter2".into()
        }),
        "the newline of `echo` is not part of the password"
    );
}

fn serde_json_like(account: &Account) -> String {
    // What a document would hold of it.
    format!("{account:?}")
}

#[test]
fn a_token_is_kept_as_one_with_bearer() {
    let shell = Shell::new();
    shell
        .run(
            &[
                "caldav",
                "add",
                "band",
                "--server",
                "https://apidata.googleusercontent.com/caldav/v2/",
                "--user",
                "a@x",
                "--bearer",
                "--integration",
                "google",
            ],
            "ya29.token",
        )
        .expect("added");
    assert_eq!(
        shell.secrets().credentials("caldav/band"),
        Some(caldav::Credentials::Bearer {
            token: "ya29.token".into()
        })
    );
    assert_eq!(shell.accounts.get(AccountId("band".into())).expect("kept").integration, "google");
}

#[test]
fn nothing_on_standard_input_is_refused_and_nothing_is_kept() {
    let shell = Shell::new();
    assert!(matches!(add_church(&shell, "\n"), Err(AdminError::NoSecret)));
    assert!(matches!(add_church(&shell, ""), Err(AdminError::NoSecret)));
    assert!(shell.accounts.list().is_empty());
    assert!(!shell.file().exists());
}

#[test]
fn an_account_the_contract_refuses_keeps_no_credential() {
    let shell = Shell::new();
    let refused = shell.run(
        &[
            "caldav",
            "add",
            "x",
            "--server",
            "https://s/",
            "--user",
            "u",
            "--integration",
            "Google:work",
        ],
        "pw",
    );
    assert!(matches!(refused, Err(AdminError::Account(AccountError::Invalid))));
    assert!(
        !shell.file().exists(),
        "the credential was not written for a record that was refused"
    );
}

#[test]
fn adding_again_changes_the_credential_and_keeps_the_calendars_chosen() {
    let shell = Shell::new();
    add_church(&shell, "old").expect("added");
    let mut account = shell.accounts.get(AccountId("church".into())).expect("the record");
    let mut work = CalendarState::new("/cal/work/", "Work");
    work.enabled = true;
    work.sync_token = Some("t1".into());
    account.calendars.insert(work.href.clone(), work);
    shell.accounts.put(account).expect("kept");

    let said = add_church(&shell, "new").expect("updated");
    assert!(said.starts_with("updated account church"), "{said}");
    let account = shell.accounts.get(AccountId("church".into())).expect("the record");
    assert_eq!(
        account.calendars["/cal/work/"].sync_token.as_deref(),
        Some("t1"),
        "how far it had synced is kept"
    );
    assert_eq!(
        shell.secrets().credentials("caldav/church"),
        Some(caldav::Credentials::Basic {
            user: "ana".into(),
            password: "new".into()
        })
    );
}

/// `caldav add <id>` for ana at the church's server, with these words after it.
fn add(shell: &Shell, id: &str, more: &[&str], password: &str) -> Result<String, AdminError> {
    let mut args = vec!["caldav", "add", id, "--server", "https://cloud.example.org/", "--user", "ana"];
    args.extend(more);
    shell.run(&args, password)
}

fn account(shell: &Shell, id: &str) -> Account {
    shell.accounts.get(AccountId(id.into())).expect("the record")
}

/// As if account `id` had synced a calendar with one event.
fn has_synced_work(shell: &Shell, id: &str) {
    let mut account = account(shell, id);
    let mut work = CalendarState::new("/cal/work/", "Work");
    work.enabled = true;
    work.sync_token = Some("t1".into());
    work.synced.insert("/cal/work/u1.ics".into(), caldav::Synced::default());
    account.calendars.insert(work.href.clone(), work);
    shell.accounts.put(account).expect("kept");
}

#[test]
fn a_new_password_changes_neither_the_accounts_name_nor_what_its_events_are_known_by() {
    let shell = Shell::new();
    add(&shell, "band", &["--name", "The band", "--integration", "google"], "old").expect("added");
    has_synced_work(&shell, "band");
    let before = account(&shell, "band");

    add(&shell, "band", &[], "new").expect("updated");
    assert_eq!(account(&shell, "band"), before);
    assert_eq!(
        shell.secrets().credentials("caldav/band"),
        Some(caldav::Credentials::Basic {
            user: "ana".into(),
            password: "new".into()
        })
    );
}

#[test]
fn an_account_whose_events_are_here_does_not_become_another_integration() {
    let shell = Shell::new();
    add(&shell, "band", &["--integration", "google"], "old").expect("added");
    // Nothing has come in yet: a name typed wrong can be put right.
    add(&shell, "band", &["--integration", "fastmail"], "old").expect("updated");
    assert_eq!(account(&shell, "band").integration, "fastmail");

    has_synced_work(&shell, "band");
    let refused = add(&shell, "band", &["--integration", "google"], "new");
    assert!(matches!(refused, Err(AdminError::OtherIntegration { .. })), "{refused:?}");
    assert_eq!(account(&shell, "band").integration, "fastmail");
    assert_eq!(
        shell.secrets().credentials("caldav/band"),
        Some(caldav::Credentials::Basic {
            user: "ana".into(),
            password: "old".into()
        }),
        "a refused command changes nothing"
    );
}

#[test]
fn an_account_moved_to_another_server_keeps_its_calendars_and_takes_nothing_for_removed() {
    let shell = Shell::new();
    add(&shell, "church", &[], "old").expect("added");
    has_synced_work(&shell, "church");
    shell
        .run(
            &["caldav", "add", "church", "--server", "https://new.example.org/", "--user", "ana"],
            "new",
        )
        .expect("updated");
    let work = &account(&shell, "church").calendars["/cal/work/"];
    assert!(work.enabled);
    assert!(work.synced.is_empty() && work.sync_token.is_none(), "{work:?}");
}

#[test]
fn a_second_account_is_not_known_by_the_first_ones_name() {
    let shell = Shell::new();
    add(&shell, "church", &[], "one").expect("added");
    add(&shell, "Band:2", &[], "two").expect("added");
    assert_eq!(account(&shell, "church").integration, "caldav");
    assert_eq!(account(&shell, "Band:2").integration, "caldav-band-2");
}

#[test]
fn the_list_says_which_calendars_are_chosen_and_whether_a_credential_is_kept_and_prints_no_secret() {
    let shell = Shell::new();
    assert_eq!(
        shell.run(&["caldav", "list"], "").expect("listed"),
        "no outside calendar accounts\n"
    );
    add_church(&shell, "hunter2").expect("added");
    let mut account = shell.accounts.get(AccountId("church".into())).expect("the record");
    for (href, on) in [("/cal/work/", true), ("/cal/home/", false)] {
        let mut state = CalendarState::new(href, href);
        state.enabled = on;
        account.calendars.insert(href.into(), state);
    }
    shell.accounts.put(account).expect("kept");
    let listed = shell.run(&["caldav", "list"], "").expect("listed");
    assert!(listed.contains("1 of 2 calendars chosen"), "{listed}");
    assert!(listed.contains("credential kept"), "{listed}");
    assert!(!listed.contains("hunter2"));
    std::fs::remove_file(shell.file()).expect("removed");
    assert!(shell.run(&["caldav", "list"], "").expect("listed").contains("NO CREDENTIAL"));
}

#[test]
fn a_calendar_is_chosen_by_its_path_once_it_has_been_found() {
    let shell = Shell::new();
    add_church(&shell, "pw").expect("added");
    assert!(
        shell
            .run(&["caldav", "calendars", "church"], "")
            .expect("listed")
            .contains("caldav sync church")
    );
    let err = shell
        .run(&["caldav", "enable", "church", "/cal/work/"], "")
        .expect_err("not found yet");
    assert!(err.to_string().contains("none found yet"), "{err}");

    let mut account = shell.accounts.get(AccountId("church".into())).expect("the record");
    account
        .calendars
        .insert("/cal/work/".into(), CalendarState::new("/cal/work/", "Work"));
    shell.accounts.put(account).expect("kept");
    assert!(
        shell
            .run(&["caldav", "calendars", "church"], "")
            .expect("listed")
            .starts_with("[ ] /cal/work/  Work")
    );
    shell.run(&["caldav", "enable", "church", "/cal/work/"], "").expect("enabled");
    assert!(shell.accounts.get(AccountId("church".into())).expect("kept").calendars["/cal/work/"].enabled);
    assert!(
        shell
            .run(&["caldav", "calendars", "church"], "")
            .expect("listed")
            .starts_with("[x]")
    );
    shell.run(&["caldav", "disable", "church", "/cal/work/"], "").expect("disabled");
    assert!(!shell.accounts.get(AccountId("church".into())).expect("kept").calendars["/cal/work/"].enabled);
    let err = shell
        .run(&["caldav", "enable", "church", "/cal/nope/"], "")
        .expect_err("no such calendar");
    assert!(err.to_string().contains("/cal/work/"), "it says what there is: {err}");
    assert!(matches!(
        shell.run(&["caldav", "enable", "nobody", "/x/"], ""),
        Err(AdminError::NoSuchAccount(_))
    ));
}

#[test]
fn removing_an_account_forgets_its_credential_and_keeps_the_others() {
    let shell = Shell::new();
    add_church(&shell, "pw").expect("added");
    shell
        .run(&["caldav", "add", "band", "--server", "https://b/", "--user", "b"], "pw2")
        .expect("added");
    shell.run(&["caldav", "remove", "church"], "").expect("removed");
    assert!(shell.accounts.get(AccountId("church".into())).is_none());
    assert!(!shell.secrets().has_account("caldav/church"));
    assert!(shell.secrets().has_account("caldav/band"));
    assert!(matches!(
        shell.run(&["caldav", "remove", "church"], ""),
        Err(AdminError::NoSuchAccount(_))
    ));
}

#[test]
fn an_app_password_is_printed_once_and_kept_only_as_a_hash() {
    let shell = Shell::new();
    let said = shell.run(&["app-password", "add", "iphone"], "").expect("made");
    let password = generate_password([9; 16]);
    assert!(said.contains(&password), "it is shown: {said}");
    let file = std::fs::read_to_string(shell.file()).expect("kept");
    assert!(
        !file.contains(&password) && !file.contains(&password.replace('-', "")),
        "the file holds a hash:\n{file}"
    );
    assert!(shell.secrets().app_password_is("iphone", &password));

    assert_eq!(shell.run(&["app-password", "list"], "").expect("listed"), "iphone\n");
    assert!(matches!(
        shell.run(&["app-password", "add", "iphone"], ""),
        Err(AdminError::Secrets(SecretsError::NameTaken(_)))
    ));
    shell.run(&["app-password", "remove", "iphone"], "").expect("signed out");
    assert!(!shell.secrets().app_password_is("iphone", &password));
    assert_eq!(shell.run(&["app-password", "list"], "").expect("listed"), "no app passwords\n");
}

#[test]
fn the_secrets_file_is_only_the_peers_to_read() {
    use std::os::unix::fs::PermissionsExt;
    let shell = Shell::new();
    shell.run(&["app-password", "add", "iphone"], "").expect("made");
    assert_eq!(std::fs::metadata(shell.file()).expect("kept").permissions().mode() & 0o777, 0o600);
}

#[test]
fn what_is_not_done_from_a_shell_says_so() {
    let shell = Shell::new();
    assert!(matches!(shell.run(&["serve"], ""), Err(AdminError::NotAdmin("serve"))));
    assert!(matches!(shell.run(&["caldav", "sync"], ""), Err(AdminError::NotAdmin(_))));
}

#[test]
fn the_system_gives_different_bytes_each_time() {
    assert_ne!(system_random(), system_random());
}

#[test]
fn only_the_account_commands_wait_for_the_documents() {
    let of = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        needs_accounts(&parse(&args).expect("a command").command)
    };
    assert!(of(&["caldav", "list"]) && of(&["caldav", "sync"]) && of(&["caldav", "remove", "x"]));
    assert!(!of(&["app-password", "list"]) && !of(&["app-password", "add", "x"]) && !of(&["serve"]));
}

#[test]
fn the_app_password_commands_need_no_account_records_and_the_others_say_so() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("credentials.toml");
    let setting = Setting { secrets_file: &file };
    let of = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let command = parse(&args).expect("a command").command;
        run(&command, None::<&MemoryAccounts>, &setting, || Ok(String::new()), || [1; 16])
    };
    assert!(of(&["app-password", "add", "iphone"]).is_ok());
    assert!(matches!(of(&["caldav", "list"]), Err(AdminError::NoDocuments)));
}
