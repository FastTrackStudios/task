//! The peer's secrets file: read at start, never printed, mode 0600.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

use peer_config::{Secrets, SecretsError};

/// Why the secrets file couldn't be used.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{path} can be read by others (mode {mode:o}): `chmod 600` it, so only the peer's user can")]
    TooOpen { path: PathBuf, mode: u32 },
    #[error("couldn't read or write {path}: {why}")]
    Io { path: PathBuf, why: String },
    #[error("{path}: {why}")]
    Invalid { path: PathBuf, why: SecretsError },
}

fn io_error(path: &Path, why: &io::Error) -> FileError {
    FileError::Io {
        path: path.to_path_buf(),
        why: why.to_string(),
    }
}

/// The secrets in `path`. A file that is not there yet is no secrets (the
/// first `caldav add` makes it). One that others can read is refused.
///
/// # Errors
///
/// [`FileError`] for a file that is open to others, unreadable or not a
/// secrets file.
pub fn read_secrets(path: &Path) -> Result<Secrets, FileError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(Secrets::default()),
        Err(why) => return Err(io_error(path, &why)),
    };
    check_mode(path)?;
    Secrets::parse(&text).map_err(|why| FileError::Invalid {
        path: path.to_path_buf(),
        why,
    })
}

#[cfg(unix)]
fn check_mode(path: &Path) -> Result<(), FileError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).map_err(|why| io_error(path, &why))?.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(FileError::TooOpen {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_mode(_path: &Path) -> Result<(), FileError> {
    Ok(())
}

/// Keep `secrets` in `path`, mode 0600 from the moment it exists, whole or
/// not at all.
///
/// # Errors
///
/// [`FileError::Io`] when it can't be written.
pub fn write_secrets(path: &Path, secrets: &Secrets) -> Result<(), FileError> {
    use io::Write as _;
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(|why| io_error(path, &why))?;
    }
    let temporary = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary).map_err(|why| io_error(path, &why))?;
    file.write_all(secrets.to_text().as_bytes()).map_err(|why| io_error(path, &why))?;
    file.sync_all().map_err(|why| io_error(path, &why))?;
    fs::rename(&temporary, path).map_err(|why| io_error(path, &why))
}

/// The secrets file as a running peer holds it: read again when it changes
/// (an app password made with the peer running works at once). One that
/// can't be read keeps what was last good.
pub struct SharedSecrets {
    path: PathBuf,
    kept: Mutex<Kept>,
}

struct Kept {
    stamp: Option<Stamp>,
    secrets: Secrets,
}

impl SharedSecrets {
    /// Read the file now.
    ///
    /// # Errors
    ///
    /// [`FileError`] for a file that can't be used: the peer doesn't start
    /// with secrets it can't trust.
    pub fn open(path: &Path) -> Result<SharedSecrets, FileError> {
        let secrets = read_secrets(path)?;
        Ok(SharedSecrets {
            path: path.to_path_buf(),
            kept: Mutex::new(Kept {
                stamp: stamp(path),
                secrets,
            }),
        })
    }

    /// Secrets that are these and no file (a test; a peer with none).
    pub fn fixed(secrets: Secrets) -> SharedSecrets {
        SharedSecrets {
            path: PathBuf::new(),
            kept: Mutex::new(Kept { stamp: None, secrets }),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        // Nothing panics holding it.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The secrets as they are now.
    pub fn current(&self) -> Secrets {
        let mut kept = self.kept();
        if !self.path.as_os_str().is_empty() {
            let now = stamp(&self.path);
            if now != kept.stamp {
                // A file that can't be read leaves what was good, and is
                // tried again the next time it changes.
                if let Ok(secrets) = read_secrets(&self.path) {
                    kept.secrets = secrets;
                }
                kept.stamp = now;
            }
        }
        kept.secrets.clone()
    }
}

/// When a file was last written and how long it is: what says it changed.
type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests;
