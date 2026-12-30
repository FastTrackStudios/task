//! Planning and replaying an org held in memory, against the contracts' fakes.
//! Formats are the ones old Task writes; the disk-based tests with fixture
//! folders, with their file:line citations, are in `old-task-folder`.

use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use project::{ProjectId, Projects, State};
use project_fake::MemoryProjects;
use time::{FixedZones, Instant, Zone};
use timer::{For, TimerAction, Timers};
use timer_fake::MemoryTimers;
use todo::{Status, Todo, TodoAction, TodoId, Todos};
use todo_fake::MemoryTodos;

use crate::{Kind, Note, OldOrg, Options, Page, Reason, Report, Session, Sinks, plan, replay};

const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const C: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const D: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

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

/// The new Task, empty.
#[derive(Default)]
struct Stores {
    projects: MemoryProjects,
    todos: MemoryTodos,
    captures: MemoryCaptures,
    events: MemoryEvents<FixedZones>,
    timers: MemoryTimers,
}

impl Stores {
    fn import(&self, org: &OldOrg, dry_run: bool) -> Report {
        self.import_at(Instant(0), org, dry_run)
    }

    fn import_at(&self, now: Instant, org: &OldOrg, dry_run: bool) -> Report {
        let options = Options {
            zone: Zone::utc(),
            dry_run,
            now,
        };
        let sinks = Sinks {
            projects: &self.projects,
            todos: &self.todos,
            captures: &self.captures,
            events: &self.events,
            timers: &self.timers,
        };
        let report = replay(plan(org, &options, &FixedZones), &sinks, &FixedZones);
        assert!(report.is_accounted(), "{report}");
        report
    }

    fn todo(&self, id: &str) -> Todo {
        self.todos.get(TodoId(id.into())).expect("the to-do is there")
    }

    fn act(&self, action: TodoAction) {
        self.todos.execute(action).expect("allowed");
    }
}

fn import(org: &OldOrg, dry_run: bool) -> (Stores, Report) {
    let stores = Stores::default();
    let report = stores.import(org, dry_run);
    (stores, report)
}

fn vault(pages: Vec<Page>) -> OldOrg {
    OldOrg {
        vault: pages,
        ..OldOrg::default()
    }
}

/// Whether the report says this about a record.
fn says(report: &Report, id: &str, what: impl Fn(&Note) -> bool) -> bool {
    report.caveats.iter().any(|caveat| caveat.id == id && what(&caveat.note))
}

#[test]
fn an_empty_org_imports_nothing_and_says_so() {
    let (_, report) = import(&OldOrg::default(), false);
    assert_eq!(report.total_read(), 0);
}

// ── to-dos and their subtasks ───────────────────────────────────────────

/// A page whose details say who it waits on, as old Task wrote it.
fn waiting_on_sam(id: &str) -> Page {
    let mut page = task(id, "waiting", None);
    page.text.push_str("\nWaiting on Sam.\n");
    page
}

#[test]
fn an_open_parent_whose_subtasks_are_all_done_arrives_open() {
    let org = vault(vec![task(A, "open", None), task(B, "open", Some(A)), task(C, "done", Some(B))]);
    let (stores, report) = import(&org, false);
    assert_eq!(report.of(Kind::Todo).imported, 3);
    for (id, status) in [(A, Status::Open), (B, Status::Open), (C, Status::Done)] {
        assert_eq!(stores.todo(id).status, status, "{id}");
    }
    assert!(!says(&report, A, |note| matches!(note, Note::AdjustedByRules(_))), "{report}");
}

#[test]
fn a_parent_waiting_on_someone_still_waits_on_them_after_its_subtasks_are_in() {
    // The done one finishes the parent, the open one opens it again.
    let org = vault(vec![waiting_on_sam(A), task(B, "done", Some(A)), task(C, "open", Some(A))]);
    let (stores, report) = import(&org, false);
    let parent = stores.todo(A);
    assert_eq!(parent.status, Status::Waiting);
    let waiting = parent.waiting.expect("on someone");
    assert_eq!(waiting.person.name(), "Sam");
    assert_eq!(waiting.asked_on.to_string(), "2026-12-01");
    assert_eq!((stores.todo(B).status, stores.todo(C).status), (Status::Done, Status::Open));
    assert!(!says(&report, A, |note| matches!(note, Note::AdjustedByRules(_))), "{report}");
}

