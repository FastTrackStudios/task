use event::{EventAction, EventId, Outside};
use time::When;

use super::*;

/// A practice every Monday from the 14th, 19:00 to 21:00.
fn practice(services: &Services) -> String {
    id_of(run(
        services,
        Command::AddEvent(NewEvent {
            title: "Band practice".into(),
            start: "2026-12-14 19:00".into(),
            end: "21:00".into(),
            repeat: Some("every monday".into()),
            reference: Some("pco:plan_time:123".into()),
            ..NewEvent::default()
        }),
    ))
}

fn shown(services: &Services) -> Vec<EventRow> {
    let december = Command::Events {
        from: day("2026-12-01"),
        to: day("2026-12-31"),
    };
    rows(run(services, december))
}

fn rows(reply: Reply) -> Vec<EventRow> {
    match reply {
        Reply::Events { events } => events,
        other => panic!("events, not {other:?}"),
    }
}

/// The start and the place of each event that shows in December.
fn starts_and_places(services: &Services) -> Vec<(String, String)> {
    shown(services).into_iter().map(|event| (event.start, event.place)).collect()
}

fn expected(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter().map(|(start, place)| (start.to_string(), place.to_string())).collect()
}

fn edit(id: &str) -> EventEdit {
    EventEdit {
        id: id.into(),
        ..EventEdit::default()
    }
}

#[test]
fn an_event_is_added_where_the_clock_says_with_its_place_and_notes() {
    let services = in_memory();
    let env = Env {
        zone: Zone::fixed("+02:00".parse().expect("an offset")),
        ..env()
    };
    let rehearsal = Command::AddEvent(NewEvent {
        title: "Rehearsal".into(),
        start: "friday 19:00".into(),
        end: "21:30".into(),
        place: Some("Hall A".into()),
        notes: Some("Bring the charts".into()),
        ..NewEvent::default()
    });
    execute(&services, &env, rehearsal).expect("added");
    let events = shown(&services);
    assert_eq!(events[0].start, "2026-12-18T17:00:00Z");
    assert_eq!(
        events[0].end.as_deref(),
        Some("2026-12-18T19:30:00Z"),
        "a clock alone is on the day it starts"
    );
    assert_eq!((events[0].place.as_str(), events[0].notes.as_str()), ("Hall A", "Bring the charts"));
}

#[test]
fn two_days_with_no_clock_are_an_all_day_event() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::AddEvent(NewEvent {
            title: "Away".into(),
            start: "2026-12-24".into(),
            end: "2026-12-26".into(),
            ..NewEvent::default()
        }),
    ));
    let event = services.events.get(EventId(id)).expect("there");
    assert_eq!(
        event.when,
        When::AllDay {
            first: day("2026-12-24"),
            days: 3
        }
    );
    let away = &shown(&services)[0];
    assert_eq!((away.start.as_str(), away.end.as_deref()), ("2026-12-24", Some("2026-12-26")));
}

#[test]
fn the_venue_is_changed_and_a_new_day_keeps_the_hour_and_the_length() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::AddEvent(NewEvent {
            title: "Rehearsal".into(),
            start: "2026-12-17T19:00:00Z".into(),
            end: "2026-12-17T21:00:00Z".into(),
            place: Some("Hall A".into()),
            ..NewEvent::default()
        }),
    ));
    let changed = |change: EventEdit| {
        run(&services, Command::EditEvent(change));
        let event = shown(&services).remove(0);
        (event.start, event.end.expect("it ends"), event.place)
    };
    let to = |start: &str, end: &str| (start.to_string(), end.to_string(), "Hall B".to_string());
    let venue = EventEdit {
        place: Some("Hall B".into()),
        ..edit(&id)
    };
    assert_eq!(changed(venue), to("2026-12-17T19:00:00Z", "2026-12-17T21:00:00Z"));
    let another_day = EventEdit {
        start: Some("friday".into()),
        ..edit(&id)
    };
    assert_eq!(changed(another_day), to("2026-12-18T19:00:00Z", "2026-12-18T21:00:00Z"));
    let another_hour = EventEdit {
        start: Some("18:30".into()),
        ..edit(&id)
    };
    assert_eq!(changed(another_hour), to("2026-12-18T18:30:00Z", "2026-12-18T20:30:00Z"));
    let longer = EventEdit {
        end: Some("22:00".into()),
        ..edit(&id)
    };
    assert_eq!(changed(longer), to("2026-12-18T18:30:00Z", "2026-12-18T22:00:00Z"));
    let nothing = execute(&services, &env(), Command::EditEvent(edit(&id)));
    assert_eq!(nothing, Err(Failure::Event(EventError::NothingToChange)));
}

