//! Reading a copy of an org folder from disk, and importing it into the
//! contracts' fakes.
//!
//! The fixture folder under `tests/fixtures/org` copies the formats old Task
//! writes, each one taken from old Task's own tests or writers:
//!
//! - to-do pages: `features/task/task/src/write.rs:176-199` (a hand-written
//!   page with no blank line after the fence; details kept as written) and
//!   `features/task/task-proto/src/doc.rs:68-190` (the keys);
//! - "waiting on": `crates/ui/src/process.rs:975-990`;
//! - inline time: `features/task/task-proto/src/model.rs:505-540`;
//! - captures: `features/inbox/inbox/src/write.rs:57-77` (the round-trip
//!   item, its creator and spaced-repetition keys);
//! - events: `features/scheduling/scheduling/src/parse/cal_event.rs:67-90`
//!   (wikilink properties are links, `external_ref`, `tombstone`) and
//!   `write/cal_event.rs:80-130`.
//!
//! `timer.sqlite` is built here with the table old Task's migrations make
//! (`features/timer/timer/src/migrations.rs:100-240`, plus `invoice_id` from
//! the later migration at `:36-55`): ids as 16-byte blobs, times as RFC 3339
//! text, as SeaORM stores them on SQLite.

use std::{
    fs,
    path::{Path, PathBuf},
};

use capture::Captures;
use capture_fake::MemoryCaptures;
use event::Events;
use event_fake::MemoryEvents;
use old_task::{Kind, Missing, Options, Reason, Report, Sinks};
use project::Projects;
use project_fake::MemoryProjects;
use rusqlite::{Connection, params};
use time::{FixedZones, Zone};
use timer::Timers;
use timer_fake::MemoryTimers;
use todo::Todos;
use todo_fake::MemoryTodos;

use crate::{FolderError, import, read};

const MIX: &str = "11111111-1111-4111-8111-111111111111";
const CRESCENDUM: &str = "22222222-2222-4222-8222-222222222222";
const COMP: &str = "33333333-3333-4333-8333-333333333333";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/org")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create folder");
    for entry in fs::read_dir(from).expect("read folder") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

fn blob(uuid: &str) -> Vec<u8> {
    let hex: String = uuid.chars().filter(|c| *c != '-').collect();
    (0..16)
        .map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("hex"))
        .collect()
}

fn session_id(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

/// Old Task's tables, and a few rows.
fn write_database(path: &Path) {
    let db = Connection::open(path).expect("create database");
    db.execute_batch(
        "CREATE TABLE timer_work_sessions (
            id BLOB NOT NULL PRIMARY KEY, org_id BLOB NOT NULL, user_id BLOB NOT NULL, project_id BLOB NULL,
            project_path TEXT NOT NULL, description TEXT NOT NULL, start_time TEXT NOT NULL, end_time TEXT NULL,
            billable INTEGER NOT NULL, rate_cents INTEGER NOT NULL, currency TEXT NOT NULL, task_note_path TEXT NOT NULL,
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL, invoice_id BLOB NULL);
         CREATE TABLE timer_tags (id BLOB NOT NULL PRIMARY KEY, org_id BLOB NOT NULL, name TEXT NOT NULL, color TEXT NOT NULL,
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
         CREATE TABLE timer_work_session_tags (id BLOB NOT NULL PRIMARY KEY, work_session_id BLOB NOT NULL, tag_id BLOB NOT NULL,
            created_at TEXT NOT NULL);",
    )
    .expect("create tables");
    let org = blob("99999999-9999-4999-8999-999999999999");
    let user = blob("c0d1c0d1-c0d1-4c0d-8c0d-c0d1c0d1c0d1");
    let stamp = "2026-12-01T00:00:00.000000+00:00";
    let add = |n: u8, project: Option<&str>, description: &str, start: &str, end: Option<&str>, billable: bool, note: &str| {
        db.execute(
            "INSERT INTO timer_work_sessions VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, NULL)",
            params![
                blob(&session_id(n)),
                org,
                user,
                project.map(blob),
                description,
                start,
                end,
                i64::from(billable),
                if billable { 12000 } else { 0 },
                if billable { "USD" } else { "" },
                note,
                stamp
            ],
        )
        .expect("insert session");
    };
    add(
        1,
        Some(CRESCENDUM),
        "Mix day",
        "2026-12-03T14:00:00.123456+00:00",
        Some("2026-12-03T15:00:00.000000+00:00"),
        true,
        "Task/mix-the-single.md",
    );
    add(
        2,
        Some(CRESCENDUM),
        "Admin",
        "2026-12-05T10:00:00+00:00",
        Some("2026-12-05T11:00:00+00:00"),
        false,
        "",
    );
    add(3, None, "Still going", "2026-12-10T08:00:00+00:00", None, false, "");
    // The same stretch as the second inline entry of Task/comp-vocals.md.
    add(
        4,
        None,
        "Comping",
        "2026-12-04T10:00:00+00:00",
        Some("2026-12-04T10:45:00+00:00"),
        false,
        "Task/comp-vocals.md",
    );
    add(5, None, "Broken", "yesterday", None, false, "");
    let tag = blob("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
    db.execute(
        "INSERT INTO timer_tags VALUES (?1, ?2, 'mixing', '', ?3, ?3)",
        params![tag, org, stamp],
    )
    .expect("tag");
    db.execute(
        "INSERT INTO timer_work_session_tags VALUES (?1, ?2, ?3, ?4)",
        params![blob("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"), blob(&session_id(1)), tag, stamp],
    )
    .expect("join row");
}

/// A writable copy of the fixture, with its `timer.sqlite`.
fn org() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    copy(&fixture(), dir.path());
    write_database(&dir.path().join("timer.sqlite"));
    dir
}

#[derive(Default)]
struct Stores {
    projects: MemoryProjects,
    todos: MemoryTodos,
    captures: MemoryCaptures,
    events: MemoryEvents<FixedZones>,
    timers: MemoryTimers,
}

impl Stores {
    fn new() -> Stores {
        Stores::default()
    }

    fn sinks(&self) -> Sinks<'_> {
        Sinks {
            projects: &self.projects,
            todos: &self.todos,
            captures: &self.captures,
            events: &self.events,
            timers: &self.timers,
        }
    }

    /// How many things each store holds: projects, to-dos, captures, events, entries.
    fn sizes(&self) -> [usize; 5] {
        [
            self.projects.portfolio().len(),
            self.todos.list().len(),
            self.captures.list().len(),
            self.events.calendar().len(),
            self.timers.log().len(),
        ]
    }
}

