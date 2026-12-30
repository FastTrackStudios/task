//! Old Task's org folder, imported into Task's services.
//!
//! [`import_old_task`] reads a copy of an old org folder (`old-task-folder`),
//! turns it into the contracts' actions and sends each to the service it is
//! for (`old-task`), with the IANA zone database to read the owner's days in.
//! What it did comes back as a [`Report`]: per kind, the counts read, imported,
//! already there and skipped with the reason; the fields with no place in the
//! new contracts; the guesses it made.
//!
//! It takes the services of [`crate`], so a test runs it against memory. A
//! program with a connection calls [`import_into_live`], which first makes
//! sure of what is there: a record this device hasn't heard of yet looks
//! new, and writing it again would put its old name and status over what was
//! changed since.

use std::{path::Path, time::Duration};

use old_task::{Options, Sinks};
use old_task_folder::FolderError;
use time::Zone;
use zone_database::ZoneDatabase;

/// Why nothing was imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0} is not a time zone the database knows (try Europe/London, America/New_York)")]
    UnknownZone(String),
    #[error(transparent)]
    Folder(#[from] FolderError),
    #[error(
        "nothing was imported: Drive's node did not say what is already there in {0} seconds, and importing without \
         knowing could undo changes made since on another device. Try again when this computer is connected \
         (--dry-run works without)"
    )]
    NotCaughtUp(u64),
}

/// Import the old org folder at `folder` into `services`. `zone` (an IANA
/// name) is the one the old data's bare days were in. With `dry_run` nothing
/// is written: the report has the numbers a real run would give.
///
/// Importing twice changes nothing: a record already in the services is left
/// as it is and counted as already there.
///
/// # Errors
///
/// [`ImportError`] for a zone nobody knows or a folder that isn't an old Task
/// org folder.
pub fn import_old_task(folder: &Path, services: &crate::Services, zone: &str, dry_run: bool) -> Result<old_task::Report, ImportError> {
    let zone = Zone::new(zone);
    if !ZoneDatabase.knows(&zone) {
        return Err(ImportError::UnknownZone(zone.name().to_string()));
    }
    let sinks = Sinks {
        projects: &services.projects,
        todos: &services.todos,
        captures: &services.captures,
        events: &services.events,
        timers: &services.timers,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let options = Options {
        zone,
        dry_run,
        now: time::Instant(now),
    };
    Ok(old_task_folder::import(folder, &sinks, &options, &ZoneDatabase)?)
}

/// [`import_old_task`] into the live services, once the node has said what
/// there is: every record this device lacks has arrived, so nothing is
/// written a second time. It waits up to `wait` for that. A dry run goes on
/// without the node, and its report says it couldn't be sure.
///
/// # Errors
///
/// [`ImportError::NotCaughtUp`] when the node didn't answer in time, before
/// anything is written; else as [`import_old_task`].
#[cfg(not(target_arch = "wasm32"))]
pub fn import_into_live(
    folder: &Path,
    live: &crate::Live,
    zone: &str,
    dry_run: bool,
    wait: Duration,
) -> Result<old_task::Report, ImportError> {
    let caught_up = live.wait_synced(wait);
    if !caught_up && !dry_run {
        return Err(ImportError::NotCaughtUp(wait.as_secs()));
    }
    let mut report = import_old_task(folder, &live.services, zone, dry_run)?;
    report.unsure = !caught_up;
    Ok(report)
}

#[cfg(test)]
mod tests;
