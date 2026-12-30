//! The rule for how the server's changes and Task's meet, with plain values.

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use event::{Calendar, Color, Event, EventAction, EventId, Outside, Replaces};
use link::Link;
use time::{Date, FixedZones, Instant, Offset, When, Zone, Zoned};

use crate::{
    CalendarState, Credentials, Outgoing, Pulled, RemoteCalendar, Resource, Since, Stored, Synced,
    sync::{self, Absent, Planned, Sending, Step, fingerprint, plan_pull, plan_refused, settle},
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
            Synced::new(outside.etag.as_deref().expect("held"), &event.id, same),
        );
    }
    (Calendar::from_events(events), state)
}

/// What is sent, when what isn't here is known to have been deleted.
fn push(calendar: &Calendar, state: &CalendarState) -> Sending {
    sync::plan_push(calendar, "caldav", state, |_| Absent::Deleted).0
}

fn to_send(calendar: &Calendar, state: &CalendarState) -> Vec<Step> {
    push(calendar, state).steps
}

/// The calendar and the record once a plan is done, as the driver does it.
fn done(calendar: &Calendar, plan: &Planned) -> (Calendar, CalendarState) {
    let after = applied(calendar, &plan.actions);
    let (state, problems) = settle(&after, "caldav", &plan.state, &plan.whole);
    assert!(problems.is_empty(), "{problems:?}");
    (after, state)
}

fn removed_here(calendar: &Calendar, id: &str) -> Calendar {
    applied(
        calendar,
        &[EventAction::Delete {
            id: EventId(id.into()),
            scope: event::Scope::All,
            occurrence: None,
        }],
    )
}

fn changed_here(calendar: &Calendar, id: &str, change: event::Change) -> Calendar {
    applied(
        calendar,
        &[EventAction::Edit {
            id: EventId(id.into()),
            scope: event::Scope::All,
            occurrence: None,
            change,
            new_id: None,
        }],
    )
}

fn title_of(calendar: &Calendar, id: &str) -> String {
    calendar.get(&EventId(id.into())).expect("there").title.clone()
}

