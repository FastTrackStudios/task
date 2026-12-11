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
    #[error("no secret was given on standard input")]
    NoSecret,
    #[error("standard input couldn't be read: {0}")]
    Input(io::Error),
    #[error("no account {0}")]
    NoSuchAccount(String),
    #[error("account {account} has no calendar {calendar}{known}")]
    NoSuchCalendar {
        account: String,
        calendar: String,
        known: String,
    },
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
    accounts: &A,
    setting: &Setting<'_>,
    secret: impl FnOnce() -> io::Result<String>,
    random: impl FnOnce() -> [u8; 16],
) -> Result<String, AdminError> {
    match command {
        Command::CaldavAdd {
            id,
            server,
            user,
            name,
            integration,
            bearer,
        } => add(accounts, setting, id, server, user, name.as_deref(), integration, *bearer, secret),
        Command::CaldavList => list(accounts, setting),
        Command::CaldavCalendars { id } => calendars(accounts, id),
        Command::CaldavEnable { id, calendar, on } => enable(accounts, id, calendar, *on),
        Command::CaldavRemove { id } => remove(accounts, setting, id),
        Command::AppPasswordAdd { name } => add_password(setting, name, random()),
        Command::AppPasswordList => list_passwords(setting),
        Command::AppPasswordRemove { name } => remove_password(setting, name),
        Command::Serve => Err(AdminError::NotAdmin("serve")),
        Command::CaldavSync { .. } => Err(AdminError::NotAdmin("caldav sync")),
        Command::Help => Err(AdminError::NotAdmin("help")),
    }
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
    let mut account = known.unwrap_or_else(|| Account {
        id: AccountId(id.to_string()),
        name: id.to_string(),
        integration: integration.to_string(),
        server: server.to_string(),
        username: user.to_string(),
        secret_ref: secret_ref(id),
        calendars: std::collections::BTreeMap::new(),
    });
    account.server = server.to_string();
    account.username = user.to_string();
    account.integration = integration.to_string();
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
        let credential = if secrets.has_account(&account.secret_ref) { "credential kept" } else { "NO CREDENTIAL" };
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
    accounts.get(AccountId(id.to_string())).ok_or_else(|| AdminError::NoSuchAccount(id.to_string()))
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
    Ok(format!("{} {name} ({calendar}) of {id}\n", if on { "syncing" } else { "no longer syncing" }))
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

/// No account records at all: for the commands that don't use them, so they
/// don't wait for Drive.
pub struct NoAccounts;

impl Accounts for NoAccounts {
    fn list(&self) -> Vec<Account> {
        Vec::new()
    }

    fn get(&self, _: AccountId) -> Option<Account> {
        None
    }

    fn put(&self, _: Account) -> Result<(), AccountError> {
        Err(AccountError::Invalid)
    }

    fn remove(&self, id: AccountId) -> Result<(), AccountError> {
        Err(AccountError::NoSuchAccount { id })
    }
}

#[cfg(test)]
mod tests;
