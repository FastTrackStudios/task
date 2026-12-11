//! Old Task's org folder, imported into Task's services.
//!
//! [`import_old_task`] reads a copy of an old org folder (`old-task-folder`),
//! turns it into the contracts' actions and sends each to the service it is
//! for (`old-task`), with the IANA zone database to read the owner's days in.
//! What it did comes back as a [`Report`]: per kind, the counts read, imported,
//! already there and skipped with the reason; the fields with no place in the
//! new contracts; the guesses it made.
//!
//! It takes the services of [`task_assembly`], so the CLI calls it against
//! the live ones (Drive's documents) and a test against memory.

use std::path::Path;

use old_task::{Options, Sinks};
use old_task_folder::FolderError;
use time::Zone;
use zone_database::ZoneDatabase;

pub use old_task::{Kind, Report};

/// Why nothing was imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0} is not a time zone the database knows (try Europe/London, America/New_York)")]
    UnknownZone(String),
    #[error(transparent)]
    Folder(#[from] FolderError),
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
pub fn import_old_task(folder: &Path, services: &task_assembly::Services, zone: &str, dry_run: bool) -> Result<Report, ImportError> {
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
    Ok(old_task_folder::import(folder, &sinks, &Options { zone, dry_run }, &ZoneDatabase)?)
}

#[cfg(test)]
mod tests;
