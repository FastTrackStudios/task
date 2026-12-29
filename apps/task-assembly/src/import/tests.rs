//! The importer's own fixture folder, imported into services kept in memory.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use capture::Captures;
use drive_documents::{
    DriveDocuments,
    fake::{FakeNode, settle},
};
use event::Events;
use project::{App, ProjectAction, Projects};
use todo::{TodoAction, Todos};

use old_task::Kind;

use super::*;
use crate::Live;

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

/// A computer of `org`, connected to `node` once the node is pumped.
fn computer(node: &FakeNode, org: &str) -> Live {
    // One folder for the whole process: the other tests' too.
    let dir = std::env::temp_dir().join(format!("task-assembly-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp folder can be made");
    drive_documents::keep_copies_in(&dir);
    let (_, transport) = node.device();
    let drive = DriveDocuments::connect_via(org, transport, None);
    let services = crate::build(Arc::new(drive.clone()));
    Live { services, drive }
}

const LONG_ENOUGH: Duration = Duration::from_secs(5);

#[test]
fn a_second_computer_that_has_not_heard_from_the_node_imports_nothing_and_says_so() {
    let node = FakeNode::new();
    let desktop = computer(&node, "import-offline");
    // Never pumped: the node doesn't answer.
    let refused = import_into_live(&fixture(), &desktop, "Europe/London", false, Duration::from_millis(20));
    assert!(matches!(refused, Err(ImportError::NotCaughtUp(_))));
    assert!(desktop.services.todos.list().is_empty());
    assert!(desktop.services.projects.portfolio().is_empty());

    let rehearsal = import_into_live(&fixture(), &desktop, "Europe/London", true, Duration::from_millis(20)).expect("rehearsed");
    assert!(rehearsal.unsure);
    assert!(rehearsal.to_string().contains("did not answer"), "{rehearsal}");
}

#[test]
fn importing_again_on_a_second_computer_keeps_what_was_changed_since_on_the_first() {
    let node = FakeNode::new();
    let laptop = computer(&node, "import-twice");
    settle(&node, &[&laptop.drive]);
    let first = import_into_live(&fixture(), &laptop, "Europe/London", false, LONG_ENOUGH).expect("imported");
    assert!(!first.unsure);
    settle(&node, &[&laptop.drive]);

    // The person goes on: a project gets another name, a to-do is finished.
    let album = laptop.services.projects.portfolio().list()[0].core.id.clone();
    let renamed = ProjectAction::Rename {
        id: album.clone(),
        name: "The record".into(),
    };
    laptop.services.projects.execute(App::Task, renamed).expect("renamed");
    let open = laptop.services.todos.list();
    let tune = open
        .iter()
        .find(|todo| todo.title == "Tune the chorus")
        .expect("imported")
        .id
        .clone();
    let finish = TodoAction::Complete {
        id: tune.clone(),
        on: "2026-12-29".parse().expect("a date"),
    };
    laptop.services.todos.execute(finish).expect("finished");

    let desktop = computer(&node, "import-twice");
    settle(&node, &[&laptop.drive, &desktop.drive]);
    let second = import_into_live(&fixture(), &desktop, "Europe/London", false, LONG_ENOUGH).expect("imported again");
    settle(&node, &[&laptop.drive, &desktop.drive]);
    for kind in Kind::ALL {
        assert_eq!(second.of(kind).imported, 0, "{} was written again", kind.name());
    }
    for each in [&laptop, &desktop] {
        assert_eq!(
            each.services.projects.get(album.clone()).expect("the project").core.name,
            "The record"
        );
        let todo = each.services.todos.get(tune.clone()).expect("the to-do");
        assert_eq!(todo.status, todo::Status::Done);
    }
}