/// A weekly series, with the meeting of 20 December at another time.
fn service_and_carols(etag: &str) -> Vec<Event> {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", etag);
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    let mut moved = held("u1", "Carols", "2026-12-20T18:00:00Z", etag);
    moved.id = EventId("u1@2026-12-20".into());
    moved.of = Some(Replaces {
        series: EventId("u1".into()),
        occurrence: date("2026-12-20"),
    });
    vec![series, moved]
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
fn of_a_title_changed_on_both_sides_the_outsides_stays_and_mine_is_written_down() {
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
    assert_eq!(
        event.title, "Council: their agenda",
        "of a title changed on both sides the outside's wins"
    );
    assert_eq!(event.place, "Room 9", "a place given only here stays");
    let note = event.history.last().expect("and the loser is written down");
    assert_eq!(note.at, now());
    assert!(note.text.contains("outside calendar's version was kept"), "{}", note.text);
    assert!(
        note.text.contains("\"Council: my agenda\""),
        "the lost title is in it: {}",
        note.text
    );
    assert!(!note.text.contains("Room 9"), "and only what was lost: {}", note.text);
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
    let steps = to_send(&calendar, &state());
    let [Step::Put(out)] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!((out.href.as_deref(), out.etag.as_deref(), out.events.len()), (None, None, 1));
}

#[test]
fn an_event_edited_here_is_sent_with_the_version_it_replaces_and_one_left_alone_is_not() {
    let (calendar, state) = synced_with(vec![
        held("u1", "Council", "2026-12-14T15:00:00Z", "e1"),
        held("u2", "Lunch", "2026-12-15T12:00:00Z", "e7"),
    ]);
    assert!(to_send(&calendar, &state).is_empty(), "nothing edited: nothing to send");
    let calendar = edited(&calendar, "u1", "Council v2");
    let steps = to_send(&calendar, &state);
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
    assert!(to_send(&calendar, &state).is_empty());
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
        to_send(&calendar, &state),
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
    assert!(to_send(&calendar, &state).is_empty());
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
    let steps = to_send(&calendar, &state);
    let [Step::Put(out)] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!(out.events.len(), 2, "the changed meeting goes with its series");

    let stored = Stored {
        href: "/cal/u1.ics".into(),
        etag: "e2".into(),
        kept: None,
    };
    let (actions, state) = sync::after_push(&calendar, &state, &out.events, &stored);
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
    assert!(to_send(&after, &state).is_empty(), "what was just sent is not sent again");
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
    assert!(to_send(&after, &plan.state).is_empty(), "the next push has nothing to say");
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

// ── two edits of one event ──────────────────────────────────────────────

/// `event` as the server has it after a guest answered.
fn answered(mut event: Event, etag: &str) -> Event {
    let outside = event.outside.as_mut().expect("outside");
    outside.etag = Some(etag.into());
    outside.extra = vec![("ATTENDEE;PARTSTAT=ACCEPTED".into(), "mailto:guest@example.org".into())];
    event
}

#[test]
fn a_new_time_given_here_stands_and_goes_out_when_a_guest_only_answered_there() {
    let council = held("u1", "Council", "2026-12-14T15:00:00Z", "e1");
    let (calendar, state) = synced_with(vec![council.clone()]);
    let calendar = changed_here(
        &calendar,
        "u1",
        event::Change {
            when: Some(hour("2026-12-14T16:00:00Z")),
            ..event::Change::default()
        },
    );
    let plan = plan_pull(
        &calendar,
        "caldav",
        &state,
        &pulled(vec![resource("u1", "e2", vec![answered(council, "e2")])]),
        now(),
    );
    let (after, state) = done(&calendar, &plan);
    let event = after.get(&EventId("u1".into())).expect("there");
    assert_eq!(event.when, hour("2026-12-14T16:00:00Z"), "my new time stands");
    assert!(plan.report.conflicts.is_empty() && event.history.is_empty(), "nothing was lost");
    let sent = to_send(&after, &state);
    let [Step::Put(out)] = sent.as_slice() else { panic!("{sent:?}") };
    assert_eq!(out.etag.as_deref(), Some("e2"), "sent over the version the guest answered on");
    assert_eq!(out.events[0].when, hour("2026-12-14T16:00:00Z"));
    assert_eq!(
        out.events[0].outside.as_ref().expect("outside").extra.len(),
        1,
        "with the guest's answer in it"
    );
}

#[test]
fn a_title_changed_there_and_a_place_changed_here_are_both_kept() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = changed_here(
        &calendar,
        "u1",
        event::Change {
            place: Some("Room 9".into()),
            ..event::Change::default()
        },
    );
    let theirs = resource("u1", "e2", vec![held("u1", "Council meeting", "2026-12-14T15:00:00Z", "e2")]);
    let plan = plan_refused(&calendar, "caldav", &state, "u1", Some(&theirs), now());
    let (after, state) = done(&calendar, &plan);
    let event = after.get(&EventId("u1".into())).expect("there");
    assert_eq!((event.title.as_str(), event.place.as_str()), ("Council meeting", "Room 9"));
    assert!(plan.report.conflicts.is_empty());
    assert_eq!(to_send(&after, &state).len(), 1, "and mine goes out");
}

#[test]
fn a_meeting_moved_here_stays_when_the_series_was_renamed_there() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    let (calendar, state) = synced_with(vec![series.clone()]);
    let calendar = applied(
        &calendar,
        &[EventAction::Edit {
            id: EventId("u1".into()),
            scope: event::Scope::This,
            occurrence: Some(date("2026-12-20")),
            change: event::Change {
                when: Some(hour("2026-12-20T18:00:00Z")),
                ..event::Change::default()
            },
            new_id: None,
        }],
    );
    series.title = "Worship".into();
    series.outside.as_mut().expect("outside").etag = Some("e2".into());
    let plan = plan_pull(
        &calendar,
        "caldav",
        &state,
        &pulled(vec![resource("u1", "e2", vec![series])]),
        now(),
    );
    let (after, state) = done(&calendar, &plan);
    let moved = after
        .get(&EventId("u1@2026-12-20".into()))
        .expect("my change of that meeting is here still");
    assert_eq!(moved.when, hour("2026-12-20T18:00:00Z"));
    assert_eq!(moved.title, "Worship", "and it is called what its series is called now");
    assert!(plan.report.conflicts.is_empty(), "{:?}", plan.report.conflicts);
    let sent = to_send(&after, &state);
    let [Step::Put(out)] = sent.as_slice() else { panic!("{sent:?}") };
    assert_eq!(out.events.len(), 2);
}

