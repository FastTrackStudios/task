//! The rule for how the server's changes and Task's meet, with plain values.

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use event::{Calendar, Color, Event, EventAction, EventId, Outside, Replaces};
use link::Link;
use time::{Date, FixedZones, Instant, When, Zoned};

use crate::{
    CalendarState, Credentials, Outgoing, Pulled, RemoteCalendar, Resource, Since, Stored,
    sync::{self, Step, fingerprint, plan_pull, plan_push, plan_refused},
};

const CAL: &str = "/cal/";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn date(text: &str) -> Date {
    text.parse().expect("a date")
}

fn now() -> Instant {
    at("2026-12-11T17:00:00Z")
}

fn hour(start: &str) -> When {
    let start = Zoned::utc(at(start));
    When::Timed {
        end: start.plus(time::Duration::hours(1)),
        start,
    }
}

fn outside(uid: &str, etag: Option<&str>) -> Outside {
    Outside {
        integration: "caldav".into(),
        calendar: CAL.into(),
        href: if etag.is_some() { format!("{CAL}{uid}.ics") } else { String::new() },
        etag: etag.map(ToString::to_string),
        uid: uid.into(),
        extra: Vec::new(),
    }
}

/// What the server holds: an event with its outside identity.
fn held(uid: &str, title: &str, start: &str, etag: &str) -> Event {
    let mut event = Event::new(uid, title, hour(start));
    event.outside = Some(outside(uid, Some(etag)));
    event
}

fn resource(uid: &str, etag: &str, events: Vec<Event>) -> Resource {
    Resource {
        href: format!("{CAL}{uid}.ics"),
        etag: etag.into(),
        events,
    }
}

fn state() -> CalendarState {
    CalendarState::new(CAL, "Work")
}

fn pulled(changed: Vec<Resource>) -> Pulled {
    Pulled {
        changed,
        sync_token: Some("t2".into()),
        ctag: Some("c2".into()),
        ..Pulled::default()
    }
}

/// Every action must be one the event rule allows.
fn applied(calendar: &Calendar, actions: &[EventAction]) -> Calendar {
    actions.iter().fold(calendar.clone(), |calendar, action| {
        calendar
            .apply(&FixedZones, action)
            .unwrap_or_else(|why| panic!("{action:?} refused: {why}"))
    })
}

/// A calendar that has just been synced with `events`: its record matches.
fn synced_with(events: Vec<Event>) -> (Calendar, CalendarState) {
    let mut state = state();
    for event in events.iter().filter(|event| event.of.is_none()) {
        let outside = event.outside.as_ref().expect("held events have one");
        let same: Vec<&Event> = events
            .iter()
            .filter(|other| other.outside.as_ref().is_some_and(|o| o.uid == outside.uid))
            .collect();
        state.synced.insert(
            outside.href.clone(),
            crate::Synced {
                etag: outside.etag.clone().expect("held"),
                fingerprint: fingerprint(same),
            },
        );
    }
    (Calendar::from_events(events), state)
}

// ── pulling ─────────────────────────────────────────────────────────────

#[test]
fn a_resource_new_to_task_is_added_and_remembered() {
    let remote = resource("u1", "e1", vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let plan = plan_pull(&Calendar::new(), "caldav", &state(), &pulled(vec![remote.clone()]), now());
    let after = applied(&Calendar::new(), &plan.actions);
    assert_eq!(after.get(&EventId("u1".into())).expect("added").title, "Council");
    assert_eq!(plan.report.created, 1);
    let synced = &plan.state.synced[&remote.href];
    assert_eq!(synced.etag, "e1");
    assert_eq!(synced.fingerprint, fingerprint(&remote.events));
    assert_eq!(
        (plan.state.sync_token.as_deref(), plan.state.ctag.as_deref(), plan.state.last_synced),
        (Some("t2"), Some("c2"), Some(now()))
    );
}

#[test]
fn a_series_comes_in_with_its_changed_meetings_pointing_at_it() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    let mut moved = held("u1", "Carols", "2026-12-20T18:00:00Z", "e1");
    moved.id = EventId("u1@2026-12-20".into());
    moved.of = Some(Replaces {
        series: EventId("u1".into()),
        occurrence: date("2026-12-20"),
    });
    let plan = plan_pull(
        &Calendar::new(),
        "caldav",
        &state(),
        &pulled(vec![resource("u1", "e1", vec![series, moved])]),
        now(),
    );
    let after = applied(&Calendar::new(), &plan.actions);
    assert_eq!(after.len(), 2);
    let moved = after.get(&EventId("u1@2026-12-20".into())).expect("the changed meeting");
    assert_eq!(moved.of.as_ref().map(|of| of.series.0.as_str()), Some("u1"));
    assert_eq!(plan.report.created, 1, "one resource");
}