#[test]
fn one_meeting_is_changed_twice_and_the_others_stay() {
    let services = in_memory();
    let series = practice(&services);
    let meeting = shown(&services)[1].id.clone();
    assert_eq!(meeting, format!("{series}@2026-12-21"), "a meeting is named as it is listed");
    run(
        &services,
        Command::EditEvent(EventEdit {
            place: Some("Hall B".into()),
            start: Some("20:00".into()),
            ..edit(&meeting)
        }),
    );
    run(
        &services,
        Command::EditEvent(EventEdit {
            start: Some("20:15".into()),
            date: Some("2026-12-21".into()),
            scope: Some(Scope::This),
            ..edit(&series)
        }),
    );
    assert_eq!(
        starts_and_places(&services),
        expected(&[
            ("2026-12-14T19:00:00Z", ""),
            ("2026-12-21T20:15:00Z", "Hall B"),
            ("2026-12-28T19:00:00Z", ""),
        ])
    );
}

#[test]
fn a_meeting_and_the_rest_move_and_the_ones_before_stay() {
    let services = in_memory();
    let series = practice(&services);
    let later = id_of(run(
        &services,
        Command::EditEvent(EventEdit {
            scope: Some(Scope::ThisAndFollowing),
            place: Some("Hall C".into()),
            ..edit(&format!("{series}@2026-12-21"))
        }),
    ));
    assert_ne!(later, series, "the answer names the part that was changed");
    assert_eq!(
        starts_and_places(&services),
        expected(&[
            ("2026-12-14T19:00:00Z", ""),
            ("2026-12-21T19:00:00Z", "Hall C"),
            ("2026-12-28T19:00:00Z", "Hall C"),
        ])
    );
}

#[test]
fn a_whole_series_moves_by_its_id_and_stops_repeating_when_told() {
    let services = in_memory();
    let series = practice(&services);
    run(
        &services,
        Command::EditEvent(EventEdit {
            start: Some("18:00".into()),
            ..edit(&series)
        }),
    );
    assert_eq!(
        starts_and_places(&services),
        expected(&[
            ("2026-12-14T18:00:00Z", ""),
            ("2026-12-21T18:00:00Z", ""),
            ("2026-12-28T18:00:00Z", ""),
        ])
    );
    run(
        &services,
        Command::EditEvent(EventEdit {
            repeat: Some("none".into()),
            ..edit(&series)
        }),
    );
    assert_eq!(starts_and_places(&services), expected(&[("2026-12-14T18:00:00Z", "")]));
}

#[test]
fn a_meeting_skipped_by_mistake_is_put_back() {
    let services = in_memory();
    let series = practice(&services);
    let meeting = format!("{series}@2026-12-21");
    run(
        &services,
        Command::SkipEvent {
            id: meeting.clone(),
            date: None,
        },
    );
    assert_eq!(shown(&services).len(), 2);
    let found = Command::FindEvent {
        reference: "pco:plan_time:123".into(),
    };
    assert_eq!(
        rows(run(&services, found))[0].skipped,
        ["2026-12-21"],
        "the series says what was left out"
    );

    let put_back = Command::RestoreEvent { id: meeting, date: None };
    run(&services, put_back.clone());
    assert_eq!(shown(&services).len(), 3);
    let twice = execute(&services, &env(), put_back);
    assert!(matches!(twice, Err(Failure::Input(_))), "{twice:?}");
}