#[test]
fn a_meeting_taken_out_here_stays_out_when_a_guest_only_answered_there() {
    let both = service_and_carols("e1");
    let (calendar, state) = synced_with(both.clone());
    let calendar = applied(
        &calendar,
        &[EventAction::Delete {
            id: EventId("u1@2026-12-20".into()),
            scope: event::Scope::This,
            occurrence: None,
        }],
    );
    let there: Vec<Event> = both.into_iter().map(|event| answered(event, "e2")).collect();
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![resource("u1", "e2", there)]), now());
    let (after, state) = done(&calendar, &plan);
    assert_eq!(after.len(), 1, "the meeting isn't back");
    assert!(
        after
            .get(&EventId("u1".into()))
            .expect("series")
            .except
            .contains(&date("2026-12-20"))
    );
    assert!(plan.report.conflicts.is_empty());
    assert_eq!(to_send(&after, &state).len(), 1);
}

#[test]
fn a_date_left_out_here_and_another_left_out_there_are_both_left_out() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    series.except = [date("2026-12-13")].into();
    let (calendar, state) = synced_with(vec![series.clone()]);
    let calendar = applied(
        &calendar,
        &[EventAction::Skip {
            id: EventId("u1".into()),
            date: date("2026-12-20"),
            on: true,
        }],
    );
    // There, 27 December is left out and 13 December is back.
    series.except = [date("2026-12-27")].into();
    series.outside.as_mut().expect("outside").etag = Some("e2".into());
    let plan = plan_pull(
        &calendar,
        "caldav",
        &state,
        &pulled(vec![resource("u1", "e2", vec![series])]),
        now(),
    );
    let (after, _) = done(&calendar, &plan);
    assert_eq!(
        after.get(&EventId("u1".into())).expect("there").except,
        [date("2026-12-20"), date("2026-12-27")].into()
    );
    assert!(plan.report.conflicts.is_empty());
}

#[test]
fn a_meeting_changed_on_both_sides_is_the_outsides_and_what_mine_said_can_be_read() {
    let (calendar, state) = synced_with(service_and_carols("e1"));
    let calendar = applied(
        &calendar,
        &[EventAction::Edit {
            id: EventId("u1@2026-12-20".into()),
            scope: event::Scope::This,
            occurrence: None,
            change: event::Change {
                when: Some(hour("2026-12-20T17:00:00Z")),
                ..event::Change::default()
            },
            new_id: None,
        }],
    );
    let mut there = service_and_carols("e2");
    there[1].when = hour("2026-12-20T20:00:00Z");
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![resource("u1", "e2", there)]), now());
    let (after, state) = done(&calendar, &plan);
    assert_eq!(
        after.get(&EventId("u1@2026-12-20".into())).expect("there").when,
        hour("2026-12-20T20:00:00Z")
    );
    let note = &after.get(&EventId("u1".into())).expect("series").history[0].text;
    assert!(
        note.contains("the meeting of 2026-12-20: when 2026-12-20 17:00"),
        "which meeting, and the time it had: {note}"
    );
    assert!(to_send(&after, &state).is_empty());
}

#[test]
fn a_change_there_after_a_removal_here_brings_it_back_only_when_something_task_shows_changed() {
    let council = held("u1", "Council", "2026-12-14T15:00:00Z", "e1");
    let (calendar, state) = synced_with(vec![council.clone()]);
    let calendar = removed_here(&calendar, "u1");
    let guest = resource("u1", "e2", vec![answered(council, "e2")]);
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![guest]), now());
    let (after, state) = done(&calendar, &plan);
    assert!(after.is_empty(), "a guest's answer doesn't undo my removal");
    assert_eq!(
        to_send(&after, &state),
        [Step::Delete {
            href: "/cal/u1.ics".into(),
            etag: Some("e2".into())
        }]
    );

    let renamed = resource("u1", "e3", vec![held("u1", "Council, urgent", "2026-12-14T15:00:00Z", "e3")]);
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![renamed]), now());
    let (after, state) = done(&calendar, &plan);
    let event = after.get(&EventId("u1".into())).expect("back");
    assert!(event.history[0].text.contains("outside version is back"));
    assert!(to_send(&after, &state).is_empty());
}

