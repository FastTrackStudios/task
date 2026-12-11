//! Walking `vault/` and `projects/` the way old Task did.
//!
//! The vault walk is old Task's (`vault` crate): it skips names that start
//! with a dot, `trash` and `Trash`, a folder with a `.fts-private` marker,
//! and a folder that holds a `project.md` (a nested shelf, read as a project
//! and not as vault pages). The projects walk reads `project.md` files up to
//! eight folders down, skipping dot folders.

use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use old_task::{Area, OldOrg, Page, Unreadable};
use time::Instant;

use crate::FolderError;

const MAX_DEPTH: usize = 8;

fn io(path: &Path, why: &std::io::Error) -> FolderError {
    FolderError::Io {
        path: path.to_path_buf(),
        why: why.to_string(),
    }
}

/// The entries of a folder, by name, so the same copy always reads the same.
fn entries(dir: &Path) -> Result<Vec<(String, PathBuf)>, FolderError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).map_err(|why| io(dir, &why))? {
        let entry = entry.map_err(|why| io(dir, &why))?;
        found.push((entry.file_name().to_string_lossy().into_owned(), entry.path()));
    }
    found.sort();
    Ok(found)
}

fn modified(path: &Path) -> Option<Instant> {
    let since = fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok().map(Instant)
}

fn is_markdown(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn page(root: &Path, path: &Path, area: Area, org: &mut OldOrg, pages: impl FnOnce(&mut OldOrg) -> &mut Vec<Page>) {
    let relative = path
        .strip_prefix(root)
        .map(|rest| {
            rest.components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    match fs::read_to_string(path) {
        Ok(text) => pages(org).push(Page {
            path: relative,
            text,
            modified: modified(path),
        }),
        Err(why) => org.unreadable.push(Unreadable {
            area,
            path: relative,
            why: why.to_string(),
        }),
    }
}

/// Every markdown page of the vault.
pub(crate) fn vault(root: &Path, org: &mut OldOrg) -> Result<(), FolderError> {
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for (name, path) in entries(&dir)? {
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let skipped = name == "trash" || name == "Trash" || path.join(".fts-private").exists() || path.join("project.md").is_file();
                if !skipped {
                    pending.push(path);
                }
            } else if is_markdown(&name) {
                page(root, &path, Area::Vault, org, |org| &mut org.vault);
            }
        }
    }
    org.vault.sort_by(|a, b| a.path.cmp(&b.path));
    org.unreadable.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(())
}

/// Every `project.md` under the projects folder.
pub(crate) fn projects(root: &Path, org: &mut OldOrg) -> Result<(), FolderError> {
    let mut pending = vec![(root.to_path_buf(), 0_usize)];
    while let Some((dir, depth)) = pending.pop() {
        for (name, path) in entries(&dir)? {
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    pending.push((path, depth + 1));
                }
            } else if name == "project.md" {
                page(root, &path, Area::Projects, org, |org| &mut org.projects);
            }
        }
    }
    org.projects.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(())
}
