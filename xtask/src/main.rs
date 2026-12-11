//! `cargo xtask layout [--record | --rebuilds]`: the style guide's layout
//! check, the shared `layout` crate from architect. The plan's cap (no
//! implementation recompiles more than three crates) is the tool's own rule 8,
//! set by `impl-recompile-limit` in the root manifest.
//!
//! `cargo xtask new <kind> <name> [<area>/<feature>]`: a new crate of that
//! kind, in the folder its kind belongs in, added to the workspace.

mod new;

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const USAGE: &str = "usage: cargo xtask layout [--record | --rebuilds]
       cargo xtask new <kind> <name> [<area>/<feature>]

  contract, conformance     foundation/<name>, or features/<area>/<feature>/<name> with a feature
  library, impl, fake, ui   features/<area>/<feature>/<name>
  assembly, app             apps/<name>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = match workspace_root() {
        Ok(root) => root,
        Err(why) => {
            eprintln!("xtask: {why}");
            return ExitCode::FAILURE;
        }
    };
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["layout", rest @ ..] => layout::main(&root, &args[args.len() - rest.len()..]),
        ["new", kind, name] => report(new::create(&root, kind, name, None)),
        ["new", kind, name, feature] => report(new::create(&root, kind, name, Some(feature))),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn report(outcome: Result<String, String>) -> ExitCode {
    match outcome {
        Ok(path) => {
            println!("new: created {path} and added it to the workspace");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("new: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Found at run time, not with `env!("CARGO_MANIFEST_DIR")`: a path compiled
/// in gives every checkout its own kache key for this crate.
fn workspace_root() -> Result<PathBuf, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["locate-project", "--workspace", "--message-format", "plain"])
        .output()
        .map_err(|e| format!("running cargo locate-project: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let manifest = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    manifest
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cargo named no workspace manifest".into())
}
