//! Reads a copy of an old Task org folder, and imports it.
//!
//! This does the job the swap needs done: old Task's files in, the new
//! contracts' stores filled. It only reads the folder it is given (a copy on
//! disk, never the server) and never writes to it. What the folder said is
//! turned into `old_task::OldOrg` here; planning and replaying are `old-task`.
//!
//! Only an assembly depends on this crate.

mod disk;
mod sessions;

use std::path::{Path, PathBuf};

use old_task::{Options, Report, Sinks};
use time::Zones;

/// Why a folder could not be read at all. (A file that can't be read is not
/// an error: it goes in the report.)
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("{0} is not a folder")]
    NotAFolder(PathBuf),
    #[error("{0} has no vault/, projects/ or timer.sqlite: it is not an old Task org folder")]
    NoOrgData(PathBuf),
    #[error("could not read {path}: {why}")]
    Io { path: PathBuf, why: String },
    #[error("timer.sqlite could not be read: {0}")]
    Sqlite(String),
    #[error(
        "timer.sqlite has a write-ahead log ({0}) with changes in it that a copy of the one file would lose: \
         checkpoint it on the server first, or copy the -wal and -shm files with it"
    )]
    UncheckpointedWal(PathBuf),
}

/// Read an old org folder: its vault, its projects, its billable time.
pub fn read(folder: &Path) -> Result<old_task::OldOrg, FolderError> {
    if !folder.is_dir() {
        return Err(FolderError::NotAFolder(folder.to_path_buf()));
    }
    let mut org = old_task::OldOrg::default();
    let vault = folder.join("vault");
    if vault.is_dir() {
        disk::vault(&vault, &mut org)?;
    } else {
        org.missing.push(old_task::Missing::Vault);
    }
    let projects = folder.join("projects");
    if projects.is_dir() {
        disk::projects(&projects, &mut org)?;
    } else {
        org.missing.push(old_task::Missing::Projects);
    }
    let database = folder.join("timer.sqlite");
    if database.is_file() {
        sessions::read(&database, &mut org)?;
    } else {
        org.missing.push(old_task::Missing::TimerDatabase);
    }
    if org.missing.len() == 3 {
        return Err(FolderError::NoOrgData(folder.to_path_buf()));
    }
    Ok(org)
}

/// Read `folder` and import it into `sinks`. With `options.dry_run` nothing is
/// written: the report says what a real run would do.
pub fn import<Z: Zones>(folder: &Path, sinks: &Sinks<'_>, options: &Options, zones: &Z) -> Result<Report, FolderError> {
    let org = read(folder)?;
    Ok(old_task::replay(old_task::plan(&org, options, zones), sinks, zones))
}

#[cfg(test)]
mod tests;
