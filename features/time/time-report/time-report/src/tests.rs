use alloc::{string::ToString, vec};

use time::{FixedZones, Offset, Rules, ZoneTable};
use timer::{EntryId, TimerAction};

use super::*;

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn log(entries: &[(&str, &str, Option<&str>, For)]) -> TimerLog {
    let mut log = TimerLog::new();
    for (id, start, end, on) in entries {
        let action = match end {
            Some(end) => TimerAction::Log {
                id: EntryId(id.to_string()),
                start: at(start),
                end: at(end),
                description: String::new(),
                on: on.clone(),
            },
            None => TimerAction::Start {
                id: EntryId(id.to_string()),
                at: at(start),
                description: String::new(),
                on: on.clone(),
            },
        };
        log = log.apply(&action).unwrap();
    }
    log
}

fn year() -> Interval {
    Interval {
        start: at("2026-01-01T00:00:00Z"),
        end: at("2027-01-01T00:00:00Z"),
    }
}

fn project(id: &str) -> For {
    For::Project(id.to_string())
}

fn hours(count: i64) -> Duration {
    Duration::hours(count)
}

fn directory() -> Directory {
    Directory {
        todo_project: [("t1".to_string(), "mix".to_string())].into(),
        event_project: [("e1".to_string(), "gig".to_string())].into(),
        project_people: [
            ("mix".to_string(), ["Sam".to_string()].into()),
            ("gig".to_string(), ["Sam".to_string(), "Bo".to_string()].into()),
        ]
        .into(),
    }
}

#[test]
fn total_by_day_clips_across_midnight() {
    // 22:00 to 02:00 across midnight: two hours each side.
    let log = log(&[("a", "2026-12-10T22:00:00Z", Some("2026-12-11T02:00:00Z"), For::None)]);
    let report = report(
        &log,
        year(),
        at("2026-12-12T00:00:00Z"),
        &Zone::utc(),
        &FixedZones,
        &Directory::default(),
    );
    assert_eq!(report.on(day("2026-12-10")), hours(2));
    assert_eq!(report.on(day("2026-12-11")), hours(2));
    assert_eq!(report.total, hours(4));
    assert_eq!(report.by_day.len(), 2);
}

#[test]
fn midnight_is_the_viewers_midnight() {
    // 03:00-05:00 UTC is 22:00-24:00 the evening before in New York (-05:00).
    let log = log(&[("a", "2026-12-11T03:00:00Z", Some("2026-12-11T07:00:00Z"), For::None)]);
    let zone = Zone::fixed(Offset(-5 * 3600));
    let report = report(&log, year(), at("2026-12-12T00:00:00Z"), &zone, &FixedZones, &Directory::default());
    assert_eq!(report.on(day("2026-12-10")), hours(2), "22:00 to midnight local");
    assert_eq!(report.on(day("2026-12-11")), hours(2), "midnight to 02:00 local");
}

#[test]
fn a_day_that_is_twenty_five_hours_long_is_split_right() {
    let ny = Zone::new("America/New_York");
    let zones = ZoneTable::new().with(
        "America/New_York",
        Rules {
            initial: Offset(-5 * 3600),
            changes: vec![
                (at("2026-03-08T07:00:00Z"), Offset(-4 * 3600)),
                (at("2026-11-01T06:00:00Z"), Offset(-5 * 3600)),
            ],
        },
    );
    // The whole of Sunday 2026-11-01 (local), then a bit of Monday.
    let whole = Interval {
        start: at("2026-11-01T04:00:00Z"),
        end: at("2026-11-02T06:00:00Z"),
    };
    let pieces = split_by_day(whole, &ny, &zones);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].0, day("2026-11-01"));
    assert_eq!(pieces[0].1.length(), hours(25), "the clocks went back: the day has 25 hours");
    assert_eq!(pieces[1].1.length(), hours(1));
}

#[test]
fn tracked_time_is_drawn_per_day_and_open_sessions_run_to_now() {
    let log = log(&[
        ("done", "2026-12-10T09:00:00Z", Some("2026-12-10T10:00:00Z"), For::None),
        ("open", "2026-12-11T08:00:00Z", None, For::None),
    ]);
    let report = report(
        &log,
        year(),
        at("2026-12-11T09:30:00Z"),
        &Zone::utc(),
        &FixedZones,
        &Directory::default(),
    );
    assert_eq!(report.on(day("2026-12-10")), hours(1));
    assert_eq!(report.on(day("2026-12-11")), Duration::minutes(90));
}