#[test]
fn a_finished_parent_with_an_open_subtask_is_open_and_the_report_says_so() {
    let org = vault(vec![task(A, "done", None), task(B, "open", Some(A))]);
    let (stores, report) = import(&org, false);
    assert_eq!((stores.todo(A).status, stores.todo(B).status), (Status::Open, Status::Open));
    assert!(says(&report, A, |note| matches!(note, Note::AdjustedByRules(_))), "{report}");
}

#[test]
fn a_subtask_that_comes_later_does_not_finish_or_open_a_to_do_a_person_has_since_changed() {
    let stores = Stores::default();
    stores.import(&vault(vec![task(A, "open", None), task(C, "open", None)]), false);
    stores.act(TodoAction::WaitOn {
        id: TodoId(A.into()),
        person: people::Person::named("Ana").expect("a name"),
        asked_on: "2026-12-20".parse().expect("a date"),
    });
    stores.act(TodoAction::Complete {
        id: TodoId(C.into()),
        on: "2026-12-21".parse().expect("a date"),
    });
    let (waiting, finished) = (stores.todo(A), stores.todo(C));

    let later = vault(vec![
        task(A, "open", None),
        task(B, "done", Some(A)),
        task(C, "open", None),
        task(D, "open", Some(C)),
    ]);
    let report = stores.import(&later, false);
    assert_eq!(report.of(Kind::Todo).imported, 2);
    assert_eq!(stores.todo(A), waiting, "still waiting on Ana");
    assert_eq!(stores.todo(C), finished, "still finished");
    assert_eq!(stores.todo(D).status, Status::Open);
    assert_eq!(stores.todo(D).parent, None);
    assert!(says(&report, D, |note| *note == Note::ParentFinished(C.into())), "{report}");
}

#[test]
fn parents_come_first_whatever_order_the_files_are_in_and_a_cycle_is_cut() {
    // Sorted by path, the child (`Task/aaaa...`) comes before its parent.
    let (stores, report) = import(&vault(vec![task(A, "open", Some(B)), task(B, "open", None)]), false);
    assert_eq!(report.of(Kind::Todo).imported, 2, "{report}");
    assert_eq!(stores.todo(A).parent, Some(TodoId(B.into())));

    let (_, report) = import(&vault(vec![task(A, "open", Some(B)), task(B, "open", Some(A))]), false);
    assert_eq!(
        report.of(Kind::Todo).imported,
        2,
        "both come across, one without its parent: {report}"
    );
    assert!(!report.caveats.is_empty());
}

#[test]
fn a_duplicate_id_is_skipped_and_counted() {
    let one = task(A, "open", None);
    let mut two = task(A, "open", None);
    two.path = "Other/copy.md".into();
    two.text = two.text.replace("type: task", "type: task\ntags:\n- task");
    let (_, report) = import(&vault(vec![one, two]), false);
    assert_eq!(report.of(Kind::Todo).read, 2);
    assert_eq!(report.of(Kind::Todo).imported, 1);
    assert_eq!(report.of(Kind::Todo).skipped.len(), 1);
}

/// A to-do page with these lines in its frontmatter.
fn task_with(id: &str, lines: &str) -> Page {
    page(
        &format!("Task/{id}.md"),
        &format!("---\nid: {id}\ntitle: T {id}\ntype: task\nstatus: open\n{lines}---\n"),
    )
}