// ── which resource is which event ───────────────────────────────────────

#[test]
fn an_event_whose_file_moved_on_the_server_is_the_same_event_and_not_hidden() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let mut event = held("u1", "Council", "2026-12-14T16:00:00Z", "e2");
    event.outside.as_mut().expect("outside").href = "/cal/new.ics".into();
    let moved = Pulled {
        removed: vec!["/cal/u1.ics".into()],
        ..pulled(vec![Resource {
            href: "/cal/new.ics".into(),
            etag: "e2".into(),
            events: vec![event],
        }])
    };
    let plan = plan_pull(&calendar, "caldav", &state, &moved, now());
    let (after, state) = done(&calendar, &plan);
    let event = after.get(&EventId("u1".into())).expect("the same event");
    assert_eq!((event.tombstone, after.len()), (None, 1));
    assert_eq!(event.when, hour("2026-12-14T16:00:00Z"));
    assert_eq!(state.synced.keys().collect::<Vec<_>>(), ["/cal/new.ics"]);
    assert!(to_send(&after, &state).is_empty());
}

/// `u1` in another file of the same calendar.
fn twin(etag: &str) -> Resource {
    let mut event = held("u1", "Council (copy)", "2026-12-14T15:00:00Z", etag);
    event.outside.as_mut().expect("outside").href = "/cal/copy.ics".into();
    Resource {
        href: "/cal/copy.ics".into(),
        etag: etag.into(),
        events: vec![event],
    }
}

#[test]
fn of_two_files_with_one_uid_one_is_shown_and_neither_is_changed_or_removed() {
    let first = resource("u1", "e1", vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let plan = plan_pull(&Calendar::new(), "caldav", &state(), &pulled(vec![first, twin("e9")]), now());
    let (calendar, state) = done(&Calendar::new(), &plan);
    assert_eq!(calendar.len(), 1);
    assert!(plan.report.problems[0].contains("/cal/copy.ics"), "{:?}", plan.report.problems);
    assert!(to_send(&calendar, &state).is_empty(), "nothing is sent or removed");

    // The second one listed by itself, later: the same.
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![twin("e10")]), now());
    let (calendar, state) = done(&calendar, &plan);
    assert_eq!(title_of(&calendar, "u1"), "Council");
    assert!(to_send(&calendar, &state).is_empty());
    assert_eq!((&state.sync_token, &state.ctag), (&None, &None), "it is looked for again");

    // And once the first is gone, the second is the event.
    let gone = Pulled {
        removed: vec!["/cal/u1.ics".into()],
        ..pulled(vec![twin("e10")])
    };
    let plan = plan_pull(&calendar, "caldav", &state, &gone, now());
    let (calendar, _) = done(&calendar, &plan);
    let event = calendar.get(&EventId("u1".into())).expect("there");
    assert_eq!((event.title.as_str(), event.tombstone), ("Council (copy)", None));
}

/// An invitation to single meetings of a series that isn't in the file.
fn invited(starts: &[(&str, &str)], etag: &str) -> Vec<Event> {
    starts
        .iter()
        .map(|(id, start)| {
            let mut event = held("theirs", "Rehearsal", start, etag);
            event.id = EventId(format!("theirs@{id}"));
            event.outside.as_mut().expect("outside").extra = vec![("RECURRENCE-ID".into(), (*start).to_string())];
            event
        })
        .collect()
}