#[test]
fn only_a_meeting_of_a_series_can_be_skipped() {
    let services = in_memory();
    let series = practice(&services);
    let one_off = id_of(run(
        &services,
        Command::AddEvent(NewEvent {
            title: "Dentist".into(),
            start: "2026-12-15".into(),
            end: "2026-12-15".into(),
            ..NewEvent::default()
        }),
    ));
    let refused = |id: &str, date: Option<&str>| {
        let skip = Command::SkipEvent {
            id: id.into(),
            date: date.map(Into::into),
        };
        execute(&services, &env(), skip).expect_err("refused")
    };
    assert!(matches!(
        refused(&one_off, Some("2026-12-15")),
        Failure::Event(EventError::NotRecurring { .. })
    ));
    assert!(matches!(refused(&series, None), Failure::Event(EventError::NeedsOccurrence { .. })));
    assert!(matches!(
        refused(&series, Some("2026-12-22")),
        Failure::Event(EventError::NotAnOccurrence { .. })
    ));
    assert!(matches!(refused("nope", None), Failure::NotFound { what: "event", .. }));
    assert_eq!(shown(&services).len(), 4, "nothing was left out");
}

#[test]
fn an_event_the_outside_calendar_removed_is_listed_and_brought_back() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::AddEvent(NewEvent {
            title: "Rehearsal".into(),
            start: "2026-12-14 19:00".into(),
            end: "21:00".into(),
            ..NewEvent::default()
        }),
    ));
    let event = EventId(id.clone());
    let synced = Outside {
        integration: "caldav".into(),
        calendar: "/work/".into(),
        href: "/work/u1.ics".into(),
        etag: Some("v1".into()),
        uid: "u1".into(),
        extra: Vec::new(),
    };
    for action in [
        EventAction::SetOutside {
            id: event.clone(),
            outside: Some(synced.clone()),
        },
        EventAction::Tombstone {
            id: event.clone(),
            at: Some(env().now),
        },
    ] {
        services.events.execute(action).expect("the sync wrote");
    }
    assert!(shown(&services).is_empty(), "it is hidden");
    let hidden = rows(run(&services, Command::HiddenEvents));
    assert_eq!((hidden.len(), hidden[0].id.as_str()), (1, id.as_str()));
    assert_eq!(hidden[0].hidden.as_deref(), Some("2026-12-11T12:00:00Z"));

    let bring_back = Command::RestoreEvent { id, date: None };
    run(&services, bring_back.clone());
    assert_eq!(shown(&services).len(), 1);
    assert!(rows(run(&services, Command::HiddenEvents)).is_empty());
    let outside = services.events.get(event).expect("there").outside;
    let anew = Outside {
        href: String::new(),
        etag: None,
        ..synced
    };
    assert_eq!(
        outside,
        Some(anew),
        "the next sync makes it there again, not a write to what is gone"
    );
    let twice = execute(&services, &env(), bring_back);
    assert!(matches!(twice, Err(Failure::Input(_))), "{twice:?}");
}

#[test]
fn an_event_is_found_by_its_outside_reference_and_never_added_twice() {
    let services = in_memory();
    let series = practice(&services);
    let find = |reference: &str| {
        let find = Command::FindEvent {
            reference: reference.into(),
        };
        rows(run(&services, find)).into_iter().map(|event| event.id).collect::<Vec<_>>()
    };
    assert_eq!(find("PCO:plan_time:123"), [series]);
    assert!(find("pco:plan_time:999").is_empty(), "not here yet");
    assert_eq!(shown(&services)[0].title, "Band practice");
    let again = Command::AddEvent(NewEvent {
        title: "Band practice, from a second run".into(),
        start: "2026-12-14 19:00".into(),
        end: "21:00".into(),
        reference: Some("pco:plan_time:123".into()),
        ..NewEvent::default()
    });
    let refused = execute(&services, &env(), again).expect_err("it is here already");
    assert!(matches!(refused, Failure::Event(EventError::AlreadySynced { .. })), "{refused}");
    let wordless = Command::FindEvent { reference: "123".into() };
    assert!(matches!(execute(&services, &env(), wordless), Err(Failure::Input(_))));
}

