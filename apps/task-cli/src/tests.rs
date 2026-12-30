use std::sync::Arc;

use commands::{Command, EntryEdit, Env, EventEdit, NewEvent, ProjectEdit, Reply, Services, TimerQuery, TodoEdit, TodoQuery, execute};
use event::Scope;
use people::Creator;
use time::{Date, FixedZones, Instant, Zone};

use crate::{
    parse::{Invocation, parse},
    place::{Place, PlaceError, Said},
    render::render,
};

fn env() -> Env {
    // 2026-12-11T12:00:00Z
    Env {
        now: Instant::parse_rfc3339("2026-12-11T12:00:00Z").expect("a time"),
        zone: Zone::utc(),
        zones: Arc::new(FixedZones),
        creator: Creator::new("user:ana", "Ana"),
    }
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn run(services: &Services, command: Command) -> Reply {
    execute(services, &env(), command).expect("the command works")
}

#[test]
fn arguments_become_the_same_commands() {
    let env = env();
    let read = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse(&args, &env)
    };
    assert_eq!(
        read(&["capture", "buy", "milk"]),
        Ok(Invocation::Run {
            command: Command::Capture { words: "buy milk".into() },
            json: false
        })
    );
    assert_eq!(
        read(&["--json", "todos", "--all"]),
        Ok(Invocation::Run {
            command: Command::Todos(TodoQuery {
                all: true,
                ..TodoQuery::default()
            }),
            json: true
        })
    );
    assert_eq!(
        read(&["timer", "start", "write", "docs", "--todo", "t1"]),
        Ok(Invocation::Run {
            command: Command::StartTimer {
                description: "write docs".into(),
                todo: Some("t1".into())
            },
            json: false
        })
    );
    assert_eq!(
        read(&["report"]),
        Ok(Invocation::Run {
            command: Command::Report {
                from: day("2026-12-05"),
                to: day("2026-12-11")
            },
            json: false
        }),
        "a report looks back a week"
    );
    assert_eq!(
        read(&["events", "2026-12-14"]),
        Ok(Invocation::Run {
            command: Command::Events {
                from: day("2026-12-14"),
                to: day("2026-12-14")
            },
            json: false
        })
    );
    assert_eq!(read(&["mcp"]), Ok(Invocation::Mcp));
    assert!(read(&["process", "c1", "later"]).is_err(), "a decision it does not know");
    assert!(read(&["frobnicate"]).is_err());
}

/// The command `args` ask for.
fn command(args: &[&str]) -> Command {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    match parse(&args, &env()) {
        Ok(Invocation::Run { command, .. }) => command,
        other => panic!("a command, not {other:?}"),
    }
}

fn refused(args: &[&str]) -> bool {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    parse(&args, &env()).is_err()
}

#[test]
fn a_todo_is_changed_from_the_terminal() {
    let args = [
        "edit",
        "t1",
        "--due",
        "2026-12-24",
        "--tag",
        "shopping",
        "--tag",
        "gifts",
        "--no-context",
        "phone",
        "--waiting-on",
        "Sam",
    ];
    let edit = TodoEdit {
        id: "t1".into(),
        due: Some("2026-12-24".into()),
        add_tags: vec!["shopping".into(), "gifts".into()],
        remove_contexts: vec!["phone".into()],
        waiting_on: Some("Sam".into()),
        ..TodoEdit::default()
    };
    assert_eq!(command(&args), Command::EditTodo(Box::new(edit)));
    assert!(refused(&["edit"]), "it says which to-do");
    assert!(refused(&["edit", "--due", "friday"]), "an option is not an id");
    assert!(refused(&["edit", "t1", "--deadline", "friday"]), "an option it does not know");
    assert!(refused(&["edit", "t1", "--due"]), "--due wants a value");
}

#[test]
fn lists_are_narrowed_from_the_terminal() {
    let todos = TodoQuery {
        project: Some("Album".into()),
        due_by: Some("friday".into()),
        limit: Some(10),
        ..TodoQuery::default()
    };
    assert_eq!(
        command(&["todos", "--project", "Album", "--due-by", "friday", "--limit", "10"]),
        Command::Todos(todos)
    );
    assert!(refused(&["todos", "--limit", "many"]));
    let time = TimerQuery {
        from: Some("2026-11-01".into()),
        to: Some("2026-11-30".into()),
        project: Some("Album".into()),
        ..TimerQuery::default()
    };
    assert_eq!(
        command(&["timer", "list", "--from", "2026-11-01", "--to", "2026-11-30", "--project", "Album"]),
        Command::Timers(time)
    );
    let tomorrow = day("2026-12-12");
    assert_eq!(
        command(&["events", "tomorrow"]),
        Command::Events {
            from: tomorrow,
            to: tomorrow
        },
        "a range takes the words a date does"
    );
}