#[test]
fn two_single_meetings_of_someone_elses_series_are_both_here_and_nothing_is_sent_back() {
    let meetings = [
        ("2026-12-14", "2026-12-14T19:00:00Z"),
        ("2026-12-21", "2026-12-21T19:00:00Z"),
        // Two on one day.
        ("2026-12-21", "2026-12-21T09:00:00Z"),
    ];
    let remote = resource("theirs", "e1", invited(&meetings, "e1"));
    let plan = plan_pull(&Calendar::new(), "caldav", &state(), &pulled(vec![remote]), now());
    let (calendar, state) = done(&Calendar::new(), &plan);
    assert_eq!(calendar.len(), 3, "each meeting is an event");
    assert!(to_send(&calendar, &state).is_empty());

    // One is renamed there: the other two stay as they are.
    let mut there = invited(&meetings, "e2");
    there[1].title = "Dress rehearsal".into();
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![resource("theirs", "e2", there)]), now());
    let (calendar, state) = done(&calendar, &plan);
    let mut titles: Vec<&str> = calendar.iter().map(|event| event.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["Dress rehearsal", "Rehearsal", "Rehearsal"]);
    assert!(to_send(&calendar, &state).is_empty());
}

// ── never a deletion by guess ───────────────────────────────────────────

#[test]
fn an_event_that_is_only_missing_here_is_never_removed_there() {
    let (_, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let empty = Calendar::new();
    let (sending, kept) = sync::plan_push(&empty, "caldav", &state, |_| Absent::Unreadable);
    assert!(sending.steps.is_empty() && sending.problems.len() == 1, "{sending:?}");
    assert_eq!(kept, state, "it is known still, and nothing more is asked");

    let (sending, kept) = sync::plan_push(&empty, "caldav", &state, |_| Absent::Unknown);
    assert!(sending.steps.is_empty() && sending.problems.len() == 1, "{sending:?}");
    assert!(
        kept.synced.is_empty() && kept.sync_token.is_none() && kept.ctag.is_none(),
        "the server is asked for it again"
    );
}

#[test]
fn an_account_known_by_another_name_removes_nothing() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let (sending, _) = sync::plan_push(&calendar, "google", &state, |_| Absent::Deleted);
    assert!(sending.steps.is_empty(), "the event is here: {sending:?}");
    assert_eq!(sending.problems.len(), 1);
}

#[test]
fn many_removals_at_once_are_not_sent_and_are_reported() {
    let names: Vec<String> = (0..20).map(|n| format!("u{n}")).collect();
    let events = names.iter().map(|uid| held(uid, "Council", "2026-12-14T15:00:00Z", "e1")).collect();
    let (mut calendar, state) = synced_with(events);
    for uid in &names[..sync::HANDFUL] {
        calendar = removed_here(&calendar, uid);
    }
    assert_eq!(
        push(&calendar, &state).steps.len(),
        sync::HANDFUL,
        "a handful is a person tidying up"
    );
    let calendar = removed_here(&calendar, "u19");
    let sending = push(&calendar, &state);
    assert!(sending.steps.is_empty(), "{:?}", sending.steps);
    assert!(sending.problems[0].contains("6 of 20"), "{:?}", sending.problems);

    // Most of a small calendar is as much.
    let (small, state) = synced_with(vec![
        held("a", "A", "2026-12-14T15:00:00Z", "e1"),
        held("b", "B", "2026-12-14T15:00:00Z", "e1"),
        held("c", "C", "2026-12-14T15:00:00Z", "e1"),
    ]);
    let small = removed_here(&removed_here(&small, "a"), "b");
    assert!(push(&small, &state).steps.is_empty());
}

/// The record as the version before this one wrote it.
fn before_parts(mut state: CalendarState) -> CalendarState {
    for synced in state.synced.values_mut() {
        *synced = Synced {
            etag: synced.etag.clone(),
            fingerprint: synced.fingerprint.clone(),
            ..Synced::default()
        };
    }
    state
}

