//! The page's rules, and the page rendered against the fakes.

use std::sync::Arc;

use event::{Calendar, Event as Meeting, EventAction, Events as _, Recurrence};
use event_fake::MemoryEvents;
use kit::{Device, KitProvider};
use link::Link;
use project::{Portfolio, ProjectAction, State};
use project_fake::MemoryProjects;
use time::{Date, FixedZones, Instant, When, Zone, Zoned};
use timer::{Entry, EntryId, For, TimerAction, TimerLog};
use timer_fake::MemoryTimers;
use todo::{Anchor, Priority, Repeat, Status, Todo, TodoAction, TodoList};
use todo_fake::MemoryTodos;

use super::*;
use crate::plan::{
    Clocked, Day, Line, Listed, Naming, One, Tally, Tint, clock_pressed, coming, created, dated, dates_words, day_words, filed, left_open,
    link_target, listed, name_of, one, picked_day, progress_words, read, removal_words, stand_in, stated, ticked, tint_of, understood,
    unfiled, week_words,
};

/// A Friday.
const NOW: &str = "2026-12-11T17:07:00Z";
const TODAY: &str = "2026-12-11";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn today() -> Date {
    day(TODAY)
}

fn pid(id: &str) -> ProjectId {
    ProjectId(id.to_string())
}

fn tid(id: &str) -> TodoId {
    TodoId(id.to_string())
}

/// A to-do of the project `p`.
fn todo(id: &str, title: &str) -> Todo {
    let mut todo = Todo::new(id, title, at(NOW));
    todo.project = Some(pid("p"));
    todo
}

fn due(id: &str, title: &str, on: &str) -> Todo {
    let mut todo = todo(id, title);
    todo.due = Some(day(on));
    todo
}

fn done(id: &str, title: &str) -> Todo {
    let mut todo = todo(id, title);
    todo.status = Status::Done;
    todo.completed_on = Some(day("2026-12-01"));
    todo
}

fn under(parent: &str, todo: Todo) -> Todo {
    Todo {
        parent: Some(tid(parent)),
        ..todo
    }
}

fn of(project: &str, todo: Todo) -> Todo {
    Todo {
        project: Some(pid(project)),
        ..todo
    }
}

fn all(actions: &[ProjectAction]) -> Portfolio {
    actions.iter().fold(Portfolio::new(), |portfolio, action| {
        portfolio.apply(App::Task, action).expect("a project action")
    })
}

fn made(id: &str, name: &str) -> ProjectAction {
    created(&pid(id), name, at(NOW)).expect("a name")
}

fn put(id: &str, state: State) -> ProjectAction {
    ProjectAction::SetState { id: pid(id), state }
}

fn aimed(id: &str, target: &str) -> ProjectAction {
    ProjectAction::SetDates {
        id: pid(id),
        start: None,
        target: Some(day(target)),
    }
}

fn stores(actions: &[ProjectAction], todos: Vec<Todo>, entries: Vec<Entry>) -> Stores {
    Stores {
        portfolio: all(actions),
        todos: TodoList::from_todos(todos),
        log: TimerLog::from_entries(entries),
    }
}

fn entry(id: &str, start: &str, end: Option<&str>, on: For) -> Entry {
    Entry {
        id: EntryId(id.to_string()),
        start: at(start),
        end: end.map(at),
        description: String::new(),
        on,
        clocked: None,
        project: None,
    }
}

fn look(stores: &Stores) -> One {
    one(stores, &pid("p"), today(), &Zone::utc(), &FixedZones).expect("the project")
}

/// Rows as "title", with a dash for each step under a parent.
fn read_rows(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|line| format!("{}{}", "-".repeat(usize::from(line.depth)), line.title))
        .collect()
}

fn names(listed: &Listed) -> Vec<(&'static str, Vec<&str>)> {
    listed
        .shelves
        .iter()
        .map(|(shelf, rows)| (shelf.label(), rows.iter().map(|row| row.name.as_str()).collect()))
        .collect()
}

// ── The list ────────────────────────────────────────────────────────────

