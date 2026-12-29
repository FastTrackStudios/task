use std::sync::Arc;

use commands::{Command, Env, Reply, Services, execute};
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
            command: Command::Todos { all: true },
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