#[test]
fn a_record_from_an_earlier_version_is_read_and_completed_and_removes_nothing() {
    let (calendar, state) = synced_with(vec![
        held("u1", "Council", "2026-12-14T15:00:00Z", "e1"),
        held("u2", "Lunch", "2026-12-15T12:00:00Z", "e1"),
    ]);
    let old = before_parts(state.clone());
    let read: Synced = serde_json::from_str(r#"{"etag":"e1","fingerprint":"00ff"}"#).expect("an earlier version's");
    assert_eq!((read.id, read.parts.len()), (None, 0));

    let calendar = removed_here(&calendar, "u2");
    let plan = plan_pull(&calendar, "caldav", &old, &pulled(vec![]), now());
    let (after, now_kept) = done(&calendar, &plan);
    assert_eq!(now_kept.synced["/cal/u1.ics"], state.synced["/cal/u1.ics"], "completed");
    assert!(!now_kept.synced.contains_key("/cal/u2.ics"), "nothing says why it isn't here");
    assert_eq!(now_kept.sync_token, None, "so the server is asked for it again");
    assert!(to_send(&after, &now_kept).is_empty());
}

#[test]
fn a_resource_of_which_an_event_could_not_be_kept_is_not_sent_in_its_place() {
    let both = service_and_carols("e1");
    let plan = plan_pull(
        &Calendar::new(),
        "caldav",
        &state(),
        &pulled(vec![resource("u1", "e1", both.clone())]),
        now(),
    );
    // The changed meeting is refused, say.
    let half = Calendar::from_events([both[0].clone()]);
    let (state, problems) = settle(&half, "caldav", &plan.state, &plan.whole);
    assert_eq!(problems.len(), 1);
    assert!(
        to_send(&half, &state).is_empty(),
        "the series alone would take that meeting off the server"
    );

    // The next time it is listed, the rest of it comes in.
    let plan = plan_pull(&half, "caldav", &state, &pulled(vec![resource("u1", "e1", both)]), now());
    let (after, state) = done(&half, &plan);
    assert_eq!(after.len(), 2);
    assert!(to_send(&after, &state).is_empty());
}

#[test]
fn a_zone_the_store_knows_by_another_name_is_not_an_event_it_could_not_keep() {
    let mut rehearsal = held("u1", "Rehearsal", "2026-12-14T15:00:00Z", "e1");
    let said = |zone: &str| {
        let start = Zoned::new(at("2026-12-14T15:00:00Z"), Zone::new(zone), Offset::hours_minutes(-8, 0));
        When::Timed {
            end: start.plus(time::Duration::hours(1)),
            start,
        }
    };
    rehearsal.when = said("local");
    let pull = pulled(vec![resource("u1", "e1", vec![rehearsal.clone()])]);
    let plan = plan_pull(&Calendar::new(), "caldav", &state(), &pull, now());
    rehearsal.when = said("America/Los_Angeles");
    let (state, problems) = settle(&Calendar::from_events([rehearsal.clone()]), "caldav", &plan.state, &plan.whole);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(state.synced.contains_key("/cal/u1.ics"));

    rehearsal.when = hour("2026-12-14T15:00:00Z");
    let (_, problems) = settle(&Calendar::from_events([rehearsal]), "caldav", &plan.state, &plan.whole);
    assert_eq!(problems.len(), 1, "another hour on the wall is another time");
}

#[test]
fn an_event_cancelled_on_the_server_stays_hidden_when_it_changes_there() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let mut cancelled = held("u1", "Council", "2026-12-14T15:00:00Z", "e2");
    cancelled.tombstone = Some(at("2026-12-10T12:00:00Z"));
    let plan = plan_pull(
        &calendar,
        "caldav",
        &state,
        &pulled(vec![resource("u1", "e2", vec![cancelled])]),
        now(),
    );
    let (calendar, state) = done(&calendar, &plan);
    let hidden = |calendar: &Calendar| calendar.get(&EventId("u1".into())).expect("kept").tombstone.is_some();
    assert!(hidden(&calendar));

    let back = held("u1", "Council", "2026-12-14T15:00:00Z", "e3");
    let plan = plan_pull(&calendar, "caldav", &state, &pulled(vec![resource("u1", "e3", vec![back])]), now());
    assert!(!hidden(&done(&calendar, &plan).0), "it takes place after all");
}

// ── what goes out ───────────────────────────────────────────────────────