#[test]
fn an_event_is_in_the_persons_zone_by_name_and_an_edit_keeps_the_zone_it_had() {
    let summer = Rules {
        initial: Offset::hours_minutes(-5, 0),
        changes: vec![(
            Instant::parse_rfc3339("2027-03-14T07:00:00Z").expect("a time"),
            Offset::hours_minutes(-4, 0),
        )],
    };
    let tokyo = Rules {
        initial: Offset::hours_minutes(9, 0),
        changes: vec![],
    };
    let env = Env {
        zone: Zone::new("America/New_York"),
        zones: Arc::new(ZoneTable::new().with("America/New_York", summer).with("Asia/Tokyo", tokyo)),
        ..env()
    };
    let services = in_memory();
    let added = Command::AddEvent(NewEvent {
        title: "Tour".into(),
        start: "2027-07-02 19:00".into(),
        end: "21:00".into(),
        ..NewEvent::default()
    });
    let id = id_of(execute(&services, &env, added).expect("added"));
    let start_of = || match services.events.get(EventId(id.clone())).expect("there").when {
        When::Timed { start, .. } => start,
        When::AllDay { .. } => panic!("it has an hour"),
    };
    assert_eq!(start_of().zone.name(), "America/New_York");
    assert_eq!(start_of().instant.to_string(), "2027-07-02T23:00:00Z", "19:00 in summer");

    // Changed by someone who is in Tokyo now.
    let there = Env {
        zone: Zone::new("Asia/Tokyo"),
        ..env
    };
    let later = Command::EditEvent(EventEdit {
        end: Some("2027-07-03T01:30:00Z".into()),
        ..edit(&id)
    });
    execute(&services, &there, later).expect("changed");
    assert_eq!(start_of().zone.name(), "America/New_York");
}

#[test]
fn a_series_is_not_moved_to_another_day_without_saying_which_meeting() {
    let services = in_memory();
    let series = practice(&services);
    let to = |start: &str| {
        Command::EditEvent(EventEdit {
            start: Some(start.into()),
            ..edit(&series)
        })
    };
    let refused = execute(&services, &env(), to("2026-12-28 20:00"));
    assert!(
        matches!(refused, Err(Failure::Event(EventError::NeedsOccurrence { .. }))),
        "{refused:?}"
    );
    assert_eq!(shown(&services).len(), 3);
    // An hour alone is for all of them.
    run(&services, to("20:00"));
    let starts: Vec<String> = shown(&services).into_iter().map(|event| event.start).collect();
    assert_eq!(starts, ["2026-12-14T20:00:00Z", "2026-12-21T20:00:00Z", "2026-12-28T20:00:00Z"]);
}

#[test]
fn a_whole_series_moves_to_another_weekday() {
    let services = in_memory();
    let series = practice(&services);
    run(
        &services,
        Command::EditEvent(EventEdit {
            scope: Some(Scope::All),
            start: Some("2026-12-22".into()),
            ..edit(&format!("{series}@2026-12-21"))
        }),
    );
    let starts: Vec<String> = shown(&services).into_iter().map(|event| event.start).collect();
    assert_eq!(starts, ["2026-12-15T19:00:00Z", "2026-12-22T19:00:00Z", "2026-12-29T19:00:00Z"]);
}

#[test]
fn a_new_end_is_on_the_day_it_ended() {
    let services = in_memory();
    for (start, end, later, expected) in [
        ("2026-12-18 18:00", "2026-12-20 14:00", "20:00", "2026-12-20T20:00:00Z"),
        ("2026-12-11 22:00", "2026-12-12 02:00", "03:00", "2026-12-12T03:00:00Z"),
        // Until midnight is still that evening.
        ("2026-12-09 20:00", "2026-12-10 00:00", "23:30", "2026-12-09T23:30:00Z"),
    ] {
        let id = id_of(run(
            &services,
            Command::AddEvent(NewEvent {
                title: "Retreat".into(),
                start: start.into(),
                end: end.into(),
                ..NewEvent::default()
            }),
        ));
        run(
            &services,
            Command::EditEvent(EventEdit {
                end: Some(later.into()),
                ..edit(&id)
            }),
        );
        let ends = shown(&services)
            .into_iter()
            .find(|event| event.id == id)
            .and_then(|event| event.end);
        assert_eq!(ends.as_deref(), Some(expected));
    }
}

#[test]
fn one_reference_is_one_id_on_every_device() {
    let (laptop, phone) = (in_memory(), in_memory());
    assert_eq!(practice(&laptop), practice(&phone));
}

#[test]
fn an_id_and_a_date_that_disagree_are_refused() {
    let services = in_memory();
    let series = practice(&services);
    let change = Command::EditEvent(EventEdit {
        date: Some("2026-12-28".into()),
        place: Some("Hall B".into()),
        ..edit(&format!("{series}@2026-12-21"))
    });
    assert!(matches!(execute(&services, &env(), change), Err(Failure::Input(_))));
    assert!(shown(&services).iter().all(|event| event.place.is_empty()));
}
