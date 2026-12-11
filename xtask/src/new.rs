//! `cargo xtask new <kind> <name> [<area>/<feature>]`: the right kind of
//! crate, in the right folder, is the easy one to make.
//!
//! The workspace's `members` are globs over the three folders, so a new
//! crate is a member as soon as its folder exists. The one edit to the root
//! manifest is a line in `[workspace.dependencies]`, kept in order so two
//! branches that each add a crate rarely touch the same lines.

use std::{fs, path::Path};

use layout::Kind;

/// Where the root manifest lists our own crates. The list ends at the first
/// blank line after it.
const OUR_CRATES: &str = "# ── our crates";

/// Make the crate, and add it to the root manifest. Returns its folder.
pub fn create(root: &Path, kind: &str, name: &str, feature: Option<&str>) -> Result<String, String> {
    let kind = Kind::parse(kind)
        .ok_or_else(|| format!("\"{kind}\" isn't a kind: use contract, library, impl, fake, conformance, ui, assembly or app"))?;
    if kind == Kind::Conformance && !name.ends_with("-conformance") {
        return Err(format!("a suite is named for its contract: `<contract>-conformance`, not `{name}`"));
    }
    let folder = folder(kind, name, feature)?;
    let dir = root.join(&folder);
    if dir.exists() {
        return Err(format!("{folder} already exists"));
    }
    let workspace = root.join("Cargo.toml");
    let manifest = fs::read_to_string(&workspace).map_err(|e| format!("reading {}: {e}", workspace.display()))?;
    if kind == Kind::App && !manifest.contains("\ntelemetry = ") {
        return Err("an app calls the telemetry setup first, and there's no `telemetry` crate yet".into());
    }
    // Nothing depends on an app, so it needs no line.
    let updated = if kind == Kind::App {
        manifest
    } else {
        add_dependency(&manifest, name, &folder)?
    };

    for (file, text) in files(kind, name) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().expect("every file is inside the crate")).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    fs::write(&workspace, updated).map_err(|e| format!("writing {}: {e}", workspace.display()))?;
    Ok(folder)
}

/// The folder a crate of `kind` belongs in, relative to the workspace root.
fn folder(kind: Kind, name: &str, feature: Option<&str>) -> Result<String, String> {
    if !is_name(name) {
        return Err(format!(
            "\"{name}\" isn't a crate name: lower case words joined by dashes, like `audio-item-player`"
        ));
    }
    if let Some(feature) = feature {
        let parts: Vec<&str> = feature.split('/').collect();
        if parts.len() != 2 || !parts.iter().all(|p| is_name(p)) {
            return Err(format!(
                "\"{feature}\" isn't <area>/<feature>, like `project/transport` or `dsp/reverb`"
            ));
        }
    }
    match (kind, feature) {
        // A foundation contract's suite sits beside it.
        (Kind::Contract | Kind::Conformance, None) => Ok(format!("foundation/{name}")),
        (Kind::Contract | Kind::Library | Kind::Impl | Kind::Fake | Kind::Conformance | Kind::Ui, Some(feature)) => {
            Ok(format!("features/{feature}/{name}"))
        }
        (Kind::Library | Kind::Impl | Kind::Fake | Kind::Ui, None) => Err(format!(
            "a {} lives in a feature: cargo xtask new {} {name} <area>/<feature>",
            kind.name(),
            kind.name()
        )),
        (Kind::Assembly | Kind::App, None) => Ok(format!("apps/{name}")),
        (Kind::Assembly | Kind::App, Some(_)) => Err(format!("an {} lives in apps/, not in a feature", kind.name())),
        (Kind::Tool, _) => Err("xtask is the one tool".into()),
    }
}

/// Lower case letters and digits, in words joined by single dashes.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .split('-')
            .all(|word| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        && name.starts_with(|c: char| c.is_ascii_lowercase())
}