#[test]
fn the_most_late_leads_then_the_nearest_target_then_the_name() {
    let stores = stores(
        &[
            made("a", "allotment"),
            made("b", "Bathroom"),
            made("c", "Choir website"),
            aimed("c", "2027-03-01"),
            made("d", "Spring concert"),
            aimed("d", "2027-01-15"),
            made("e", "Kitchen"),
            made("f", "Van"),
            put("f", State::OnHold),
            made("j", "Shed"),
            put("j", State::Planned),
            made("g", "Old site"),
            put("g", State::Stale),
            made("h", "Zine"),
            put("h", State::Done),
            made("i", "Boat"),
            put("i", State::Cancelled),
        ],
        vec![
            of("e", due("1", "Ring the plumber", "2026-12-09")),
            of("e", due("2", "Pay the deposit", "2026-12-10")),
            of("b", due("3", "Measure", "2026-12-10")),
            of("a", due("4", "Order seed", TODAY)),
        ],
        Vec::new(),
    );
    assert_eq!(
        names(&listed(&stores, today())),
        [
            (
                "Active",
                vec!["Kitchen", "Bathroom", "Spring concert", "Choir website", "allotment"]
            ),
            ("Planned", vec!["Shed"]),
            ("On hold", vec!["Van"]),
            ("Stale", vec!["Old site"]),
            ("Finished", vec!["Boat", "Zine"]),
        ]
    );
}

#[test]
fn a_row_says_how_far_it_is_what_is_next_and_what_is_late() {
    let stores = stores(
        &[made("p", "Spring concert"), aimed("p", "2027-01-15")],
        vec![
            done("1", "Book the hall"),
            due("2", "Print the programme", "2026-12-12"),
            due("3", "Send the folders", "2026-12-10"),
            todo("4", "Order more folders"),
        ],
        Vec::new(),
    );
    let listed = listed(&stores, today());
    let row = &listed.shelves[0].1[0];
    assert_eq!(row.under.as_deref(), Some("Send the folders"));
    assert_eq!(row.late.as_deref(), Some("1 late"));
    assert_eq!(row.target, Some(("Jan 15".to_string(), false)));
    assert_eq!((row.percent, row.open), (25, 3));
}

#[test]
fn what_is_next_follows_the_to_do_lists_order() {
    let mut urgent = todo("1", "Urgent, no date");
    urgent.priority = Priority::Critical;
    let mut high = due("2", "Today and high", TODAY);
    high.priority = Priority::High;
    let todos = vec![urgent, high, due("3", "Today", TODAY), todo("4", "Someday")];
    let next = |todos: Vec<Todo>| {
        let listed = listed(&stores(&[made("p", "P")], todos, Vec::new()), today());
        listed.shelves[0].1[0].under.clone()
    };
    assert_eq!(next(todos.clone()).as_deref(), Some("Today and high"));
    assert_eq!(next(vec![todos[0].clone(), todos[3].clone()]).as_deref(), Some("Urgent, no date"));
    assert_eq!(next(vec![done("5", "Done")]), None);
}

#[test]
fn a_finished_project_is_not_late() {
    let stores = stores(
        &[made("p", "P"), aimed("p", "2026-12-01"), put("p", State::Done)],
        vec![due("1", "Left over", "2026-12-01")],
        Vec::new(),
    );
    let listed = listed(&stores, today());
    let row = &listed.shelves[0].1[0];
    assert_eq!((row.late.clone(), row.target.clone(), row.under.clone()), (None, None, None));
    assert_eq!(row.tint, Tint::Quiet);
}

#[test]
fn the_project_beside_the_list_stays_while_there_is_one() {
    let all = stores(&[made("a", "A"), made("b", "B")], Vec::new(), Vec::new());
    let list = listed(&all, today());
    assert_eq!(stand_in(None, &list), Some(pid("a")));
    assert_eq!(stand_in(Some(&pid("b")), &list), Some(pid("b")));
    assert_eq!(stand_in(Some(&pid("gone")), &list), Some(pid("a")));
    assert_eq!(stand_in(Some(&pid("a")), &Listed::default()), None);
}

#[test]
fn a_colour_is_the_projects_own() {
    let colours: Vec<Tint> = (0..40).map(|n| tint_of(&pid(&format!("project-{n}")), State::Active)).collect();
    assert_eq!(colours[3], tint_of(&pid("project-3"), State::Active), "the same every time");
    assert!(!colours.contains(&Tint::Quiet));
    let used = |tint: Tint| colours.contains(&tint);
    assert!(
        used(Tint::Violet) && used(Tint::Amber) && used(Tint::Sky),
        "they are spread: {colours:?}"
    );
    assert_eq!(tint_of(&pid("project-3"), State::OnHold), Tint::Quiet);
}