fn run(folder: &Path, stores: &Stores, dry_run: bool) -> Report {
    let options = Options {
        zone: Zone::utc(),
        dry_run,
        now: time::Instant(0),
    };
    import(folder, &stores.sinks(), &options, &FixedZones).expect("import")
}

#[test]
fn reads_the_vault_the_way_old_task_walks_it() {
    let dir = org();
    let old = read(dir.path()).expect("read");
    let vault: Vec<&str> = old.vault.iter().map(|page| page.path.as_str()).collect();
    // No trash/, no dot folders; sorted.
    assert_eq!(
        vault,
        [
            "Notes/idea.md",
            "Records/events/Show.md",
            "Records/events/holiday.md",
            "Records/events/standup.md",
            "Records/inbox/abc-123.md",
            "Records/inbox/empty.md",
            "Records/inbox/mixed.md",
            "Task/broken.md",
            "Task/call-label.md",
            "Task/comp-vocals.md",
            "Task/done.md",
            "Task/hand.md",
            "Task/mix-the-single.md",
            "Task/tune.md",
            "Task/weekly-review.md",
        ]
    );
    let projects: Vec<&str> = old.projects.iter().map(|page| page.path.as_str()).collect();
    assert_eq!(projects, ["crescendum/project.md"]);
    assert_eq!(old.sessions.len(), 4);
    assert_eq!(old.unreadable.len(), 1, "the row whose start is not a time");
    assert!(old.missing.is_empty());
}

#[test]
fn imports_everything_and_the_counts_add_up() {
    let dir = org();
    let stores = Stores::new();
    let report = run(dir.path(), &stores, false);
    println!("{report}");

    assert!(report.is_accounted(), "{report}");
    let count = |kind| {
        let counts = report.of(kind);
        (counts.read, counts.imported, counts.already_there, counts.skipped.len())
    };
    assert_eq!(count(Kind::Project), (1, 1, 0, 0));
    // 7 to-do pages (the broken one is not one we can tell from a note): all come across.
    assert_eq!(count(Kind::Todo), (7, 7, 0, 0));
    // 3 captures, one with no words.
    assert_eq!(count(Kind::Capture), (3, 2, 0, 1));
    assert_eq!(count(Kind::Event), (3, 3, 0, 0));
    // 5 rows (one unreadable); the finished ones, the running one.
    assert_eq!(count(Kind::TimerSession), (5, 4, 0, 1));
    // 3 inline rows: one imported, one is the same stretch as a session, one is open on a done to-do.
    assert_eq!(count(Kind::InlineTime), (3, 1, 0, 2));
    assert_eq!(stores.sizes(), [1, 7, 2, 3, 5]);

    assert_eq!(report.other_pages, 1, "Notes/idea.md");
    assert_eq!(report.unread_pages.len(), 1, "Task/broken.md");
    assert_eq!(report.unread_pages[0].0, "Task/broken.md");
}