/// The new crate's files, relative to its folder.
fn files(kind: Kind, name: &str) -> Vec<(&'static str, String)> {
    let dependencies = match kind {
        Kind::App => {
            "# Where spans and metrics go: one setup function, called first in `main`.\ntelemetry = { workspace = true, features = [\"setup\"] }\n"
        }
        _ => "",
    };
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion.workspace = true\nedition.workspace = true\nrust-version.workspace = true\npublish.workspace = true\n\
         description = \"TODO: what a person would call it, in one line\"\n\n[package.metadata.style]\nkind = \"{}\"\n\n[dependencies]\n{dependencies}",
        kind.name()
    );
    let source = match kind {
        Kind::Contract => ("src/lib.rs", CONTRACT),
        Kind::Library => (
            "src/lib.rs",
            "//! TODO: what this library does. Pure code: no I/O, no service, no process-wide state.\n",
        ),
        Kind::Impl => (
            "src/lib.rs",
            "//! TODO: which contract this does the job of, and how. Only an assembly depends on it.\n",
        ),
        Kind::Fake => (
            "src/lib.rs",
            "//! TODO: which contract this fakes, in memory. It runs that contract's conformance tests.\n",
        ),
        Kind::Conformance => ("src/lib.rs", CONFORMANCE),
        Kind::Ui => (
            "src/lib.rs",
            "//! TODO: the screen for which idea. Every gesture is a pure function, tested.\n",
        ),
        Kind::Assembly => (
            "src/lib.rs",
            "//! TODO: what this builds. It names implementations and wires them: no logic.\n",
        ),
        Kind::App | Kind::Tool => ("src/main.rs", APP),
    };
    vec![("Cargo.toml", manifest), (source.0, source.1.to_string())]
}

const CONTRACT: &str = "//! TODO: what this contract is: its values, actions, the rule for each action, its errors.
#![no_std]
#![forbid(unsafe_code)]
";

/// A suite: every promise a `pub fn` taking a way to make one, and `suite!`
/// naming every one, which `cargo xtask layout` checks.
const CONFORMANCE: &str = r#"//! TODO: which contract's promises these are. Every implementation of it,
//! fakes included, runs them: `<name>::suite!(<a way to make one>)` in a test.

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {};
}
"#;

const APP: &str = r#"//! TODO: what this program is for.

use std::process::ExitCode;

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    ExitCode::SUCCESS
}
"#;