#[test]
fn a_uid_another_event_already_uses_gets_an_id_of_its_own() {
    let local = Calendar::from_events([Event::new("u1", "Mine", hour("2026-12-14T09:00:00Z"))]);
    let remote = resource("u1", "e1", vec![held("u1", "Theirs", "2026-12-14T15:00:00Z", "e1")]);
    let plan = plan_pull(&local, "caldav", &state(), &pulled(vec![remote]), now());
    let after = applied(&local, &plan.actions);
    assert_eq!(after.get(&EventId("u1".into())).expect("kept").title, "Mine");
    assert_eq!(
        after.get(&EventId("caldav:u1".into())).expect("added under another id").title,
        "Theirs"
    );
}

#[test]
fn the_version_we_already_have_is_left_alone() {
    // Our own write comes back in the server's next list of changes.
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let echo = resource("u1", "e1", vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![echo]), now());
    assert!(plan.actions.is_empty(), "{:?}", plan.actions);
    assert_eq!((plan.report.created, plan.report.updated), (0, 0));
}

#[test]
fn a_change_on_the_server_replaces_the_copy_and_keeps_what_is_only_tasks() {
    let mut mine = held("u1", "Council", "2026-12-14T15:00:00Z", "e1");
    mine.color = Color::Danger;
    mine.links = vec![Link::to("drive:/notes/council.md").expect("a link")];
    mine.history = vec![event::Note {
        at: at("2026-12-01T00:00:00Z"),
        text: "made".into(),
    }];
    let (calendar, state) = synced_with(vec![mine]);
    let changed = resource("u1", "e2", vec![held("u1", "Council (moved)", "2026-12-14T16:00:00Z", "e2")]);
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![changed]), now());
    let after = applied(&calendar, &plan.actions);
    let event = after.get(&EventId("u1".into())).expect("still there");
    assert_eq!(event.title, "Council (moved)");
    assert_eq!(event.outside.as_ref().and_then(|o| o.etag.as_deref()), Some("e2"));
    assert_eq!(
        (event.color, event.links.len(), event.history.len()),
        (Color::Danger, 1, 1),
        "colour, links and history are Task's own"
    );
    assert_eq!((plan.report.updated, plan.report.conflicts.len()), (1, 0));
    assert_eq!(plan.state.synced["/cal/u1.ics"].etag, "e2");
}

#[test]
fn stale_etag_takes_outside_change_and_records_it() {
    // Edited here since the last sync, and changed on the server too.
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::Edit {
            id: EventId("u1".into()),
            scope: event::Scope::All,
            occurrence: None,
            change: event::Change {
                title: Some("Council: my agenda".into()),
                place: Some("Room 9".into()),
                ..event::Change::default()
            },
            new_id: None,
        }],
    );
    let outside_version = resource("u1", "e2", vec![held("u1", "Council: their agenda", "2026-12-14T15:00:00Z", "e2")]);
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![outside_version]), now());
    let after = applied(&calendar, &plan.actions);
    let event = after.get(&EventId("u1".into())).expect("there");
    assert_eq!(event.title, "Council: their agenda", "the outside version wins");
    assert_eq!(event.place, "", "and so does everything else of it");
    let note = event.history.last().expect("and the loser is written down");
    assert_eq!(note.at, now());
    assert!(note.text.contains("outside calendar's version was kept"), "{}", note.text);
    assert!(
        note.text.contains("\"Council: my agenda\"") && note.text.contains("\"Room 9\""),
        "the lost values are in it: {}",
        note.text
    );
    assert_eq!(plan.report.conflicts.len(), 1);
    assert_eq!(plan.report.conflicts[0].uid, "u1");
    assert_eq!(
        plan.state.synced["/cal/u1.ics"].etag, "e2",
        "and the record moves to the server's version"
    );
}