// ── How far it is ───────────────────────────────────────────────────────

#[test]
fn progress_counts_all_but_the_cancelled() {
    let mut cancelled = due("4", "Not after all", "2026-12-01");
    cancelled.status = Status::Cancelled;
    let todos = [done("1", "A"), due("2", "B", "2026-12-10"), due("3", "C", TODAY), cancelled];
    let tally = Tally::of(&todos.iter().collect::<Vec<_>>(), today());
    assert_eq!(tally, Tally { done: 1, all: 3, late: 1 });
    assert_eq!((tally.open(), tally.percent()), (2, 33));
    assert_eq!(progress_words(tally, None), "1 of 3 done");
}

#[test]
fn the_bar_is_full_only_when_everything_is_done() {
    let percent = |done, all| Tally { done, all, late: 0 }.percent();
    assert_eq!(percent(0, 0), 0);
    assert_eq!(percent(0, 9), 0);
    assert_eq!(percent(1, 400), 1);
    assert_eq!(percent(399, 400), 99);
    assert_eq!(percent(400, 400), 100);
}

#[test]
fn days_read_as_people_say_them() {
    let words = |text: &str| day_words(day(text), today());
    assert_eq!(words("2026-12-10"), "Yesterday");
    assert_eq!(words("2026-12-11"), "Today");
    assert_eq!(words("2026-12-12"), "Tomorrow");
    assert_eq!(words("2026-12-15"), "Tue");
    assert_eq!(words("2027-01-15"), "Jan 15");
    assert_eq!(words("2028-01-15"), "Jan 15, 2028");
    assert_eq!(dates_words(None, None, today()).0, "Dates");
    assert_eq!(dates_words(Some(day("2027-01-03")), None, today()).0, "From Jan 3");
    assert_eq!(dates_words(None, Some(day("2026-12-10")), today()), ("Yesterday".to_string(), true));
}

#[test]
fn the_week_is_the_projects_and_its_to_dos_since_monday() {
    let project = || For::Project("p".to_string());
    let stores = stores(
        &[made("p", "P")],
        vec![todo("t", "T"), of("other", todo("x", "X"))],
        vec![
            // An hour of it before Monday, an hour after.
            entry("1", "2026-12-06T23:00:00Z", Some("2026-12-07T01:00:00Z"), project()),
            entry(
                "2",
                "2026-12-08T10:00:00Z",
                Some("2026-12-08T10:40:00Z"),
                For::Todo("t".to_string()),
            ),
            entry(
                "3",
                "2026-12-08T12:00:00Z",
                Some("2026-12-08T13:00:00Z"),
                For::Todo("x".to_string()),
            ),
            entry("4", "2026-12-11T17:00:00Z", None, project()),
        ],
    );
    let head = look(&stores).head;
    assert_eq!(head.clock, Some(at("2026-12-11T17:00:00Z")));
    assert_eq!(
        head.week,
        Clocked {
            banked: 6000,
            since: head.clock
        }
    );
    assert_eq!(week_words(head.week.seconds(at(NOW))).as_deref(), Some("1h 47m this week"));
    assert_eq!(week_words(59), None);
}

// ── One project ─────────────────────────────────────────────────────────

#[test]
fn to_dos_stand_in_next_anytime_and_done() {
    let mut high = todo("h", "Urgent");
    high.priority = Priority::High;
    let one = look(&stores(
        &[made("p", "P")],
        vec![
            todo("a", "Someday"),
            high,
            due("b", "Tomorrow", "2026-12-12"),
            due("c", "Late", "2026-12-09"),
            done("d", "Finished"),
            of("q", due("e", "Elsewhere", TODAY)),
        ],
        Vec::new(),
    ));
    assert_eq!(read_rows(&one.next), ["Late", "Tomorrow", "Urgent"]);
    assert_eq!(read_rows(&one.anytime), ["Someday"]);
    assert_eq!(read_rows(&one.done), ["Finished"]);
    assert_eq!(one.next[0].due, Some(("Dec 9".to_string(), true)));
}

