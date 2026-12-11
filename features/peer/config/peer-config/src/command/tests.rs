use super::*;

fn read(args: &[&str]) -> Result<Invocation, Usage> {
    parse(&args.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn command(args: &[&str]) -> Command {
    read(args).expect("a command").command
}

#[test]
fn no_arguments_is_the_help_and_serve_is_serve() {
    assert_eq!(command(&[]), Command::Help);
    assert_eq!(command(&["--help"]), Command::Help);
    assert_eq!(command(&["serve"]), Command::Serve);
    assert_eq!(read(&["serve"]).expect("a command").config, None);
}

#[test]
fn the_config_file_can_be_named_before_or_after_the_command() {
    for args in [["--config", "/etc/t.toml", "serve"], ["serve", "--config", "/etc/t.toml"]] {
        let invocation = read(&args).expect("a command");
        assert_eq!(invocation.config.as_deref(), Some(std::path::Path::new("/etc/t.toml")));
        assert_eq!(invocation.command, Command::Serve);
    }
    assert!(read(&["serve", "--config"]).is_err());
}

#[test]
fn an_account_is_added_with_a_server_and_a_user_and_the_secret_is_never_an_argument() {
    assert_eq!(
        command(&["caldav", "add", "church", "--server", "https://cloud.example.org/", "--user", "ana"]),
        Command::CaldavAdd {
            id: "church".into(),
            server: "https://cloud.example.org/".into(),
            user: "ana".into(),
            name: None,
            integration: "caldav".into(),
            bearer: false,
        }
    );
    assert_eq!(
        command(&[
            "caldav",
            "add",
            "band",
            "--bearer",
            "--name",
            "Band (Google)",
            "--integration",
            "google",
            "--user",
            "a@x",
            "--server",
            "https://g"
        ]),
        Command::CaldavAdd {
            id: "band".into(),
            server: "https://g".into(),
            user: "a@x".into(),
            name: Some("Band (Google)".into()),
            integration: "google".into(),
            bearer: true,
        }
    );
    assert!(read(&["caldav", "add", "x", "--server", "https://s"]).is_err(), "a user is needed");
    assert!(
        read(&["caldav", "add", "--server", "https://s", "--user", "u"]).is_err(),
        "an id is needed"
    );
    assert!(
        read(&[
            "caldav",
            "add",
            "x",
            "--server",
            "https://s",
            "--user",
            "u",
            "--password",
            "hunter2"
        ])
        .is_err(),
        "no password argument"
    );
}

#[test]
fn the_other_account_commands() {
    assert_eq!(command(&["caldav", "list"]), Command::CaldavList);
    assert_eq!(
        command(&["caldav", "calendars", "church"]),
        Command::CaldavCalendars { id: "church".into() }
    );
    assert_eq!(
        command(&["caldav", "enable", "church", "/cal/work/"]),
        Command::CaldavEnable {
            id: "church".into(),
            calendar: "/cal/work/".into(),
            on: true
        }
    );
    assert_eq!(
        command(&["caldav", "disable", "church", "/cal/work/"]),
        Command::CaldavEnable {
            id: "church".into(),
            calendar: "/cal/work/".into(),
            on: false
        }
    );
    assert_eq!(command(&["caldav", "sync"]), Command::CaldavSync { id: None });
    assert_eq!(
        command(&["caldav", "sync", "church"]),
        Command::CaldavSync { id: Some("church".into()) }
    );
    assert_eq!(
        command(&["caldav", "remove", "church"]),
        Command::CaldavRemove { id: "church".into() }
    );
    assert!(read(&["caldav"]).is_err());
    assert!(read(&["caldav", "enable", "church"]).is_err());
}

#[test]
fn app_passwords() {
    assert_eq!(
        command(&["app-password", "add", "iphone"]),
        Command::AppPasswordAdd { name: "iphone".into() }
    );
    assert_eq!(command(&["app-password", "list"]), Command::AppPasswordList);
    assert_eq!(
        command(&["app-password", "remove", "iphone"]),
        Command::AppPasswordRemove { name: "iphone".into() }
    );
    assert!(read(&["app-password", "add"]).is_err());
    assert!(read(&["app-password"]).is_err());
}

#[test]
fn a_command_that_does_not_exist_is_said_so_with_the_usage() {
    let refused = read(&["frobnicate"]).expect_err("no such command");
    assert!(refused.to_string().contains("frobnicate"));
    assert!(refused.to_string().contains("usage: task-peer"));
}