#[test]
fn the_window_cuts_what_it_includes() {
    let log = log(&[("a", "2026-12-10T22:00:00Z", Some("2026-12-11T02:00:00Z"), For::None)]);
    let window = Interval {
        start: at("2026-12-11T00:00:00Z"),
        end: at("2026-12-12T00:00:00Z"),
    };
    let report = report(
        &log,
        window,
        at("2026-12-12T00:00:00Z"),
        &Zone::utc(),
        &FixedZones,
        &Directory::default(),
    );
    assert_eq!(report.total, hours(2));
    assert_eq!(report.by_day.len(), 1);
}

#[test]
fn negative_spans_count_as_nothing() {
    let entries = [timer::Entry {
        id: EntryId("x".into()),
        start: at("2026-12-11T10:00:00Z"),
        end: Some(at("2026-12-11T09:00:00Z")),
        description: String::new(),
        on: For::None,
        clocked: None,
        project: None,
    }];
    let log = TimerLog::from_entries(entries);
    let report = report(
        &log,
        year(),
        at("2026-12-12T00:00:00Z"),
        &Zone::utc(),
        &FixedZones,
        &Directory::default(),
    );
    assert_eq!(report, Report::default());
}

#[test]
fn totals_by_day_project_person_are_projections() {
    let log = log(&[
        ("a", "2026-12-10T09:00:00Z", Some("2026-12-10T11:00:00Z"), For::Todo("t1".into())),
        ("b", "2026-12-10T12:00:00Z", Some("2026-12-10T13:00:00Z"), For::Event("e1".into())),
        ("c", "2026-12-11T09:00:00Z", Some("2026-12-11T09:30:00Z"), project("mix")),
        ("d", "2026-12-11T10:00:00Z", Some("2026-12-11T10:15:00Z"), For::None),
    ]);
    let report = report(&log, year(), at("2026-12-12T00:00:00Z"), &Zone::utc(), &FixedZones, &directory());
    assert_eq!(report.total, Duration::minutes(2 * 60 + 60 + 30 + 15));
    assert_eq!(
        report.by_day.values().fold(Duration::seconds(0), |sum, time| sum.plus(*time)),
        report.total
    );
    assert_eq!(
        report.by_project.values().fold(Duration::seconds(0), |sum, time| sum.plus(*time)),
        report.total,
        "every minute is in one project, or none"
    );
    assert_eq!(report.by_project[&Some("mix".to_string())], Duration::minutes(150));
    assert_eq!(report.by_project[&Some("gig".to_string())], hours(1));
    assert_eq!(report.by_project[&None], Duration::minutes(15));
    assert_eq!(
        report.by_person["Sam"],
        Duration::minutes(150 + 60),
        "Sam is on both projects, counted the whole time"
    );
    assert_eq!(report.by_person["Bo"], hours(1));
    assert_eq!(report.projects_ranked()[0], (Some("mix"), Duration::minutes(150)));
    assert_eq!(report.people_ranked()[0].0, "Sam");
    // A projection: the same entries give the same report.
    assert_eq!(
        report,
        self::report(&log, year(), at("2026-12-12T00:00:00Z"), &Zone::utc(), &FixedZones, &directory())
    );
}

#[test]
fn time_on_a_todo_that_was_deleted_still_counts_for_its_project() {
    let spent = |project: Option<&str>| {
        TimerLog::from_entries([timer::Entry {
            id: EntryId("x".into()),
            start: at("2026-12-11T09:00:00Z"),
            end: Some(at("2026-12-11T14:00:00Z")),
            description: "Mix the bridge".into(),
            on: For::Todo("gone".into()),
            clocked: None,
            project: project.map(Into::into),
        }])
    };
    let now = at("2026-12-12T00:00:00Z");
    let report = |log: &TimerLog| report(log, year(), now, &Zone::utc(), &FixedZones, &directory());
    assert_eq!(
        report(&spent(Some("album"))).by_project.get(&Some("album".to_string())),
        Some(&hours(5))
    );
    assert_eq!(report(&spent(None)).by_project.get(&None::<String>), Some(&hours(5)));
}