#[test]
fn the_state_matches_what_the_files_said() {
    let dir = org();
    let stores = Stores::new();
    run(dir.path(), &stores, false);

    let todos = stores.todos.list();
    let mix = todos.get(&todo::TodoId(MIX.into())).expect("mix");
    assert_eq!(mix.title, "Mix the single");
    assert_eq!(mix.priority, todo::Priority::High);
    assert_eq!(mix.due.map(|d| d.to_string()), Some("2026-12-18".into()));
    assert_eq!(mix.scheduled.map(|d| d.to_string()), Some("2026-12-14".into()));
    assert_eq!(mix.estimate, Some(time::Duration::minutes(90)));
    assert_eq!(
        mix.tags.iter().cloned().collect::<Vec<_>>(),
        ["mixing"],
        "the task marker goes, the # goes"
    );
    assert_eq!(mix.contexts.iter().cloned().collect::<Vec<_>>(), ["@studio"]);
    assert_eq!(mix.project, Some(project::ProjectId(CRESCENDUM.into())));
    assert_eq!(mix.creator.name.as_deref(), Some("Cody"));
    assert!(
        mix.notes.starts_with("## Plan"),
        "the one blank line after the fence is not part of the notes"
    );

    // Subtasks.
    let comp = todos.get(&todo::TodoId(COMP.into())).expect("comp");
    assert_eq!(comp.parent, Some(todo::TodoId(MIX.into())));
    assert_eq!(comp.status, todo::Status::Open, "in-progress is a running clock, not a status");

    // Waiting on someone.
    let call = todos
        .get(&todo::TodoId("55555555-5555-4555-8555-555555555555".into()))
        .expect("call");
    let waiting = call.waiting.as_ref().expect("waiting");
    assert_eq!(waiting.person.name(), "Sam");
    assert_eq!(waiting.asked_on.to_string(), "2026-12-05");

    // A repeating to-do keeps its rule and the instances already done.
    let weekly = todos
        .get(&todo::TodoId("66666666-6666-4666-8666-666666666666".into()))
        .expect("weekly");
    assert_eq!(
        weekly.repeat.as_ref().map(|r| r.rule_text().to_string()),
        Some("FREQ=WEEKLY;BYDAY=FR".into())
    );
    assert_eq!(weekly.completed.len(), 1);

    // A page with no id gets one from its path, the same every time.
    assert_eq!(todos.iter().filter(|t| t.title == "Hand").count(), 1);

    // Events.
    let calendar = stores.events.calendar();
    let standup = calendar.get(&event::EventId("evt-1".into())).expect("standup");
    assert!(standup.recurrence.is_some());
    assert!(matches!(standup.when, time::When::Timed { .. }));
    let holiday = calendar.get(&event::EventId("evt-holiday".into())).expect("holiday");
    assert!(matches!(holiday.when, time::When::AllDay { days: 1, .. }));
    let show = calendar.get(&event::EventId("Show".into())).expect("show");
    assert!(show.tombstone.is_some());
    assert_eq!(show.links.len(), 3, "for, venue, venue");

    // Captures: the creator, the review state, and what it became.
    let captures = stores.captures.list();
    let abc = captures.get(&capture::CaptureId("abc-123".into())).expect("abc");
    assert_eq!(abc.words, "Look into a better click track");
    assert_eq!(abc.creator.name.as_deref(), Some("Atlas"));
    let processed = captures.get(&capture::CaptureId("def-456".into())).expect("processed");
    assert_eq!(processed.status, capture::Status::Processed);

    // Time: the running one is running.
    let log = stores.timers.log();
    assert_eq!(log.running().map(|entry| entry.description), Some("Still going".to_string()));
    let on_task = log.iter().filter(|entry| entry.on == timer::For::Todo(MIX.into())).count();
    assert_eq!(on_task, 1);
}

#[test]
fn a_second_run_changes_nothing() {
    let dir = org();
    let stores = Stores::new();
    run(dir.path(), &stores, false);
    let before = (stores.sizes(), stores.todos.list(), stores.timers.log(), stores.captures.list());

    let again = run(dir.path(), &stores, false);
    assert!(again.is_accounted(), "{again}");
    for kind in Kind::ALL {
        let counts = again.of(kind);
        assert_eq!(counts.imported, 0, "{kind:?}");
    }
    assert_eq!(again.of(Kind::Todo).already_there, 7);
    assert_eq!(
        (stores.sizes(), stores.todos.list(), stores.timers.log(), stores.captures.list()),
        before
    );
}