#[test]
fn a_bad_parent_and_a_bad_date_are_in_the_report() {
    let org = vault(vec![
        task_with(A, "dateCreated: last week\nworkflow:\n  parent: Mix the single\n"),
        task_with(
            B,
            "dateCreated: 2026-12-01T10:00:00Z\ndue: soon\ncomplete_instances:\n- 2026-12-04\n- the week after\n",
        ),
    ]);
    let (stores, report) = import(&org, false);
    assert_eq!(stores.todo(A).parent, None);
    assert!(
        says(&report, A, |note| *note == Note::ParentUnreadable("Mix the single".into())),
        "{report}"
    );
    let bad = |field: &str, text: &str| Note::BadDate {
        field: field.into(),
        text: text.into(),
    };
    assert!(says(&report, A, |note| *note == bad("dateCreated", "last week")), "{report}");
    assert!(says(&report, B, |note| *note == bad("due", "soon")), "{report}");
    assert!(
        says(&report, B, |note| *note == bad("complete_instances", "the week after")),
        "{report}"
    );
    assert_eq!(stores.todo(B).completed.len(), 1, "the one that is a day is kept");
}

// ── projects ────────────────────────────────────────────────────────────

const ALBUM: &str = "a1a1a1a1-a1a1-4a1a-8a1a-a1a1a1a1a1a1";
const TOUR: &str = "b2b2b2b2-b2b2-4b2b-8b2b-b2b2b2b2b2b2";

fn project(id: &str, title: &str, lines: &str) -> Page {
    page(
        &format!("{title}/project.md"),
        &format!("---\nid: {id}\ntitle: {title}\ntype: project\ndateCreated: 2026-10-01T00:00:00Z\n{lines}---\n"),
    )
}