#[test]
fn an_edit_made_while_a_push_is_under_way_goes_out_next_time() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = edited(&calendar, "u1", "Council, 15:00");
    let sent = to_send(&calendar, &state);
    let [Step::Put(out)] = sent.as_slice() else { panic!("{sent:?}") };
    // Dragged once more before the server has answered.
    let calendar = edited(&calendar, "u1", "Council, 16:00");
    let stored = Stored {
        href: "/cal/u1.ics".into(),
        etag: "e2".into(),
        kept: None,
    };
    let (actions, state) = sync::after_push(&calendar, &state, &out.events, &stored);
    let calendar = applied(&calendar, &actions);
    let again = to_send(&calendar, &state);
    let [Step::Put(out)] = again.as_slice() else { panic!("{again:?}") };
    assert_eq!((out.events[0].title.as_str(), out.etag.as_deref()), ("Council, 16:00", Some("e2")));
}

#[test]
fn a_meeting_changed_here_goes_out_with_its_series_guests_and_only_once() {
    let mut series = held("u1", "Service", "2026-12-06T10:00:00Z", "e1");
    series.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    series.outside.as_mut().expect("outside").extra = vec![
        ("ATTENDEE;PARTSTAT=ACCEPTED".into(), "mailto:guest@example.org".into()),
        ("RDATE;VALUE=DATE".into(), "20261224".into()),
    ];
    let (calendar, state) = synced_with(vec![series]);
    let calendar = applied(
        &calendar,
        &[EventAction::Edit {
            id: EventId("u1".into()),
            scope: event::Scope::This,
            occurrence: Some(date("2026-12-20")),
            change: event::Change {
                when: Some(hour("2026-12-20T18:00:00Z")),
                ..event::Change::default()
            },
            new_id: None,
        }],
    );
    let sent = to_send(&calendar, &state);
    let [Step::Put(out)] = sent.as_slice() else { panic!("{sent:?}") };
    let names: Vec<&str> = out.events[1]
        .outside
        .as_ref()
        .expect("outside")
        .extra
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["ATTENDEE;PARTSTAT=ACCEPTED"], "the guests, and not the series' own dates");
    let stored = Stored {
        href: "/cal/u1.ics".into(),
        etag: "e2".into(),
        kept: None,
    };
    let (actions, state) = sync::after_push(&calendar, &state, &out.events, &stored);
    assert!(to_send(&applied(&calendar, &actions), &state).is_empty());
}

#[test]
fn what_the_server_made_of_what_it_was_sent_is_taken_in() {
    let (calendar, state) = synced_with(vec![held("u1", "Council", "2026-12-14T15:00:00Z", "e1")]);
    let calendar = edited(&calendar, "u1", "Council v2");
    let sent = to_send(&calendar, &state);
    let [Step::Put(out)] = sent.as_slice() else { panic!("{sent:?}") };
    let mut theirs = held("u1", "Council v2", "2026-12-14T15:00:00Z", "e2");
    theirs.place = "https://meet.example.org/abc".into();
    let kept = resource("u1", "e2", vec![theirs]);
    let stored = Stored {
        href: "/cal/u1.ics".into(),
        etag: "e2".into(),
        kept: Some(kept.clone()),
    };
    let (actions, state) = sync::after_push(&calendar, &state, &out.events, &stored);
    let calendar = applied(&calendar, &actions);
    let plan = sync::plan_kept(&calendar, "caldav", &state, "u1", &kept, now());
    let (after, state) = done(&calendar, &plan);
    let event = after.get(&EventId("u1".into())).expect("there");
    assert_eq!(event.place, "https://meet.example.org/abc");
    assert!(event.history.is_empty() && plan.report.conflicts.is_empty());
    assert!(to_send(&after, &state).is_empty());
}

#[test]
fn a_new_event_the_server_would_not_take_is_kept_here() {
    let mut mine = Event::new("mine", "Dentist", hour("2026-12-14T09:00:00Z"));
    mine.outside = Some(outside("mine", None));
    let calendar = Calendar::from_events([mine]);
    let plan = plan_refused(&calendar, "caldav", &state(), "mine", None, now());
    assert!(plan.actions.is_empty(), "nothing hides it: {:?}", plan.actions);
    assert_eq!(plan.report.problems.len(), 1);
}

// ── accounts ────────────────────────────────────────────────────────────

#[test]
fn calendars_a_server_lists_are_added_off_and_one_missing_from_a_listing_stays_chosen() {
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
        merged["/cal/old/"].enabled,
        "one listing without it doesn't undo what a person chose"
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