#[test]
fn a_later_edit_in_the_new_task_survives_a_second_run() {
    let dir = org();
    let stores = Stores::new();
    run(dir.path(), &stores, false);
    stores
        .todos
        .execute(todo::TodoAction::Replace {
            todo: {
                let mut edited = stores.todos.list().get(&todo::TodoId(MIX.into())).expect("mix").clone();
                edited.title = "Mix the single (v2)".into();
                edited
            },
        })
        .expect("edit");
    run(dir.path(), &stores, false);
    let todos = stores.todos.list();
    assert_eq!(todos.get(&todo::TodoId(MIX.into())).expect("mix").title, "Mix the single (v2)");
}

#[test]
fn a_dry_run_says_what_a_real_run_does_and_writes_nothing() {
    let dir = org();
    let stores = Stores::new();
    let dry = run(dir.path(), &stores, true);
    assert_eq!(stores.sizes(), [0; 5], "nothing written");
    assert!(dry.dry_run);

    let real = run(dir.path(), &Stores::new(), false);
    for kind in Kind::ALL {
        let (a, b) = (dry.of(kind), real.of(kind));
        assert_eq!(
            (a.read, a.imported, a.already_there, a.skipped.len()),
            (b.read, b.imported, b.already_there, b.skipped.len()),
            "{kind:?}"
        );
    }
    assert_eq!(dry.losses, real.losses);
    assert_eq!(dry.caveats, real.caveats);

    // Against stores that already hold it all, a dry run says "already there".
    run(dir.path(), &stores, false);
    let again = run(dir.path(), &stores, true);
    assert_eq!(again.of(Kind::Todo).already_there, 7);
    assert_eq!(again.of(Kind::Todo).imported, 0);
}

#[test]
fn what_cannot_be_kept_is_in_the_report() {
    let dir = org();
    let report = run(dir.path(), &Stores::new(), false);
    let lost = |kind, id: &str, field: &str| {
        report
            .losses
            .iter()
            .any(|loss| loss.kind == kind && loss.id == id && loss.field == field)
    };
    assert!(lost(Kind::Todo, MIX, "milestoneId"));
    assert!(lost(Kind::Todo, COMP, "workflow.cycle"));
    assert!(lost(Kind::Project, CRESCENDUM, "priority"));
    assert!(lost(Kind::TimerSession, &session_id(1), "billable"));
    assert!(lost(Kind::TimerSession, &session_id(1), "rate_cents"));
    let skipped = &report.of(Kind::Capture).skipped;
    assert!(
        skipped.iter().any(|s| s.id == "ghi-789" && matches!(s.reason, Reason::NoWords)),
        "{skipped:?}"
    );
    let inline = &report.of(Kind::InlineTime).skipped;
    assert!(
        inline.iter().any(|s| matches!(s.reason, Reason::DuplicateOfSession { .. })),
        "{inline:?}"
    );
    assert!(inline.iter().any(|s| matches!(s.reason, Reason::OpenOnFinishedTodo)), "{inline:?}");
}

#[test]
fn a_wal_with_changes_in_it_is_refused() {
    let dir = org();
    fs::write(dir.path().join("timer.sqlite-wal"), b"not empty").expect("write wal");
    assert!(matches!(read(dir.path()), Err(FolderError::UncheckpointedWal(_))));
}

#[test]
fn missing_parts_are_named_and_a_folder_with_none_is_refused() {
    let dir = org();
    fs::remove_file(dir.path().join("timer.sqlite")).expect("remove");
    fs::remove_dir_all(dir.path().join("projects")).expect("remove");
    let old = read(dir.path()).expect("read");
    assert_eq!(old.missing, [Missing::Projects, Missing::TimerDatabase]);

    let empty = tempfile::tempdir().expect("temp dir");
    assert!(matches!(read(empty.path()), Err(FolderError::NoOrgData(_))));
    assert!(matches!(read(&empty.path().join("nope")), Err(FolderError::NotAFolder(_))));
}

#[test]
fn a_database_without_the_later_columns_or_tables_still_reads() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = Connection::open(dir.path().join("timer.sqlite")).expect("db");
    // Text ids, whole-second times, no invoice_id, no tag tables.
    db.execute_batch(
        "CREATE TABLE timer_work_sessions (id TEXT PRIMARY KEY, user_id TEXT, project_id TEXT, description TEXT,
            start_time INTEGER, end_time INTEGER, billable INTEGER, rate_cents INTEGER, currency TEXT, task_note_path TEXT);
         INSERT INTO timer_work_sessions VALUES ('s-1', 'u', NULL, 'Old row', 1780000000, 1780003600, 0, 0, '', '');",
    )
    .expect("fill");
    drop(db);
    let old = read(dir.path()).expect("read");
    assert_eq!(old.sessions.len(), 1);
    assert_eq!(old.sessions[0].id, "s-1");
    assert_eq!(old.sessions[0].end.map(|end| end.0 - old.sessions[0].start.0), Some(3600));
}
