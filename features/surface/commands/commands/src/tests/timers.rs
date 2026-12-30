use super::*;

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn log(services: &Services, id: &str, start: &str, hours: i64, on: For) {
    let start = at(start);
    let entry = TimerAction::Log {
        id: EntryId(id.into()),
        start,
        end: start.plus(Duration::hours(hours)),
        description: id.into(),
        on,
    };
    services.timers.execute(entry).expect("logged");
}

fn edit(id: &str) -> EntryEdit {
    EntryEdit {
        id: id.into(),
        ..EntryEdit::default()
    }
}

#[test]
fn the_time_on_a_project_in_a_month_is_listed_with_its_total() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let todo = id_of(run(
        &services,
        Command::AddTodo {
            words: "Mix the intro +Album".into(),
        },
    ));
    log(&services, "on the project", "2026-11-03T10:00:00Z", 2, For::Project("p1".into()));
    log(&services, "on its to-do", "2026-11-30T10:00:00Z", 1, For::Todo(todo.clone()));
    log(&services, "on nothing", "2026-11-04T10:00:00Z", 5, For::None);
    log(&services, "in december", "2026-12-01T10:00:00Z", 4, For::Project("p1".into()));

    let november = TimerQuery {
        project: Some("album".into()),
        from: Some("2026-11-01".into()),
        to: Some("2026-11-30".into()),
        ..TimerQuery::default()
    };
    let Reply::Timers {
        entries,
        total,
        total_seconds,
        ..
    } = run(&services, Command::Timers(november.clone()))
    else {
        panic!("timers")
    };
    let words: Vec<&str> = entries.iter().map(|entry| entry.description.as_str()).collect();
    assert_eq!(words, ["on its to-do", "on the project"], "the latest first");
    assert_eq!((total, total_seconds), (2, 3 * 3600));
    assert!(entries.iter().all(|entry| entry.project.as_deref() == Some("Album")));
    assert_eq!(entries[1].start, "2026-11-03T10:00:00Z", "it says which day");

    let one = TimerQuery {
        limit: Some(1),
        ..november
    };
    let Reply::Timers { entries, total, .. } = run(&services, Command::Timers(one)) else {
        panic!("timers")
    };
    assert_eq!((entries.len(), total), (1, 2), "how many there are, however few are given");

    let on_the_todo = TimerQuery {
        todo: Some(todo),
        ..TimerQuery::default()
    };
    let Reply::Timers { total, .. } = run(&services, Command::Timers(on_the_todo)) else {
        panic!("timers")
    };
    assert_eq!(total, 1);
}

#[test]
fn a_clock_left_running_is_shortened_reworded_and_put_on_its_todo() {
    let services = in_memory();
    let todo = id_of(run(
        &services,
        Command::AddTodo {
            words: "Write the brief".into(),
        },
    ));
    log(&services, "e1", "2026-12-08T09:00:00Z", 11, For::None);
    run(
        &services,
        Command::EditEntry(EntryEdit {
            description: Some("Brief".into()),
            end: Some("17:30".into()),
            todo: Some(todo.clone()),
            ..edit("e1")
        }),
    );
    let entry = services.timers.get(EntryId("e1".into())).expect("there");
    assert_eq!(entry.start, at("2026-12-08T09:00:00Z"), "what was not said stays");
    assert_eq!(
        entry.end,
        Some(at("2026-12-08T17:30:00Z")),
        "a clock alone is on the day it started"
    );
    assert_eq!((entry.description.as_str(), entry.on), ("Brief", For::Todo(todo)));
}

#[test]
fn an_entry_is_put_on_a_project_and_taken_off_again() {
    let services = in_memory();
    project(&services, "p1", "Album");
    log(&services, "e1", "2026-12-08T09:00:00Z", 1, For::None);
    let filed = |project: &str| {
        run(
            &services,
            Command::EditEntry(EntryEdit {
                project: Some(project.into()),
                ..edit("e1")
            }),
        );
        services.timers.get(EntryId("e1".into())).expect("there").on
    };
    assert_eq!(filed("Album"), For::Project("p1".into()));
    assert_eq!(filed("none"), For::None);
}

#[test]
fn an_entry_that_would_end_before_it_starts_or_be_for_nobody_knows_what_is_refused() {
    let services = in_memory();
    log(&services, "e1", "2026-12-08T09:00:00Z", 1, For::None);
    let refused = |edit: EntryEdit| execute(&services, &env(), Command::EditEntry(edit)).expect_err("refused");
    let backwards = refused(EntryEdit {
        end: Some("08:00".into()),
        ..edit("e1")
    });
    assert_eq!(backwards, Failure::Timer(TimerError::EndsBeforeStart));
    let unknown = refused(EntryEdit {
        todo: Some("nope".into()),
        ..edit("e1")
    });
    assert!(matches!(unknown, Failure::NotFound { what: "to-do", .. }), "{unknown}");
    let both = refused(EntryEdit {
        todo: Some("t1".into()),
        project: Some("p1".into()),
        ..edit("e1")
    });
    assert!(matches!(both, Failure::Input(_)), "{both}");
    let gone = refused(EntryEdit {
        end: Some("10:30".into()),
        ..edit("e2")
    });
    assert!(matches!(gone, Failure::NotFound { what: "entry", .. }), "{gone}");
}

#[test]
fn an_entry_over_the_end_of_a_month_counts_only_what_is_in_it() {
    let services = in_memory();
    log(&services, "late", "2026-11-30T22:00:00Z", 4, For::None);
    for (from, to) in [("2026-11-01", "2026-11-30"), ("2026-12-01", "2026-12-05")] {
        let query = TimerQuery {
            from: Some(from.into()),
            to: Some(to.into()),
            ..TimerQuery::default()
        };
        let Reply::Timers { total_seconds, .. } = run(&services, Command::Timers(query)) else {
            panic!("timers")
        };
        assert_eq!(total_seconds, 2 * 3600, "{from}");
    }
}

#[test]
fn since_monday_is_the_monday_gone_by() {
    let services = in_memory();
    log(&services, "monday's", "2026-12-14T10:00:00Z", 1, For::None);
    let wednesday = env_at(at("2026-12-16T12:00:00Z").0);
    let query = TimerQuery {
        from: Some("monday".into()),
        ..TimerQuery::default()
    };
    let Ok(Reply::Timers { total, .. }) = execute(&services, &wednesday, Command::Timers(query)) else {
        panic!("timers")
    };
    assert_eq!(total, 1);
}

#[test]
fn an_entry_moved_to_another_day_ends_on_that_day() {
    let services = in_memory();
    log(&services, "e1", "2026-12-08T09:00:00Z", 1, For::None);
    run(
        &services,
        Command::EditEntry(EntryEdit {
            start: Some("2026-12-07 09:00".into()),
            end: Some("17:30".into()),
            ..edit("e1")
        }),
    );
    let entry = services.timers.get(EntryId("e1".into())).expect("there");
    assert_eq!(entry.end, Some(at("2026-12-07T17:30:00Z")));
}