#[test]
fn a_family_stays_together_all_the_way_down() {
    // The subtasks name no project of their own: they are where the parent is.
    let loose = |id: &str, title: &str| Todo::new(id, title, at(NOW));
    let mut proof = loose("proof", "Proof the names");
    proof.due = Some(day("2026-12-10"));
    let mut paper = loose("paper", "Choose the paper");
    paper.status = Status::Done;
    let one = look(&stores(
        &[made("p", "P")],
        vec![
            due("tuner", "Book the tuner", TODAY),
            todo("print", "Print the programme"),
            under("print", paper),
            under("print", proof),
            under("proof", loose("choir", "Ask the choir")),
        ],
        Vec::new(),
    ));
    // Its late part puts the whole of it first.
    assert_eq!(
        read_rows(&one.next),
        [
            "Print the programme",
            "-Proof the names",
            "--Ask the choir",
            "-Choose the paper",
            "Book the tuner"
        ]
    );
    assert_eq!(one.head.tally, Tally { done: 1, all: 5, late: 1 });
}

#[test]
fn no_to_do_is_lost_or_hidden() {
    let one = look(&stores(
        &[made("p", "P")],
        vec![
            // Two devices put them under each other.
            under("b", todo("a", "A")),
            under("a", todo("b", "B")),
            // Opened again under a parent that is done.
            done("c", "C"),
            under("c", todo("d", "D")),
            // Under one that is gone.
            under("gone", todo("e", "E")),
        ],
        Vec::new(),
    ));
    assert_eq!(read_rows(&one.anytime), ["A", "-B", "C", "-D", "E"]);
    assert!(one.done.is_empty());
}

#[test]
fn there_is_no_page_of_a_project_that_is_not() {
    let stores = stores(&[made("a", "A")], Vec::new(), Vec::new());
    assert_eq!(one(&stores, &pid("p"), today(), &Zone::utc(), &FixedZones), None);
}

#[test]
fn a_hundred_and_twenty_are_all_there() {
    let todos = (0..120).map(|n| todo(&format!("t{n:03}"), &format!("Part {n:03}"))).collect();
    let one = look(&stores(&[made("p", "P")], todos, Vec::new()));
    assert_eq!(one.anytime.len(), 120);
    assert_eq!(one.anytime[119].title, "Part 119");
}

// ── In the calendar ─────────────────────────────────────────────────────

fn meeting(id: &str, title: &str, start: &str, end: &str) -> Meeting {
    let when = When::timed(Zoned::utc(at(start)), Zoned::utc(at(end))).expect("forwards");
    Meeting::new(id, title, when)
}

fn linked(event: Meeting) -> Meeting {
    Meeting {
        links: vec![Link::to(&link_target(&pid("p"))).expect("a link")],
        ..event
    }
}

#[test]
fn a_projects_events_are_the_ones_linked_to_it() {
    let mut rehearsal = linked(meeting("r", "Rehearsal", "2026-12-03T19:00:00Z", "2026-12-03T21:00:00Z"));
    rehearsal.recurrence = Some(Recurrence::new("FREQ=WEEKLY;COUNT=3"));
    let trip = linked(Meeting::new(
        "t",
        "Trip",
        When::AllDay {
            first: day("2026-12-12"),
            days: 2,
        },
    ));
    let calendar = Calendar::from_events([
        rehearsal,
        trip,
        linked(meeting("past", "Audition", "2026-12-01T19:00:00Z", "2026-12-01T21:00:00Z")),
        meeting("other", "Dentist", "2026-12-14T09:00:00Z", "2026-12-14T09:30:00Z"),
    ]);
    let shown: Vec<(String, String)> = coming(&calendar, &pid("p"), at(NOW), &Zone::utc(), &FixedZones)
        .into_iter()
        .map(|event| (event.title, event.at))
        .collect();
    let row = |title: &str, at: &str| (title.to_string(), at.to_string());
    assert_eq!(
        shown,
        [
            row("Trip", "Tomorrow to Sun, Dec 13"),
            row("Rehearsal", "Thu, Dec 17, 7 PM to 9 PM · weekly"),
        ]
    );
    assert!(coming(&calendar, &pid("q"), at(NOW), &Zone::utc(), &FixedZones).is_empty());
}