#[test]
fn a_resource_the_server_removed_is_hidden_here_and_forgotten() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let gone = Pulled {
        removed: vec!["/cal/u1.ics".into()],
        ..pulled(vec![])
    };
    let plan = plan_pull(&calendar, "caldav", &state, &gone, now());
    let after = applied(&calendar, &plan.actions);
    assert_eq!(after.get(&EventId("u1".into())).expect("kept").tombstone, Some(now()));
    assert!(!plan.state.synced.contains_key("/cal/u1.ics"));
    assert_eq!((plan.report.tombstoned, plan.report.conflicts.len()), (1, 0));
    assert!(
        after.get(&EventId("u1".into())).expect("kept").history.is_empty(),
        "nothing was lost, so nothing to say"
    );
}

#[test]
fn a_resource_the_server_removed_that_was_edited_here_says_what_was_dropped() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::Edit {
            id: EventId("u1".into()),
            scope: event::Scope::All,
            occurrence: None,
            change: event::Change {
                title: Some("Council v2".into()),
                ..event::Change::default()
            },
            new_id: None,
        }],
    );
    let gone = Pulled {
        removed: vec!["/cal/u1.ics".into()],
        ..pulled(vec![])
    };
    let plan = plan_pull(&calendar, "caldav", &state, &gone, now());
    let after = applied(&calendar, &plan.actions);
    let event = after.get(&EventId("u1".into())).expect("kept");
    assert!(event.tombstone.is_some());
    assert!(event.history[0].text.contains("Council v2"), "{}", event.history[0].text);
    assert_eq!(plan.report.conflicts.len(), 1);
}

#[test]
fn a_changed_meeting_the_server_dropped_is_the_series_again() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    let mut moved = held("u1", "Carols", "2026-12-20T18:00:00Z", "e1");
    moved.id = EventId("u1@2026-12-20".into());
    moved.of = Some(Replaces {
        series: EventId("u1".into()),
        occurrence: date("2026-12-20"),
    });
    let (calendar, state) = synced_with(vec![series.clone(), moved]);
    let mut series_now = series;
    series_now.outside.as_mut().expect("outside").etag = Some("e2".into());
    let plan = plan_pull(
        &calendar,
        "caldav",
        &state,
        &pulled(vec![resource("u1", "e2", vec![series_now])]),
        now(),
    );
    let after = applied(&calendar, &plan.actions);
    assert!(after.get(&EventId("u1@2026-12-20".into())).is_none(), "the changed meeting is gone");
    assert!(
        after.get(&EventId("u1".into())).expect("series").except.is_empty(),
        "and that date is not left out"
    );
}

#[test]
fn a_resource_that_could_not_be_read_is_a_problem_and_nothing_more() {
    let plan = plan_pull(
        &Calendar::new(),
        "caldav",
        &state(),
        &Pulled {
            unreadable: vec![("/cal/x.ics".into(), "no UID".into())],
            ..pulled(vec![])
        },
        now(),
    );
    assert_eq!(plan.report.problems, ["/cal/x.ics: no UID"]);
    assert!(plan.actions.is_empty());
}

// ── pushing ─────────────────────────────────────────────────────────────

fn edited(calendar: &Calendar, id: &str, title: &str) -> Calendar {
    applied(
        calendar,
        &[EventAction::Edit {
            id: EventId(id.into()),
            scope: event::Scope::All,
            occurrence: None,
            change: event::Change {
                title: Some(title.into()),
                ..event::Change::default()
            },
            new_id: None,
        }],
    )
}

#[test]
fn a_new_event_made_here_is_sent_as_one_that_must_not_exist() {
    let mut mine = Event::new("mine", "Dentist", hour("2026-12-14T09:00:00Z"));
    mine.outside = Some(outside("mine", None));
    let calendar = Calendar::from_events([mine]);
    let steps = plan_push(&calendar, "caldav", &state());
    let [Step::Put(out)] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!((out.href.as_deref(), out.etag.as_deref(), out.events.len()), (None, None, 1));
}