#[test]
fn an_event_is_added_changed_skipped_and_put_back_from_the_terminal() {
    let new = NewEvent {
        title: "Band practice".into(),
        start: "friday 19:00".into(),
        end: "21:00".into(),
        place: Some("Hall A".into()),
        reference: Some("pco:plan_time:123".into()),
        ..NewEvent::default()
    };
    let add = [
        "event",
        "add",
        "Band practice",
        "friday 19:00",
        "21:00",
        "--place",
        "Hall A",
        "--ref",
        "pco:plan_time:123",
    ];
    assert_eq!(command(&add), Command::AddEvent(new));
    let edit = EventEdit {
        id: "ev1@2026-12-14".into(),
        scope: Some(Scope::ThisAndFollowing),
        start: Some("20:00".into()),
        ..EventEdit::default()
    };
    assert_eq!(
        command(&["event", "edit", "ev1@2026-12-14", "--scope", "following", "--start", "20:00"]),
        Command::EditEvent(edit)
    );
    assert!(refused(&["event", "edit", "ev1", "--scope", "some"]));
    assert_eq!(
        command(&["event", "skip", "ev1@2026-12-14"]),
        Command::SkipEvent {
            id: "ev1@2026-12-14".into(),
            date: None
        }
    );
    assert_eq!(
        command(&["event", "restore", "ev1", "2026-12-14"]),
        Command::RestoreEvent {
            id: "ev1".into(),
            date: Some("2026-12-14".into())
        }
    );
    assert_eq!(command(&["event", "hidden"]), Command::HiddenEvents);
    assert_eq!(
        command(&["event", "find", "pco:plan_time:123"]),
        Command::FindEvent {
            reference: "pco:plan_time:123".into()
        }
    );
}

#[test]
fn an_entry_and_a_project_are_put_right_from_the_terminal() {
    let entry = EntryEdit {
        id: "e1".into(),
        end: Some("17:30".into()),
        description: Some("Brief".into()),
        ..EntryEdit::default()
    };
    assert_eq!(
        command(&["timer", "edit", "e1", "--end", "17:30", "--words", "Brief"]),
        Command::EditEntry(entry)
    );
    let project = ProjectEdit {
        project: "Album".into(),
        state: Some("on_hold".into()),
        target: Some("2027-01-31".into()),
        ..ProjectEdit::default()
    };
    assert_eq!(
        command(&["project", "Album", "on_hold", "--target", "2027-01-31"]),
        Command::EditProject(project)
    );
    assert_eq!(command(&["projects", "--all"]), Command::Projects { all: true });
    assert!(refused(&["project", "Album", "on", "hold"]), "one state");
}

#[test]
fn a_list_says_which_day_an_entry_was_and_how_many_there_are() {
    let services = Services::from(&task_assembly::in_memory());
    for words in ["buy milk tomorrow @town", "call the venue"] {
        run(&services, command(&["add", words]));
    }
    let text = render(&run(&services, command(&["todos", "--limit", "1"])));
    assert!(text.starts_with("1 of 2 to-dos"), "{text}");
    let text = render(&run(&services, command(&["todos", "--context", "town"])));
    assert!(text.starts_with("1 to-dos"), "{text}");
    assert!(text.contains("buy milk @town  due 2026-12-12"), "{text}");
    run(&services, command(&["timer", "start", "write", "docs"]));
    let text = render(&run(&services, command(&["timer", "list"])));
    assert!(text.contains("2026-12-11T12:00:00Z to now"), "{text}");
}

#[test]
fn a_reply_is_rendered_in_words() {
    let services = Services::from(&task_assembly::in_memory());
    run(&services, Command::Capture { words: "buy milk".into() });
    let text = render(&run(&services, Command::Inbox));
    assert!(text.starts_with("1 in the inbox"), "{text}");
    assert!(text.contains("buy milk"));
}