// ── What a gesture sends ────────────────────────────────────────────────

#[test]
fn a_name_of_nothing_makes_nothing() {
    assert_eq!(created(&pid("x"), "", at(NOW)), None);
    assert_eq!(created(&pid("x"), " \n ", at(NOW)), None);
    assert_eq!(name_of("  Spring\nconcert "), Some("Spring concert".to_string()));
    let Some(ProjectAction::Create { id, name, created, .. }) = created(&pid("x"), " Kitchen ", at(NOW)) else {
        panic!("a project");
    };
    assert_eq!((id, name.as_str(), created), (pid("x"), "Kitchen", at(NOW).0 * 1000));
}

#[test]
fn a_name_is_saved_once_and_never_emptied() {
    let mut naming = Naming::new("Kitchen");
    assert_eq!(naming.take(), None, "nothing typed");
    naming.write("New  kitchen ".to_string());
    assert_eq!(naming.take(), Some("New kitchen".to_string()));
    assert_eq!(naming.take(), None, "leaving after Enter saves it no second time");
    naming.write("  ".to_string());
    assert_eq!((naming.take(), naming.text()), (None, "New kitchen"));
    naming.write("Oops".to_string());
    naming.put_back("New kitchen");
    assert_eq!((naming.take(), naming.text()), (None, "New kitchen"));
}

#[test]
fn a_name_from_elsewhere_leaves_typing_alone() {
    let mut naming = Naming::new("Kitchen");
    assert!(naming.hear("Bathroom"), "nobody typed, so it shows");
    naming.write("Bath".to_string());
    assert!(!naming.hear("Garden"));
    assert_eq!(naming.text(), "Bath");
    // The store saying what was just saved changes nothing.
    naming.write("Shed".to_string());
    assert_eq!(naming.take(), Some("Shed".to_string()));
    assert!(!naming.hear("Garden"), "the same news as before");
    naming.hear("Shed");
    assert_eq!((naming.text(), naming.saved()), ("Shed", "Shed"));
}

#[test]
fn finishing_keeps_what_is_open_and_says_so() {
    let head = look(&stores(
        &[made("p", "P")],
        vec![done("1", "A"), todo("2", "B"), todo("3", "C")],
        Vec::new(),
    ))
    .head;
    assert_eq!(stated(&head, State::Active), None, "it is there already");
    assert_eq!(stated(&head, State::Done), Some(put("p", State::Done)));
    assert_eq!(left_open(&head, State::Done).as_deref(), Some("2 to-dos still open"));
    assert_eq!(left_open(&head, State::OnHold), None);
}

#[test]
fn setting_one_day_keeps_the_other() {
    let head = look(&stores(&[made("p", "P"), aimed("p", "2027-01-15")], Vec::new(), Vec::new())).head;
    let start = Some(day("2026-12-20"));
    assert_eq!(
        dated(&head, Day::Start, start),
        Some(ProjectAction::SetDates {
            id: pid("p"),
            start,
            target: Some(day("2027-01-15"))
        })
    );
    assert_eq!(
        dated(&head, Day::Target, None),
        Some(ProjectAction::SetDates {
            id: pid("p"),
            start: None,
            target: None
        })
    );
    assert_eq!(dated(&head, Day::Target, head.target), None);
}

#[test]
fn a_date_half_typed_is_none() {
    assert_eq!(picked_day("2027-01-15"), Some(Some(day("2027-01-15"))));
    assert_eq!(picked_day(""), Some(None));
    assert_eq!(picked_day("0002-01-15"), None);
}

#[test]
fn the_clock_stops_its_own_and_switches_from_another() {
    let press = |running: Option<&Entry>| clock_pressed(&pid("p"), "Kitchen", running, "new".to_string(), at(NOW));
    let start = TimerAction::Switch {
        id: EntryId("new".to_string()),
        at: at(NOW),
        description: "Kitchen".to_string(),
        on: For::Project("p".to_string()),
    };
    assert_eq!(press(None), start);
    let other = entry("1", "2026-12-11T16:00:00Z", None, For::Project("q".to_string()));
    assert_eq!(press(Some(&other)), start);
    let own = entry("1", "2026-12-11T16:00:00Z", None, For::Project("p".to_string()));
    let on = Some(For::Project("p".to_string()));
    let stop = |at| TimerAction::Stop {
        at,
        id: None,
        on: on.clone(),
    };
    assert_eq!(press(Some(&own)), stop(at(NOW)));
    // The clock was set back since: it still stops, at the moment it began.
    let ahead = entry("1", "2026-12-11T18:00:00Z", None, For::Project("p".to_string()));
    assert_eq!(press(Some(&ahead)), stop(at("2026-12-11T18:00:00Z")));
}