/// The root manifest with `name = { path = "<folder>" }` added to our own
/// crates, in order. A pure function, so it's tested without a file.
fn add_dependency(manifest: &str, name: &str, folder: &str) -> Result<String, String> {
    let lines: Vec<&str> = manifest.lines().collect();
    let header = lines
        .iter()
        .position(|line| line.starts_with(OUR_CRATES))
        .ok_or_else(|| format!("the root manifest has no `{OUR_CRATES}` line in [workspace.dependencies]"))?;
    let end = lines[header + 1..]
        .iter()
        .position(|line| line.trim().is_empty())
        .map_or(lines.len(), |n| header + 1 + n);
    let ours = &lines[header + 1..end];
    let key = |line: &str| line.split_once(" = ").map(|(key, _)| key.trim().to_string());
    if ours.iter().any(|line| key(line).as_deref() == Some(name)) {
        return Err(format!("the workspace already has a crate named `{name}`"));
    }
    let at = header + 1 + ours.iter().take_while(|line| key(line).is_some_and(|k| k.as_str() < name)).count();
    let entry = format!("{name} = {{ path = \"{folder}\" }}");

    let mut out: Vec<&str> = lines[..at].to_vec();
    out.push(entry.as_str());
    out.extend(&lines[at..]);
    let mut text = out.join("\n");
    if manifest.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[workspace.dependencies]\n# ── our crates: in order ──\nengine-core = { path = \"apps/engine-core\" }\ntime = { path = \"foundation/time\" }\n\n# ── outside crates ──\nzzz = \"1\"\n";

    #[test]
    fn each_kind_goes_in_its_own_folder() {
        assert_eq!(folder(Kind::Contract, "time", None).unwrap(), "foundation/time");
        assert_eq!(
            folder(Kind::Contract, "reverb-params", Some("dsp/reverb")).unwrap(),
            "features/dsp/reverb/reverb-params"
        );
        assert_eq!(
            folder(Kind::Impl, "reverb", Some("dsp/reverb")).unwrap(),
            "features/dsp/reverb/reverb"
        );
        assert_eq!(
            folder(Kind::Library, "dsp-core", Some("dsp/shared")).unwrap(),
            "features/dsp/shared/dsp-core"
        );
        assert_eq!(
            folder(Kind::Fake, "clock-fake", Some("engine/clock")).unwrap(),
            "features/engine/clock/clock-fake"
        );
        assert_eq!(
            folder(Kind::Ui, "reverb-face", Some("dsp/reverb")).unwrap(),
            "features/dsp/reverb/reverb-face"
        );
        assert_eq!(folder(Kind::Assembly, "studio-engine", None).unwrap(), "apps/studio-engine");
        assert_eq!(folder(Kind::App, "engine", None).unwrap(), "apps/engine");
    }

    #[test]
    fn a_crate_in_the_wrong_place_is_refused() {
        assert!(folder(Kind::Impl, "reverb", None).unwrap_err().contains("lives in a feature"));
        assert!(
            folder(Kind::App, "engine", Some("project/transport"))
                .unwrap_err()
                .contains("apps/")
        );
        assert!(
            folder(Kind::Impl, "reverb", Some("reverb")).is_err(),
            "a feature sits inside an area"
        );
        assert!(folder(Kind::Impl, "reverb", Some("dsp/reverb/extra")).is_err());
        assert!(folder(Kind::Tool, "xtask2", None).is_err());
    }

    #[test]
    fn names_are_lower_case_words_joined_by_dashes() {
        assert!(is_name("audio-item-player") && is_name("dmx512"));
        for bad in [
            "",
            "Reverb",
            "reverb_params",
            "-reverb",
            "reverb-",
            "re--verb",
            "2reverb",
            "dsp/reverb",
        ] {
            assert!(!is_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_new_crate_is_added_to_our_crates_in_order() {
        let updated = add_dependency(MANIFEST, "system-clock", "features/engine/clock/system-clock").unwrap();
        assert_eq!(
            updated,
            MANIFEST.replace(
                "time = ",
                "system-clock = { path = \"features/engine/clock/system-clock\" }\ntime = "
            )
        );
        let first = add_dependency(MANIFEST, "audio", "foundation/audio").unwrap();
        assert!(first.contains("in order ──\naudio = { path = \"foundation/audio\" }\nengine-core"));
        let last = add_dependency(MANIFEST, "video", "foundation/video").unwrap();
        assert!(last.contains("\nvideo = { path = \"foundation/video\" }\n\n# ── outside"));
    }

    #[test]
    fn the_first_crate_goes_under_the_header() {
        let empty = "[workspace.dependencies]\n# ── our crates ──\n\nserde = \"1\"\n";
        assert_eq!(
            add_dependency(empty, "time", "foundation/time").unwrap(),
            "[workspace.dependencies]\n# ── our crates ──\ntime = { path = \"foundation/time\" }\n\nserde = \"1\"\n"
        );
    }

    #[test]
    fn a_name_is_used_once() {
        assert!(add_dependency(MANIFEST, "time", "foundation/time").unwrap_err().contains("already"));
        assert!(add_dependency("[workspace]\n", "time", "foundation/time").is_err());
    }

    #[test]
    fn every_kind_starts_out_as_its_kind() {
        let (manifest, lib) = (files(Kind::Contract, "time")[0].1.clone(), files(Kind::Contract, "time")[1].clone());
        assert!(manifest.contains("name = \"time\"") && manifest.contains("kind = \"contract\""));
        assert_eq!(lib.0, "src/lib.rs");
        assert!(lib.1.contains("#![no_std]") && lib.1.contains("#![forbid(unsafe_code)]"));

        let app = files(Kind::App, "engine");
        assert!(app[0].1.contains("kind = \"app\"") && app[0].1.contains("features = [\"setup\"]"));
        assert_eq!(app[1].0, "src/main.rs");
        assert!(app[1].1.contains("telemetry::setup::init"));

        let suite = files(Kind::Conformance, "track-conformance");
        assert!(suite[0].1.contains("kind = \"conformance\"") && suite[1].1.contains("macro_rules! suite"));
        assert_eq!(
            folder(Kind::Conformance, "track-conformance", Some("project/tracks")).unwrap(),
            "features/project/tracks/track-conformance"
        );
        assert_eq!(
            folder(Kind::Conformance, "time-conformance", None).unwrap(),
            "foundation/time-conformance"
        );

        for kind in [Kind::Library, Kind::Impl, Kind::Fake, Kind::Conformance, Kind::Ui, Kind::Assembly] {
            let files = files(kind, "x");
            assert!(files[0].1.contains(&format!("kind = \"{}\"", kind.name())));
            assert!(!files[1].1.contains("no_std"));
        }
    }
}