#[test]
fn a_planned_project_arrives_planned_and_a_target_that_is_no_date_is_in_the_report() {
    let org = OldOrg {
        projects: vec![
            project(ALBUM, "Album", "status: planned\ntargetDate: 2027-01-31\n"),
            project(TOUR, "Tour", "status: on_hold\ntargetDate: next spring\n"),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    let work = |id: &str| stores.projects.get(ProjectId(id.into())).expect("imported").work;
    assert_eq!(work(ALBUM).state, State::Planned);
    assert_eq!(work(ALBUM).target.map(|day| day.to_string()).as_deref(), Some("2027-01-31"));
    assert_eq!((work(TOUR).state, work(TOUR).target), (State::OnHold, None));
    assert!(!says(&report, ALBUM, |note| matches!(note, Note::UnknownStatus(_))), "{report}");
    assert!(says(&report, TOUR, |note| matches!(note, Note::BadDate { .. })), "{report}");
}

#[test]
fn a_to_do_that_links_two_projects_is_in_the_first_and_the_report_names_the_other() {
    let org = OldOrg {
        projects: vec![project(ALBUM, "Album", ""), project(TOUR, "Tour", "")],
        vault: vec![
            task_with(A, "projects:\n- '[[Album]]'\n- '[[Tour]]'\n"),
            // The id wins over a link that names another project.
            task_with(B, &format!("projectId: {ALBUM}\nprojects:\n- '[[Projects/Tour]]'\n")),
            task_with(C, &format!("projectId: {ALBUM}\nprojects:\n- '[[Album]]'\n")),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    for id in [A, B, C] {
        assert_eq!(stores.todo(id).project, Some(ProjectId(ALBUM.into())), "{id}");
    }
    assert!(
        says(&report, A, |note| *note == Note::ProjectLinkUnused("[[Tour]]".into())),
        "{report}"
    );
    assert!(
        says(&report, B, |note| *note == Note::ProjectLinkUnused("[[Projects/Tour]]".into())),
        "{report}"
    );
    assert!(
        !says(&report, C, |note| matches!(note, Note::ProjectLinkUnused(_))),
        "the same project twice is one"
    );
}

// ── time ────────────────────────────────────────────────────────────────

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

/// A session of the third of December 2026 (`06:14:31`), or of the day named.
fn session(id: &str, start: &str, end: Option<&str>) -> Session {
    let moment = |text: &str| {
        at(&if text.contains('T') {
            format!("{text}Z")
        } else {
            format!("2026-12-03T{text}Z")
        })
    };
    Session {
        id: id.into(),
        user_id: "u".into(),
        project_id: None,
        description: id.into(),
        start: moment(start),
        end: end.map(moment),
        billable: false,
        rate_cents: 0,
        currency: String::new(),
        task_note_path: String::new(),
        invoice_id: None,
        tags: Vec::new(),
    }
}

/// Seconds tracked in all, a running clock not counted.
fn tracked(stores: &Stores) -> i64 {
    let log = stores.timers.log();
    log.iter().map(|entry| entry.end.unwrap_or(entry.start).0 - entry.start.0).sum()
}

/// What the report skipped, by id.
fn skipped(report: &Report, kind: Kind, id: &str) -> Option<Reason> {
    report
        .of(kind)
        .skipped
        .into_iter()
        .find(|skipped| skipped.id == id)
        .map(|skipped| skipped.reason)
}

#[test]
fn time_that_both_timers_wrote_down_counts_once() {
    let org = OldOrg {
        sessions: vec![session("s1", "06:14:31", Some("06:32:47"))],
        vault: vec![task_with(
            A,
            "timeEntries:\n- startTime: 2026-12-03T06:17:18Z\n  endTime: 2026-12-03T07:32:59Z\n",
        )],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert_eq!(tracked(&stores), at("2026-12-03T07:32:59Z").0 - at("2026-12-03T06:14:31Z").0);
    let row = format!("inline:{A}:{}", at("2026-12-03T06:17:18Z").0);
    let entry = stores.timers.get(timer::EntryId(row.clone())).expect("the rest of the row");
    assert_eq!(entry.start, at("2026-12-03T06:32:47Z"));
    assert_eq!(entry.on, For::Todo(A.into()));
    assert!(says(&report, &row, |note| *note == Note::SharedTimeCutOut("s1".into())), "{report}");
}

#[test]
fn a_short_session_inside_a_long_one_keeps_its_time_and_the_long_one_goes_round_it() {
    let org = OldOrg {
        sessions: vec![
            session("day", "09:00:00", Some("12:00:00")),
            session("call", "10:00:00", Some("10:30:00")),
            // Inside the long one, and around the short one.
            session("copy", "09:30:00", Some("11:00:00")),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert_eq!(tracked(&stores), 3 * 3600);
    let log = stores.timers.log();
    let on_call: Vec<&timer::Entry> = log.iter().filter(|entry| entry.description == "call").collect();
    assert_eq!(on_call.len(), 1);
    assert_eq!(
        (on_call[0].start, on_call[0].end),
        (at("2026-12-03T10:00:00Z"), Some(at("2026-12-03T10:30:00Z")))
    );
    assert_eq!(report.of(Kind::TimerSession).imported, 3);

    // And once more changes nothing.
    let again = stores.import(&org, false);
    assert_eq!(again.of(Kind::TimerSession).already_there, 3);
    assert_eq!(stores.timers.log(), log);
}

#[test]
fn a_session_with_no_minute_of_its_own_is_skipped_and_the_report_says_whose_it_is() {
    let org = OldOrg {
        sessions: vec![
            session("s1", "09:00:00", Some("10:00:00")),
            session("s2", "09:00:00", Some("10:00:00")),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert_eq!(tracked(&stores), 3600);
    assert_eq!(
        skipped(&report, Kind::TimerSession, "s2"),
        Some(Reason::AlreadyCounted { by: "s1".into() })
    );
}

#[test]
fn two_people_working_at_once_both_worked() {
    let mut other = session("s2", "09:30:00", Some("10:30:00"));
    other.user_id = "v".into();
    let org = OldOrg {
        sessions: vec![session("s1", "09:00:00", Some("10:00:00")), other],
        ..OldOrg::default()
    };
    assert_eq!(tracked(&import(&org, false).0), 2 * 3600);
}

#[test]
fn a_clock_left_running_for_days_is_not_days_of_work() {
    let org = OldOrg {
        sessions: vec![session("s1", "09:00:00", Some("10:00:00"))],
        vault: vec![task_with(
            A,
            "timeEntries:\n- startTime: 2026-12-03T09:30:00Z\n  endTime: 2026-12-13T21:30:00Z\n",
        )],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert_eq!(tracked(&stores), 3600, "the hour that was worked is whole");
    let row = format!("inline:{A}:{}", at("2026-12-03T09:30:00Z").0);
    assert_eq!(
        skipped(&report, Kind::InlineTime, &row),
        Some(Reason::LeftRunning {
            from: "2026-12-03T09:30:00Z".into(),
            hours: 252
        })
    );
    assert!(report.to_string().contains("left running for 252 hours"), "{report}");
}

#[test]
fn of_several_clocks_still_running_only_the_last_one_runs_on() {
    let org = OldOrg {
        sessions: vec![
            // Forgotten: work went on for days after it.
            session("old", "2026-12-01T09:00:00", None),
            session("morning", "09:00:00", None),
            session("now", "11:00:00", None),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert!(matches!(
        skipped(&report, Kind::TimerSession, "old"),
        Some(Reason::LeftRunning { hours: 48, .. })
    ));
    assert_eq!(tracked(&stores), 2 * 3600, "the morning ended when the next one started");
    assert!(
        says(&report, "morning", |note| *note == Note::EndedByNext("now".into())),
        "{report}"
    );
    let running = stores.timers.log().running().expect("the last one runs on");
    assert_eq!(running.description, "now");

    // Work was tracked two days after it, so nobody was still at it.
    let forgotten = OldOrg {
        sessions: vec![
            session("old", "2026-12-01T09:00:00", None),
            session("s1", "09:00:00", Some("10:00:00")),
        ],
        ..OldOrg::default()
    };
    let (stores, report) = import(&forgotten, false);
    assert!(stores.timers.log().running().is_none());
    assert!(matches!(
        skipped(&report, Kind::TimerSession, "old"),
        Some(Reason::LeftRunning { .. })
    ));
}

#[test]
fn an_old_running_clock_does_not_stop_the_timer_running_in_the_new_task() {
    let stores = Stores::default();
    stores
        .timers
        .execute(TimerAction::Start {
            id: timer::EntryId("mine".into()),
            at: at("2026-12-03T08:00:00Z"),
            description: "Restring".into(),
            on: For::None,
        })
        .expect("started");
    let org = OldOrg {
        sessions: vec![session("old", "09:00:00", None)],
        ..OldOrg::default()
    };
    let report = stores.import(&org, false);
    assert_eq!(
        stores.timers.log().running().map(|entry| entry.description).as_deref(),
        Some("Restring")
    );
    assert!(
        matches!(skipped(&report, Kind::TimerSession, "old"), Some(Reason::Refused(_))),
        "{report}"
    );
}

#[test]
fn an_end_nobody_can_read_is_skipped_and_not_a_clock_still_running() {
    let org = vault(vec![task_with(
        A,
        "timeEntries:\n- startTime: 2026-07-01T10:00:00Z\n  endTime: 11am\n",
    )]);
    let (stores, report) = import(&org, false);
    assert!(stores.timers.log().is_empty());
    let skipped = &report.of(Kind::InlineTime).skipped;
    assert!(
        matches!(&skipped[..], [one] if matches!(&one.reason, Reason::BadTime { field, .. } if field == "endTime")),
        "{report}"
    );
}

#[test]
fn time_logged_to_a_project_its_to_do_is_not_in_is_in_the_report() {
    let mut logged = session("s1", "09:00:00", Some("14:00:00"));
    logged.project_id = Some(ALBUM.into());
    logged.task_note_path = format!("Task/{A}.md");
    let org = OldOrg {
        projects: vec![project(ALBUM, "Album", "")],
        vault: vec![task(A, "open", None)],
        sessions: vec![logged],
        ..OldOrg::default()
    };
    let (stores, report) = import(&org, false);
    assert_eq!(
        stores.timers.log().iter().next().map(|entry| entry.on.clone()),
        Some(For::Todo(A.into()))
    );
    assert!(
        says(&report, "s1", |note| *note == Note::TimeProjectDropped(ALBUM.into())),
        "{report}"
    );
}

#[test]
fn a_dry_run_says_the_same_of_time_and_families_as_the_real_one() {
    let org = OldOrg {
        sessions: vec![
            session("day", "09:00:00", Some("12:00:00")),
            session("call", "10:00:00", Some("10:30:00")),
            session("old", "2026-12-01T09:00:00", None),
        ],
        vault: vec![
            waiting_on_sam(A),
            task(B, "done", Some(A)),
            task(C, "done", None),
            task(D, "open", Some(C)),
        ],
        ..OldOrg::default()
    };
    let (stores, dry) = import(&org, true);
    assert!(stores.todos.list().is_empty() && stores.timers.log().is_empty());
    let (_, real) = import(&org, false);
    assert_eq!((dry.counts, dry.caveats), (real.counts, real.caveats));
}

// ── importing again ─────────────────────────────────────────────────────

fn time_of(sessions: Vec<Session>) -> OldOrg {
    OldOrg {
        sessions,
        ..OldOrg::default()
    }
}

#[test]
fn an_import_stopped_half_way_through_a_stretch_is_finished_by_the_next() {
    let stores = Stores::default();
    // The first of the two pieces of `day` was written, then the power went.
    stores.import(&time_of(vec![session("day", "09:00:00", Some("10:00:00"))]), false);
    let org = time_of(vec![
        session("day", "09:00:00", Some("12:00:00")),
        session("call", "10:00:00", Some("10:30:00")),
    ]);
    stores.import(&org, false);
    assert_eq!(tracked(&stores), 3 * 3600);
    let again = stores.import(&org, false);
    assert_eq!((tracked(&stores), again.of(Kind::TimerSession).imported), (3 * 3600, 0));
}

#[test]
fn a_forgotten_clock_given_its_real_end_and_imported_again_doubles_no_minute() {
    let org = |end: &str| {
        time_of(vec![
            session("day", "09:00:00", Some("12:00:00")),
            session("call", "10:00:00", Some(end)),
        ])
    };
    let stores = Stores::default();
    stores.import(&org("2026-12-05T10:00:00"), false);
    let rehearsed = stores.import(&org("10:30:00"), true);
    let report = stores.import(&org("10:30:00"), false);
    assert_eq!(tracked(&stores), 3 * 3600);
    for report in [&rehearsed, &report] {
        let why = skipped(report, Kind::TimerSession, "call");
        assert!(matches!(why, Some(Reason::AlreadyCounted { .. })), "{report}");
    }
}

#[test]
fn the_last_clock_of_all_left_running_for_weeks_is_not_running_now() {
    let org = time_of(vec![session("call", "2026-11-20T09:00:00", None)]);
    let stores = Stores::default();
    let report = stores.import_at(at("2026-12-29T09:00:00Z"), &org, false);
    let why = skipped(&report, Kind::TimerSession, "call");
    assert!(matches!(why, Some(Reason::LeftRunning { .. })), "{report}");
    assert_eq!(stores.timers.log().len(), 0);

    // One that has run for an hour runs on.
    stores.import_at(at("2026-11-20T10:00:00Z"), &org, false);
    assert!(stores.timers.log().running().is_some());
}

#[test]
fn a_session_of_no_length_cuts_nothing() {
    let org = time_of(vec![
        session("day", "09:00:00", Some("12:00:00")),
        session("slip", "10:00:00", Some("10:00:00")),
    ]);
    let (stores, report) = import(&org, false);
    assert_eq!(
        stores.timers.get(timer::EntryId("day".into())).and_then(|day| day.end),
        Some(at("2026-12-03T12:00:00Z"))
    );
    assert!(!says(&report, "day", |note| matches!(note, Note::SharedTimeCutOut(_))), "{report}");
}

#[test]
fn an_open_to_do_two_below_one_finished_since_does_not_open_it_again() {
    let stores = Stores::default();
    stores.import(&vault(vec![task(A, "open", None)]), false);
    stores.act(TodoAction::Complete {
        id: TodoId(A.into()),
        on: "2026-12-21".parse().expect("a date"),
    });
    let later = vault(vec![task(A, "open", None), task(B, "done", Some(A)), task(C, "open", Some(B))]);
    let report = stores.import(&later, false);
    assert_eq!(stores.todo(A).status, Status::Done);
    assert_eq!((stores.todo(C).status, stores.todo(C).parent), (Status::Open, None));
    assert!(says(&report, C, |note| *note == Note::ParentFinished(B.into())), "{report}");
}