#[test]
fn a_removed_project_leaves_its_to_dos() {
    let todos = TodoList::from_todos([todo("1", "A"), of("q", todo("2", "B")), done("3", "C")]);
    let actions = unfiled(&todos, &pid("p"));
    assert_eq!(actions.len(), 2);
    let after = actions.iter().fold(todos, |todos, action| todos.apply(action).expect("unfiled"));
    assert_eq!(after.len(), 3);
    assert_eq!(after.get(&tid("1")).and_then(|todo| todo.project.clone()), None);
    assert_eq!(after.get(&tid("2")).and_then(|todo| todo.project.clone()), Some(pid("q")));
    assert_eq!(removal_words(1), "Remove this project? Its to-do stays.");
}

#[test]
fn the_add_line_reads_words_and_files_here() {
    let environment = Environment::fixed(at(NOW));
    let wall = environment.zoned_now().local();
    let draft = read("Print the programme tomorrow at 3pm !high +shed", wall);
    let made = draft.todo("n", at(NOW), Creator::nobody(), &[]);
    let placed = draft.placed(wall.date, &environment.zone(), &environment);
    let todo = filed(made, &pid("p"), placed);
    assert_eq!(todo.title, "Print the programme +shed", "no word is lost");
    assert_eq!(todo.project, Some(pid("p")));
    assert_eq!((todo.due, todo.priority), (Some(day("2026-12-12")), Priority::High));
    assert_eq!(todo.placed.map(|placed| placed.start.instant), Some(at("2026-12-12T15:00:00Z")));
    assert_eq!(understood(&draft, today()), ["Tomorrow, 3 PM", "High"]);
    assert!(understood(&read("Order folders", wall), today()).is_empty());
}

#[test]
fn a_tick_stops_the_clock_and_can_be_taken_back() {
    let todos = TodoList::from_todos([todo("a", "Print"), under("a", todo("b", "Proof"))]);
    let running = entry("1", "2026-12-11T17:00:00Z", None, For::Todo("a".to_string()));
    let tick = ticked(&todos, &tid("a"), Some(&running), today(), at(NOW)).expect("a to-do");
    assert_eq!(
        tick.stop,
        Some(TimerAction::Stop {
            at: at(NOW),
            id: None,
            on: Some(For::Todo("a".to_string())),
        })
    );
    assert_eq!(tick.action, TodoAction::Complete { id: tid("a"), on: today() });
    assert_eq!(tick.said, Some(("Completed: Print".to_string(), None)));
    let after = todos.apply(&tick.action).expect("completed");
    let back = after.apply(&tick.back.expect("a way back")).expect("undone");
    assert_eq!(back, todos, "its subtasks too");
    assert_eq!(ticked(&todos, &tid("gone"), None, today(), at(NOW)), None);
}

#[test]
fn opening_one_again_says_nothing_and_a_repeat_says_when() {
    let mut weekly = due("w", "Rehearse", TODAY);
    weekly.repeat = Some(Repeat::new("FREQ=WEEKLY", Anchor::Scheduled).expect("a rule"));
    let todos = TodoList::from_todos([done("d", "Done"), weekly]);
    let tick = |id: &str| ticked(&todos, &tid(id), None, today(), at(NOW)).expect("a to-do");
    assert_eq!(tick("d").action, TodoAction::Reopen { id: tid("d") });
    assert_eq!(tick("d").said, None);
    assert_eq!(
        tick("w").said,
        Some(("Completed: Rehearse".to_string(), Some("Next one Dec 18".to_string())))
    );
}

// ── The page ────────────────────────────────────────────────────────────

struct Fakes {
    projects: Arc<MemoryProjects>,
    todos: Arc<MemoryTodos>,
    timers: Arc<MemoryTimers>,
    services: ProjectServices,
}

