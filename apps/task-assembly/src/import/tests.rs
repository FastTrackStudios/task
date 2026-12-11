//! The importer's own fixture folder, imported into services kept in memory.

use std::path::{Path, PathBuf};

use capture::Captures;
use event::Events;
use project::Projects;
use todo::Todos;

use old_task::Kind;

use super::*;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/import/old-task/old-task-folder/tests/fixtures/org")
}

#[test]
fn the_fixture_folder_is_imported_and_every_record_is_accounted_for() {
    let services = crate::in_memory();
    let report = import_old_task(&fixture(), &services, "Europe/London", false).expect("imported");

    assert!(!report.dry_run);
    assert_eq!(report.zone, "Europe/London");
    assert!(
        report.is_accounted(),
        "read = imported + already there + skipped, for every kind:\n{report}"
    );
    for kind in [Kind::Todo, Kind::Capture, Kind::Event, Kind::Project] {
        assert!(report.of(kind).read > 0, "the fixture has {}", kind.name());
    }
    assert!(
        report.total_skipped() > 0,
        "the fixture has records that can't come across, and the report says why"
    );
    assert_eq!(services.todos.list().len(), report.of(Kind::Todo).imported);
    assert_eq!(services.captures.list().len(), report.of(Kind::Capture).imported);
    assert_eq!(services.events.calendar().iter().count(), report.of(Kind::Event).imported);
    assert_eq!(services.projects.portfolio().current().len(), report.of(Kind::Project).imported);
    assert!(
        report.to_string().contains("skipped"),
        "what is printed names what was skipped and why:\n{report}"
    );
}

#[test]
fn importing_again_changes_nothing_and_says_already_there() {
    let services = crate::in_memory();
    let first = import_old_task(&fixture(), &services, "Europe/London", false).expect("imported");
    let todos = services.todos.list();
    let second = import_old_task(&fixture(), &services, "Europe/London", false).expect("imported again");
    for kind in Kind::ALL {
        assert_eq!(second.of(kind).imported, 0, "{} was written again", kind.name());
        assert_eq!(second.of(kind).already_there, first.of(kind).imported, "{}", kind.name());
    }
    assert_eq!(services.todos.list(), todos);
}

#[test]
fn a_dry_run_gives_the_numbers_of_a_real_run_and_writes_nothing() {
    let services = crate::in_memory();
    let rehearsal = import_old_task(&fixture(), &services, "Europe/London", true).expect("rehearsed");
    assert!(rehearsal.dry_run);
    assert!(services.todos.list().is_empty());
    assert!(services.captures.list().is_empty());
    assert!(services.events.calendar().is_empty());

    let real = import_old_task(&fixture(), &services, "Europe/London", false).expect("imported");
    for kind in Kind::ALL {
        assert_eq!(rehearsal.of(kind).imported, real.of(kind).imported, "{}", kind.name());
        assert_eq!(rehearsal.of(kind).skipped, real.of(kind).skipped, "{}", kind.name());
    }
}

#[test]
fn a_zone_nobody_knows_and_a_folder_that_is_not_an_org_are_refused_before_anything_is_written() {
    let services = crate::in_memory();
    assert!(matches!(
        import_old_task(&fixture(), &services, "Mars/Olympus", false),
        Err(ImportError::UnknownZone(zone)) if zone == "Mars/Olympus"
    ));
    let empty = std::env::temp_dir().join(format!("task-import-empty-{}", std::process::id()));
    std::fs::create_dir_all(&empty).expect("a folder");
    assert!(matches!(
        import_old_task(&empty, &services, "UTC", false),
        Err(ImportError::Folder(FolderError::NoOrgData(_)))
    ));
    assert!(services.todos.list().is_empty());
}
