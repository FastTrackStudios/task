//! Planning and replaying an org held in memory, against the contracts' fakes.
//! Formats are the ones old Task writes; the disk-based tests with fixture
//! folders, with their file:line citations, are in `old-task-folder`.

use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use project_fake::MemoryProjects;
use time::{FixedZones, Zone};
use timer_fake::MemoryTimers;
use todo::Todos;
use todo_fake::MemoryTodos;

use crate::{Kind, Note, OldOrg, Options, Page, Sinks, plan, replay};

const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn page(path: &str, text: &str) -> Page {
    Page {
        path: path.into(),
        text: text.into(),
        modified: None,
    }
}

fn task(id: &str, status: &str, parent: Option<&str>) -> Page {
    let workflow = parent.map(|parent| format!("workflow:\n  parent: {parent}\n")).unwrap_or_default();
    page(
        &format!("Task/{id}.md"),
        &format!("---\nid: {id}\ntitle: T {id}\ntype: task\nstatus: {status}\ndateCreated: 2026-12-01T10:00:00Z\n{workflow}---\n"),
    )
}

fn import(org: &OldOrg, todos: &MemoryTodos, dry_run: bool) -> crate::Report {
    let options = Options {
        zone: Zone::utc(),
        dry_run,
    };
    let (projects, captures, events, timers) = (
        MemoryProjects::new(),
        MemoryCaptures::new(),
        MemoryEvents::new(),
        MemoryTimers::new(),
    );
    let sinks = Sinks {
        projects: &projects,
        todos,
        captures: &captures,
        events: &events,
        timers: &timers,
    };
    replay(plan(org, &options, &FixedZones), &sinks, &FixedZones)
}

#[test]
fn an_empty_org_imports_nothing_and_says_so() {
    let report = import(&OldOrg::default(), &MemoryTodos::new(), false);
    assert_eq!(report.total_read(), 0);
    assert!(report.is_accounted());
}

#[test]
fn the_rules_of_the_new_to_do_list_are_reported_when_they_change_a_to_do() {
    // The parent is done with its only child still open: the new list opens the parent.
    let org = OldOrg {
        vault: vec![task(A, "done", None), task(B, "open", Some(A))],
        ..OldOrg::default()
    };
    let todos = MemoryTodos::new();
    let report = import(&org, &todos, false);
    assert!(report.is_accounted(), "{report}");
    assert_eq!(report.of(Kind::Todo).imported, 2);
    let parent = todos.list().get(&todo::TodoId(A.into())).expect("parent").clone();
    assert_eq!(parent.status, todo::Status::Open);
    assert!(
        report
            .caveats
            .iter()
            .any(|caveat| caveat.id == A && matches!(caveat.note, Note::AdjustedByRules(_))),
        "{report}"
    );
}

#[test]
fn an_old_parent_left_open_over_a_done_subtask_is_still_open() {
    let org = OldOrg {
        vault: vec![task(A, "open", None), task(B, "done", Some(A))],
        ..OldOrg::default()
    };
    let todos = MemoryTodos::new();
    let report = import(&org, &todos, false);
    assert_eq!(
        todos.list().get(&todo::TodoId(A.into())).expect("parent").status,
        todo::Status::Open
    );
    assert!(
        !report.caveats.iter().any(|caveat| matches!(caveat.note, Note::AdjustedByRules(_))),
        "{report}"
    );
}

#[test]
fn parents_come_first_whatever_order_the_files_are_in_and_a_cycle_is_cut() {
    // Sorted by path, the child (`Task/aaaa...`) comes before its parent.
    let org = OldOrg {
        vault: vec![task(A, "open", Some(B)), task(B, "open", None)],
        ..OldOrg::default()
    };
    let todos = MemoryTodos::new();
    let report = import(&org, &todos, false);
    assert_eq!(report.of(Kind::Todo).imported, 2, "{report}");
    assert_eq!(
        todos.list().get(&todo::TodoId(A.into())).expect("child").parent,
        Some(todo::TodoId(B.into()))
    );

    let cycle = OldOrg {
        vault: vec![task(A, "open", Some(B)), task(B, "open", Some(A))],
        ..OldOrg::default()
    };
    let todos = MemoryTodos::new();
    let report = import(&cycle, &todos, false);
    assert_eq!(
        report.of(Kind::Todo).imported,
        2,
        "both come across, one without its parent: {report}"
    );
    assert!(!report.caveats.is_empty());
    assert!(report.is_accounted());
}

#[test]
fn a_duplicate_id_is_skipped_and_counted() {
    let one = task(A, "open", None);
    let mut two = task(A, "open", None);
    two.path = "Other/copy.md".into();
    two.text = two.text.replace("type: task", "type: task\ntags:\n- task");
    let org = OldOrg {
        vault: vec![one, two],
        ..OldOrg::default()
    };
    let report = import(&org, &MemoryTodos::new(), false);
    assert_eq!(report.of(Kind::Todo).read, 2);
    assert_eq!(report.of(Kind::Todo).imported, 1);
    assert_eq!(report.of(Kind::Todo).skipped.len(), 1);
    assert!(report.is_accounted());
}