fn fakes() -> Fakes {
    let (projects, todos, timers) = (
        Arc::new(MemoryProjects::new()),
        Arc::new(MemoryTodos::new()),
        Arc::new(MemoryTimers::new()),
    );
    let services = ProjectServices {
        projects: projects.clone(),
        todos: todos.clone(),
        events: Arc::new(MemoryEvents::new()),
        timers: timers.clone(),
        me: Creator::nobody(),
    };
    Fakes {
        projects,
        todos,
        timers,
        services,
    }
}

impl Fakes {
    fn project(&self, action: ProjectAction) {
        self.projects.execute(App::Task, action).expect("a project action");
    }

    fn add(&self, todo: Todo) {
        self.todos.execute(TodoAction::Add { todo }).expect("added");
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: ProjectServices,
    open: Option<ProjectId>,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            ProjectsView {
                services: props.services.clone(),
                open: props.open.clone(),
                on_open: |_| {},
                on_open_todo: |_| {},
            }
        }
    }
}

fn render(fakes: &Fakes, open: Option<&str>) -> String {
    let props = Harness {
        services: fakes.services.clone(),
        open: open.map(pid),
    };
    let mut dom = VirtualDom::new_with_props(harness, props);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn with_no_projects_it_offers_one() {
    let html = render(&fakes(), None);
    assert!(html.contains("No projects yet") && html.contains("New project"), "{html}");
    assert!(!html.contains("Add to"), "and nothing stands beside it");
}

#[test]
fn the_list_stands_beside_the_first_active_project() {
    let fakes = fakes();
    fakes.project(made("a", "Allotment"));
    fakes.project(made("p", "Spring concert"));
    fakes.project(made("z", "Zine"));
    fakes.project(put("z", State::Done));
    fakes.add(due("1", "Send the choir folders", "2026-12-10"));
    let html = render(&fakes, None);
    assert!(html.find("Spring concert") < html.find("Allotment"), "{html}");
    assert!(html.contains("1 late") && html.contains("Finished"));
    assert!(!html.contains("Zine"), "finished ones are folded away");
    assert!(html.contains("Add to Spring concert"));
}

#[test]
fn an_open_project_says_everything_about_itself() {
    let fakes = fakes();
    fakes.project(made("a", "Allotment"));
    fakes.project(made("p", "Spring concert"));
    fakes.project(aimed("p", "2027-01-15"));
    fakes.add(done("1", "Book the hall"));
    fakes.add(due("2", "Print the programme", "2026-12-10"));
    fakes.add(under("2", todo("3", "Proof the names")));
    fakes.add(todo("4", "Thank the sponsors"));
    fakes
        .timers
        .execute(TimerAction::Switch {
            id: EntryId("e".to_string()),
            at: at("2026-12-11T17:00:00Z"),
            description: "Spring concert".to_string(),
            on: For::Project("p".to_string()),
        })
        .expect("started");
    fakes
        .services
        .events
        .execute(EventAction::Add {
            event: linked(meeting("m", "Dress rehearsal", "2026-12-14T18:00:00Z", "2026-12-14T19:00:00Z")),
        })
        .expect("an event");
    let html = render(&fakes, Some("p"));
    for words in [
        "Spring concert",
        "Jan 15",
        "1 of 4 done · 7m this week",
        "1 late",
        "0:07:00",
        "Next",
        "Print the programme",
        "Yesterday",
        "Proof the names",
        "Dress rehearsal",
        "Mon, Dec 14, 6 PM to 7 PM",
        "Thank the sponsors",
        "Done",
    ] {
        assert!(html.contains(words), "{words} is missing: {html}");
    }
    assert!(!html.contains("Book the hall"), "done ones are folded away");
}

#[test]
fn a_project_that_is_gone_says_so() {
    let html = render(&fakes(), Some("p"));
    assert!(html.contains("There is no such project any more."), "{html}");
}

#[test]
fn a_very_long_name_is_whole_on_its_page() {
    let name = "The whole history of the parish choir from its first rehearsal to the last concert it ever gave ".repeat(4);
    let name = name.trim();
    let fakes = fakes();
    fakes.project(made("p", name));
    let html = render(&fakes, Some("p"));
    assert!(html.matches(name).count() >= 2, "in its row and in its field: {html}");
}