#[test]
fn the_import_command_reads_its_folder_flags_and_zone() {
    let env = env();
    let read = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse(&args, &env)
    };
    assert_eq!(
        read(&["import", "old-task", "/copies/codywright"]),
        Ok(Invocation::ImportOldTask {
            folder: "/copies/codywright".into(),
            dry_run: false,
            zone: None,
            json: false,
        })
    );
    assert_eq!(
        read(&["--json", "import", "old-task", "--dry-run", "/copies/x", "--zone", "Europe/London"]),
        Ok(Invocation::ImportOldTask {
            folder: "/copies/x".into(),
            dry_run: true,
            zone: Some("Europe/London".into()),
            json: true,
        })
    );
    assert!(read(&["import"]).is_err(), "it says what to import");
    assert!(read(&["import", "old-task"]).is_err(), "it needs the folder");
    assert!(read(&["import", "old-task", "a", "b"]).is_err(), "one folder");
    assert!(read(&["import", "new-task", "a"]).is_err(), "only old Task is imported");
    assert!(read(&["import", "old-task", "a", "--zone"]).is_err(), "--zone wants a value");
}

/// What the environment says, in a computer set to New York.
fn said(offset: Option<&str>, zone: Option<&str>) -> Said {
    Said {
        offset: offset.map(str::to_string),
        zone: zone.map(str::to_string),
        computer: Some("America/New_York".to_string()),
    }
}

/// The day at `now` for someone in `place`.
fn today_in(place: &Place, now: &str) -> Date {
    let env = Env {
        now: Instant::parse_rfc3339(now).expect("a time"),
        zone: place.days.clone(),
        zones: Arc::new(place.zones.clone()),
        ..env()
    };
    env.today()
}

#[test]
fn the_day_is_the_one_where_the_computer_is_summer_and_winter() {
    let here = Place::read(&said(None, None)).expect("a place");
    // 20:30 on 11 December, and 00:30 on 11 July (an hour nearer to UTC).
    assert_eq!(today_in(&here, "2026-12-12T01:30:00Z"), day("2026-12-11"));
    assert_eq!(today_in(&here, "2026-07-11T04:30:00Z"), day("2026-07-11"));
}

#[test]
fn a_zone_that_is_set_wins_over_the_computers_and_an_offset_over_both() {
    let evening = "2026-12-12T01:30:00Z";
    let london = Place::read(&said(None, Some("Europe/London"))).expect("a place");
    assert_eq!(today_in(&london, evening), day("2026-12-12"));
    assert_eq!(london.zones.home(), Some(&Zone::new("Europe/London")));

    let offset = Place::read(&said(Some("+02:00"), None)).expect("a place");
    assert_eq!(offset.days, Zone::new("+02:00"));
    assert_eq!(
        offset.zones.home(),
        Some(&Zone::new("America/New_York")),
        "an event that says `local` was made where the computer is, all the same"
    );
    // Set to nothing is not set.
    assert_eq!(Place::read(&said(Some(""), Some(""))), Place::read(&said(None, None)));
}

#[test]
fn a_zone_nobody_has_is_said_and_a_computer_with_no_zone_reads_utc() {
    assert_eq!(
        Place::read(&said(None, Some("Mars/Olympus"))),
        Err(PlaceError::Zone("Mars/Olympus".into()))
    );
    assert_eq!(
        Place::read(&said(Some("two hours"), None)),
        Err(PlaceError::Offset("two hours".into()))
    );
    let nowhere = Place::read(&Said::default()).expect("a place");
    assert_eq!(nowhere.days, Zone::utc());
}

#[test]
fn a_full_timestamp_names_its_day_and_a_report_looks_back() {
    let read = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse(&args, &env()).expect("a command")
    };
    let run = |command| Invocation::Run { command, json: false };
    let on = |date: &str| (day(date), day(date));
    let (from, to) = on("2026-12-14");
    assert_eq!(read(&["events", "2026-12-14T19:00:00+00:00"]), run(Command::Events { from, to }));
    // Today is Friday the 11th.
    assert_eq!(read(&["events", "monday"]), run(Command::Events { from, to }));
    let (from, to) = on("2026-12-07");
    assert_eq!(read(&["report", "monday"]), run(Command::Report { from, to }));
}

#[test]
fn earlier_changes_are_added_or_kept() {
    let env = env();
    let read = |args: &[&str]| parse(&args.iter().map(ToString::to_string).collect::<Vec<_>>(), &env);
    assert_eq!(read(&["earlier", "add"]), Ok(Invocation::Earlier { add: true }));
    assert_eq!(read(&["earlier", "keep"]), Ok(Invocation::Earlier { add: false }));
    assert!(read(&["earlier"]).is_err(), "it says which");
    assert_eq!(crate::offline::words(1), "1 offline change from an earlier sign-in");
    assert_eq!(crate::offline::words(3), "3 offline changes from an earlier sign-in");
}