#[test]
fn an_event_edited_here_is_sent_with_the_version_it_replaces_and_one_left_alone_is_not() {
    let (calendar, state) = synced_with(vec![
        held("u1", "Council", "2026-12-14T15:00:00Z", "e1"),
        held("u2", "Lunch", "2026-12-15T12:00:00Z", "e7"),
    ]);
    assert!(plan_push(&calendar, "caldav", &state).is_empty(), "nothing edited: nothing to send");
    let calendar = edited(&calendar, "u1", "Council v2");
    let steps = plan_push(&calendar, "caldav", &state);
    let [Step::Put(out)] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!((out.href.as_deref(), out.etag.as_deref()), (Some("/cal/u1.ics"), Some("e1")));
    assert_eq!(out.events[0].title, "Council v2");
}

#[test]
fn what_is_only_tasks_is_not_a_change_to_send() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::SetLink {
            id: EventId("u1".into()),
            link: Link::to("drive:/notes/council.md").expect("a link"),
            on: true,
        }],
    );
    assert!(plan_push(&calendar, "caldav", &state).is_empty());
}

#[test]
fn an_event_removed_here_is_removed_there_at_the_version_it_was_at() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::Delete {
            id: EventId("u1".into()),
            scope: event::Scope::All,
            occurrence: None,
        }],
    );
    assert_eq!(
        plan_push(&calendar, "caldav", &state),
        [Step::Delete {
            href: "/cal/u1.ics".into(),
            etag: Some("e1".into())
        }]
    );
}

#[test]
fn what_the_server_removed_is_not_sent_back() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::Tombstone {
            id: EventId("u1".into()),
            at: Some(now()),
        }],
    );
    assert!(plan_push(&calendar, "caldav", &state).is_empty());
}

#[test]
fn after_a_push_each_event_says_where_it_is_and_the_record_matches() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    // A meeting changed here has no outside identity of its own yet.
    let mut moved = Event::new("u1@2026-12-20", "Carols", hour("2026-12-20T18:00:00Z"));
    moved.of = Some(Replaces {
        series: EventId("u1".into()),
        occurrence: date("2026-12-20"),
    });
    let (calendar, state) = synced_with(vec![series]);
    let calendar = applied(&calendar, &[EventAction::Add { event: moved }]);
    let steps = plan_push(&calendar, "caldav", &state);
    let [Step::Put(out)] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!(out.events.len(), 2, "the changed meeting goes with its series");

    let stored = Stored {
        href: "/cal/u1.ics".into(),
        etag: "e2".into(),
    };
    let (actions, state) = sync::after_push(&calendar, "caldav", &state, "u1", &stored);
    let after = applied(&calendar, &actions);
    for id in ["u1", "u1@2026-12-20"] {
        let outside = after
            .get(&EventId(id.into()))
            .and_then(|event| event.outside.clone())
            .expect("has an identity now");
        assert_eq!(
            (outside.etag.as_deref(), outside.href.as_str(), outside.uid.as_str()),
            (Some("e2"), "/cal/u1.ics", "u1"),
            "{id}"
        );
    }
    assert!(
        plan_push(&after, "caldav", &state).is_empty(),
        "what was just sent is not sent again"
    );
}

// ── a write the server refused ──────────────────────────────────────────

#[test]
fn a_refused_write_takes_what_is_on_the_server_and_notes_what_was_dropped() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = edited(&calendar, "u1", "Council v2");
    let theirs = resource("u1", "e5", vec![held("u1", "Council (theirs)", "2026-12-14T15:00:00Z", "e5")]);
    let plan = plan_refused(&calendar, "caldav", &state, "u1", Some(&theirs), now());
    let after = applied(&calendar, &plan.actions);
    let event = after.get(&EventId("u1".into())).expect("there");
    assert_eq!(event.title, "Council (theirs)");
    assert!(event.history.last().expect("noted").text.contains("Council v2"));
    assert_eq!(plan.state.synced["/cal/u1.ics"].etag, "e5");
    assert!(
        plan_push(&after, "caldav", &plan.state).is_empty(),
        "the next push has nothing to say"
    );
}

#[test]
fn a_refused_write_of_something_the_server_no_longer_has_hides_it() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = edited(&calendar, "u1", "Council v2");
    let plan = plan_refused(&calendar, "caldav", &state, "u1", None, now());
    let after = applied(&calendar, &plan.actions);
    assert!(after.get(&EventId("u1".into())).expect("kept").tombstone.is_some());
    assert!(plan.state.synced.is_empty());
}

