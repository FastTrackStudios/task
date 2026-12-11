//! What `task-peer` is asked to do, from its arguments.

use std::path::PathBuf;

/// The usage text.
pub const USAGE: &str = "usage: task-peer [--config <file>] <command>

  serve                                run the peer: CalDAV, MCP, health, the clocks
  caldav add <id> --server <url> --user <name> [--name <label>] [--integration <name>] [--bearer]
                                       add (or update the credential of) an outside calendar
                                       account; the password (or, with --bearer, the token) is
                                       read from standard input, never from an argument
  caldav list                          the accounts, and which calendars are chosen
  caldav calendars <id>                one account's calendars as last found
  caldav enable <id> <calendar>        sync a calendar (its path, from `caldav calendars`)
  caldav disable <id> <calendar>       stop syncing one
  caldav sync [<id>]                   sync now (every account, or one), and print what happened
  caldav remove <id>                   forget an account and its credential (its events stay)
  app-password add <name>              make a password for one device's calendar app and print
                                       it once; it is kept only as a hash
  app-password list                    the devices that have one
  app-password remove <name>           sign that device out

Settings are read from --config (default $TASK_PEER_CONFIG, else
/etc/task-peer/config.toml; a missing file is the defaults), with TASK_PEER_*
variables laid over them (see docs/peer.md).";

/// A mistake in the arguments, said in words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}\n\n{USAGE}")]
pub struct Usage(pub String);

fn usage<T>(why: impl Into<String>) -> Result<T, Usage> {
    Err(Usage(why.into()))
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Serve,
    CaldavAdd {
        id: String,
        server: String,
        user: String,
        /// What a person calls it; the id when not given.
        name: Option<String>,
        integration: String,
        /// The secret on standard input is an OAuth token, not a password.
        bearer: bool,
    },
    CaldavList,
    CaldavCalendars {
        id: String,
    },
    CaldavEnable {
        id: String,
        calendar: String,
        on: bool,
    },
    CaldavSync {
        id: Option<String>,
    },
    CaldavRemove {
        id: String,
    },
    AppPasswordAdd {
        name: String,
    },
    AppPasswordList,
    AppPasswordRemove {
        name: String,
    },
    Help,
}

/// The arguments, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    /// `--config`, when given.
    pub config: Option<PathBuf>,
    pub command: Command,
}

fn take_value(args: &mut Vec<&str>, flag: &str) -> Result<Option<String>, Usage> {
    let Some(at) = args.iter().position(|arg| *arg == flag) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return usage(format!("{flag} wants a value"));
    }
    let value = args.remove(at + 1).to_string();
    args.remove(at);
    Ok(Some(value))
}

fn take_flag(args: &mut Vec<&str>, flag: &str) -> bool {
    let before = args.len();
    args.retain(|arg| *arg != flag);
    args.len() != before
}

/// Read the arguments after the program's name.
///
/// # Errors
///
/// [`Usage`] when they are not a command.
pub fn parse(args: &[String]) -> Result<Invocation, Usage> {
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = take_value(&mut args, "--config")?.map(PathBuf::from);
    let command = match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => Command::Help,
        ["serve"] => Command::Serve,
        ["caldav", rest @ ..] => caldav(rest)?,
        ["app-password", rest @ ..] => match rest {
            ["add", name] => Command::AppPasswordAdd { name: (*name).to_string() },
            ["list"] => Command::AppPasswordList,
            ["remove", name] => Command::AppPasswordRemove { name: (*name).to_string() },
            _ => return usage("app-password <add <name> | list | remove <name>>"),
        },
        [other, ..] => return usage(format!("there is no command {other:?}")),
    };
    Ok(Invocation { config, command })
}

fn caldav(rest: &[&str]) -> Result<Command, Usage> {
    const ADD: &str = "caldav add <id> --server <url> --user <name> [--name <label>] [--integration <name>] [--bearer]";
    let owned = |text: &str| text.to_string();
    Ok(match rest {
        ["add", rest @ ..] => {
            let mut rest = rest.to_vec();
            let bearer = take_flag(&mut rest, "--bearer");
            let server = take_value(&mut rest, "--server")?;
            let user = take_value(&mut rest, "--user")?;
            let name = take_value(&mut rest, "--name")?;
            let integration = take_value(&mut rest, "--integration")?.unwrap_or_else(|| "caldav".into());
            match (rest.as_slice(), server, user) {
                ([id], Some(server), Some(user)) => Command::CaldavAdd {
                    id: owned(id),
                    server,
                    user,
                    name,
                    integration,
                    bearer,
                },
                _ => return usage(ADD),
            }
        }
        ["list"] => Command::CaldavList,
        ["calendars", id] => Command::CaldavCalendars { id: owned(id) },
        ["enable", id, calendar] => Command::CaldavEnable {
            id: owned(id),
            calendar: owned(calendar),
            on: true,
        },
        ["disable", id, calendar] => Command::CaldavEnable {
            id: owned(id),
            calendar: owned(calendar),
            on: false,
        },
        ["sync"] => Command::CaldavSync { id: None },
        ["sync", id] => Command::CaldavSync { id: Some(owned(id)) },
        ["remove", id] => Command::CaldavRemove { id: owned(id) },
        _ => return usage("caldav <add | list | calendars | enable | disable | sync | remove> …"),
    })
}

#[cfg(test)]
mod tests;
