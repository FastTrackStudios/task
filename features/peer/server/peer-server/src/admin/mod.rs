//! What the operator asks of the peer from a shell.
//!
//! `task-peer caldav add`, `caldav list`, `caldav calendars`, `caldav
//! enable`, `caldav remove` and `task-peer app-password add|list|remove`. An
//! account's record (where it is, which calendars, how far synced) goes to the
//! synced document through [`Accounts`]; its **credential goes only to the
//! secrets file**, mode 0600, and is never printed. An app password is made
//! here, printed once, and kept as a hash.

use std::{io, path::Path};

use caldav::{Account, AccountError, AccountId, Accounts};
use peer_config::{Command, Secret, Secrets, SecretsError, generate_password};

use crate::files::{self, FileError};

/// Why a command did nothing.
#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("{0} is not something to do here")]
    NotAdmin(&'static str),
    #[error("this needs the account records, which are Task's documents, and there is no connection to them")]
    NoDocuments,
    #[error("no secret was given on standard input")]
    NoSecret,
    #[error("standard input couldn't be read: {0}")]
    Input(io::Error),
    #[error("no account {0}")]
    NoSuchAccount(String),
    #[error(
        "the events account {account} brought in are kept as {has}'s, so it can't become {asked} now. Leave --integration out to change \
         its password, or remove the account and add it again"
    )]
    OtherIntegration { account: String, has: String, asked: String },
    #[error("account {account} has no calendar {calendar}{known}")]
    NoSuchCalendar { account: String, calendar: String, known: String },
    #[error(transparent)]
    Account(#[from] AccountError),
    #[error(transparent)]
    Secrets(#[from] SecretsError),
    #[error(transparent)]
    File(#[from] FileError),
}

/// What the commands read and write beside the account records.
pub struct Setting<'a> {
    /// The secrets file.
    pub secrets_file: &'a Path,
}

/// The name an account's credential is kept under in the secrets file.
fn secret_ref(id: &str) -> String {
    format!("caldav/{id}")
}

/// Do `command`, and say what happened. `secret` reads standard input (only
/// `caldav add` asks for it) and `random` gives 16 random bytes (only
/// `app-password add` asks for them), so this takes no input of its own.
///
/// # Errors
///
/// [`AdminError`] when it can't be done; nothing is half-done that matters (a
/// credential is kept before the record that names it).
pub fn run<A: Accounts>(
    command: &Command,
    accounts: Option<&A>,
    setting: &Setting<'_>,
    secret: impl FnOnce() -> io::Result<String>,
    random: impl FnOnce() -> [u8; 16],
) -> Result<String, AdminError> {
    let records = || accounts.ok_or(AdminError::NoDocuments);
    match command {
        Command::CaldavAdd {
            id,
            server,
            user,
            name,
            integration,
            bearer,
        } => add(records()?, setting, id, server, user, name.as_deref(), integration, *bearer, secret),
        Command::CaldavList => list(records()?, setting),
        Command::CaldavCalendars { id } => calendars(records()?, id),
        Command::CaldavEnable { id, calendar, on } => enable(records()?, id, calendar, *on),
        Command::CaldavRemove { id } => remove(records()?, setting, id),
        Command::AppPasswordAdd { name } => add_password(setting, name, random()),
        Command::AppPasswordList => list_passwords(setting),
        Command::AppPasswordRemove { name } => remove_password(setting, name),
        Command::Serve => Err(AdminError::NotAdmin("serve")),
        Command::CaldavSync { .. } => Err(AdminError::NotAdmin("caldav sync")),
        Command::Help => Err(AdminError::NotAdmin("help")),
    }
}

/// The integration `caldav add` is given when nobody names one.
const UNNAMED: &str = "caldav";

/// Whether a calendar of the account was ever synced: then its events say
/// which integration they are from.
fn has_synced(account: &Account) -> bool {
    account
        .calendars
        .values()
        .any(|calendar| calendar.last_synced.is_some() || !calendar.synced.is_empty())
}

/// An account added again: with another password it is the same account, so
/// it keeps its name, its integration (its events are found by it) and its
/// calendars. On another server, or for another user, the calendars chosen
/// are kept, and what is known of each one's events isn't: an event that
/// isn't there isn't one that was removed.
fn again(mut account: Account, server: &str, user: &str, integration: &str) -> Result<Account, AdminError> {
    if integration != UNNAMED && integration != account.integration {
        if has_synced(&account) {
            return Err(AdminError::OtherIntegration {
                account: account.id.0,
                has: account.integration,
                asked: integration.to_string(),
            });
        }
        account.integration = integration.to_string();
    }
    let same_server = account.server.trim_end_matches('/') == server.trim_end_matches('/');
    if !same_server || account.username != user {
        for calendar in account.calendars.values_mut() {
            calendar.synced.clear();
            calendar.sync_token = None;
            calendar.ctag = None;
        }
    }
    account.server = server.to_string();
    account.username = user.to_string();
    Ok(account)
}

/// The integration of a new account: the one named, or, when nobody named one
/// and another account has the usual one, one of its own. An event is known by
/// its integration and its calendar's path, and two servers of one kind have
/// the same paths.
fn integration_of_new(id: &str, named: &str, others: &[Account]) -> String {
    if named != UNNAMED || others.iter().all(|other| other.integration != UNNAMED) {
        return named.to_string();
    }
    format!("{UNNAMED}-{}", id.to_lowercase().replace(':', "-"))
}

#[allow(clippy::too_many_arguments)]
fn add<A: Accounts>(
    accounts: &A,
    setting: &Setting<'_>,
    id: &str,
    server: &str,
    user: &str,
    name: Option<&str>,
    integration: &str,
    bearer: bool,
    secret: impl FnOnce() -> io::Result<String>,
) -> Result<String, AdminError> {
    let input = secret().map_err(AdminError::Input)?;
    let input = input.trim_end_matches(['\n', '\r']);
    if input.is_empty() {
        return Err(AdminError::NoSecret);
    }
    let known = accounts.get(AccountId(id.to_string()));
    let updating = known.is_some();
    let mut account = match known {
        Some(known) => again(known, server, user, integration)?,
        None => Account {
            id: AccountId(id.to_string()),
            name: id.to_string(),
            integration: integration_of_new(id, integration, &accounts.list()),
            server: server.to_string(),
            username: user.to_string(),
            secret_ref: secret_ref(id),
            calendars: std::collections::BTreeMap::new(),
        },
    };
    if let Some(name) = name {
        account.name = name.to_string();
    }
    account.check()?;

    // The credential first: a record that names one that isn't there would
    // only fail at its first sync.
    let mut secrets = files::read_secrets(setting.secrets_file)?;
    secrets.set_account(
        &account.secret_ref,
        if bearer {
            Secret::Bearer { token: input.to_string() }
        } else {
            Secret::Basic {
                user: user.to_string(),
                password: input.to_string(),
            }
        },
    );
    files::write_secrets(setting.secrets_file, &secrets)?;
    accounts.put(account.clone())?;
    Ok(format!(
        "{} account {} ({}) for {}. Its calendars are found by `task-peer caldav sync {}`, \
         and each one you want is chosen with `task-peer caldav enable {} <calendar>`.\n",
        if updating { "updated" } else { "added" },
        account.id,
        account.server,
        account.username,
        account.id,
        account.id
    ))
}

fn list<A: Accounts>(accounts: &A, setting: &Setting<'_>) -> Result<String, AdminError> {
    let secrets = files::read_secrets(setting.secrets_file)?;
    let mut out = String::new();
    for account in accounts.list() {
        let chosen = account.calendars.values().filter(|calendar| calendar.enabled).count();
        let credential = if secrets.has_account(&account.secret_ref) {
            "credential kept"
        } else {
            "NO CREDENTIAL"
        };
        out.push_str(&format!(
            "{}  {}  {}  {}  {} of {} calendars chosen  {}\n",
            account.id,
            account.name,
            account.server,
            account.username,
            chosen,
            account.calendars.len(),
            credential
        ));
    }
    if out.is_empty() {
        out.push_str("no outside calendar accounts\n");
    }
    Ok(out)
}

fn account_of<A: Accounts>(accounts: &A, id: &str) -> Result<Account, AdminError> {
    accounts
        .get(AccountId(id.to_string()))
        .ok_or_else(|| AdminError::NoSuchAccount(id.to_string()))
}

fn calendars<A: Accounts>(accounts: &A, id: &str) -> Result<String, AdminError> {
    let account = account_of(accounts, id)?;
    if account.calendars.is_empty() {
        return Ok(format!("no calendars found yet: run `task-peer caldav sync {id}` to find them\n"));
    }
    let mut out = String::new();
    for calendar in account.calendars.values() {
        out.push_str(&format!(
            "[{}] {}  {}{}{}\n",
            if calendar.enabled { "x" } else { " " },
            calendar.href,
            calendar.name,
            if calendar.writable { "" } else { "  (read only)" },
            calendar.last_synced.map_or(String::new(), |at| format!("  synced {at}")),
        ));
    }
    Ok(out)
}

fn enable<A: Accounts>(accounts: &A, id: &str, calendar: &str, on: bool) -> Result<String, AdminError> {
    let mut account = account_of(accounts, id)?;
    let Some(state) = account.calendars.get_mut(calendar) else {
        let known: Vec<&str> = account.calendars.keys().map(String::as_str).collect();
        return Err(AdminError::NoSuchCalendar {
            account: id.to_string(),
            calendar: calendar.to_string(),
            known: if known.is_empty() {
                format!(" (none found yet: run `task-peer caldav sync {id}`)")
            } else {
                format!(" (it has {})", known.join(", "))
            },
        });
    };
    state.enabled = on;
    let name = state.name.clone();
    accounts.put(account)?;
    Ok(format!(
        "{} {name} ({calendar}) of {id}\n",
        if on { "syncing" } else { "no longer syncing" }
    ))
}

fn remove<A: Accounts>(accounts: &A, setting: &Setting<'_>, id: &str) -> Result<String, AdminError> {
    let account = account_of(accounts, id)?;
    accounts.remove(account.id.clone())?;
    let mut secrets = files::read_secrets(setting.secrets_file)?;
    if secrets.remove_account(&account.secret_ref) {
        files::write_secrets(setting.secrets_file, &secrets)?;
    }
    Ok(format!("removed account {id} and its credential; the events it brought in stay\n"))
}

fn add_password(setting: &Setting<'_>, name: &str, random: [u8; 16]) -> Result<String, AdminError> {
    let password = generate_password(random);
    let mut secrets: Secrets = files::read_secrets(setting.secrets_file)?;
    secrets.add_app_password(name, &password)?;
    files::write_secrets(setting.secrets_file, &secrets)?;
    Ok(format!(
        "app password for {name}:\n\n    {password}\n\n\
         This is shown once and kept only as a hash. In the device's calendar app, add a CalDAV account \
         for this peer's address, with any user name and this password.\n"
    ))
}

fn list_passwords(setting: &Setting<'_>) -> Result<String, AdminError> {
    let secrets = files::read_secrets(setting.secrets_file)?;
    let names = secrets.app_password_names();
    Ok(if names.is_empty() {
        "no app passwords\n".to_string()
    } else {
        names.iter().map(|name| format!("{name}\n")).collect()
    })
}

fn remove_password(setting: &Setting<'_>, name: &str) -> Result<String, AdminError> {
    let mut secrets = files::read_secrets(setting.secrets_file)?;
    secrets.remove_app_password(name)?;
    files::write_secrets(setting.secrets_file, &secrets)?;
    Ok(format!("{name} is signed out\n"))
}

/// 16 random bytes from the operating system, for a new app password.
///
/// # Panics
///
/// When the system has no source of randomness, which no computer that can
/// run this lacks.
pub fn system_random() -> [u8; 16] {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0_u8; 16];
    SystemRandom::new().fill(&mut bytes).expect("the system has a source of randomness");
    bytes
}

/// Whether `command` reads or writes the account records (so it needs Drive's
/// documents) and not only the secrets file.
pub fn needs_accounts(command: &Command) -> bool {
    !matches!(
        command,
        Command::AppPasswordAdd { .. } | Command::AppPasswordList | Command::AppPasswordRemove { .. } | Command::Serve | Command::Help
    )
}

#[cfg(test)]
mod tests;