#[test]
fn an_event_removed_here_but_changed_on_the_server_comes_back() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = applied(
        &calendar,
        &[EventAction::Delete {
            id: EventId("u1".into()),
            scope: event::Scope::All,
            occurrence: None,
        }],
    );
    let theirs = resource("u1", "e5", vec![held("u1", "Council (theirs)", "2026-12-14T15:00:00Z", "e5")]);
    let plan = plan_refused(&calendar, "caldav", &state, "u1", Some(&theirs), now());
    let after = applied(&calendar, &plan.actions);
    let event = after.get(&EventId("u1".into())).expect("back");
    assert!(
        event.history[0].text.contains("outside version is back"),
        "{}",
        event.history[0].text
    );
}

// ── accounts ────────────────────────────────────────────────────────────

#[test]
fn calendars_a_server_lists_are_added_off_and_one_it_dropped_is_turned_off() {
    let mut have = alloc::collections::BTreeMap::new();
    let mut work = CalendarState::new("/cal/work/", "Work");
    work.enabled = true;
    let mut old = CalendarState::new("/cal/old/", "Old");
    old.enabled = true;
    have.insert(work.href.clone(), work);
    have.insert(old.href.clone(), old);
    let found = [
        RemoteCalendar {
            href: "/cal/work/".into(),
            name: "Work (renamed)".into(),
            color: Some("#112233ff".into()),
            ctag: None,
            sync_token: None,
            writable: true,
        },
        RemoteCalendar {
            href: "/cal/home/".into(),
            name: "Home".into(),
            color: None,
            ctag: None,
            sync_token: None,
            writable: true,
        },
    ];
    let merged = sync::merge_calendars(&have, &found);
    assert!(merged["/cal/work/"].enabled && merged["/cal/work/"].name == "Work (renamed)");
    assert!(!merged["/cal/home/"].enabled, "a calendar a person hasn't picked is not synced");
    assert!(
        !merged["/cal/old/"].enabled,
        "and one the server dropped is turned off, not forgotten"
    );
}

#[test]
fn a_new_resource_is_named_for_its_uid() {
    assert_eq!(
        sync::resource_href("/cal/work/", "abc-1@example.org"),
        "/cal/work/abc-1@example.org.ics"
    );
    assert_eq!(sync::resource_href("/cal/work", "a b/c"), "/cal/work/a%20b%2Fc.ics");
}

#[test]
fn credentials_never_show_in_a_debug_line() {
    let basic = Credentials::Basic {
        user: "me@example.org".into(),
        password: "hunter2-app-password".into(),
    };
    let bearer = Credentials::Bearer {
        token: "ya29.secret-token".into(),
    };
    for shown in [format!("{basic:?}"), format!("{bearer:?}")] {
        assert!(!shown.contains("hunter2") && !shown.contains("ya29"), "{shown}");
    }
    assert!(format!("{basic:?}").contains("me@example.org"), "the user name is not a secret");
}

#[test]
fn what_is_only_tasks_does_not_move_a_fingerprint_and_what_is_the_servers_does() {
    let plain = held("u1", "Council", "2026-12-14T15:00:00Z", "e1");
    let mut coloured = plain.clone();
    coloured.color = Color::Danger;
    coloured.links = vec![Link::to("drive:/x").expect("a link")];
    coloured.outside.as_mut().expect("outside").etag = Some("e9".into());
    assert_eq!(fingerprint([&plain]), fingerprint([&coloured]));
    let mut retitled = plain.clone();
    retitled.title = "Council!".into();
    assert_ne!(fingerprint([&plain]), fingerprint([&retitled]));
    let mut kept = plain.clone();
    kept.outside.as_mut().expect("outside").extra.push(("X-ROOM".into(), "9".into()));
    assert_ne!(
        fingerprint([&plain]),
        fingerprint([&kept]),
        "a kept property is part of what is sent"
    );
    assert_eq!(Since::everything(), Since::default());
    assert_eq!(
        Outgoing {
            href: None,
            etag: None,
            events: vec![]
        }
        .events
        .len(),
        0
    );
    assert_eq!(sync::uid_of(&[plain]).as_deref(), Some("u1"));
}
