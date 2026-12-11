use alloc::{string::ToString, vec, vec::Vec};

use time::{DateTime, FixedZones, Offset, Rules, ZoneTable};

use super::*;

fn date(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn utc(text: &str) -> time::Zoned {
    time::Zoned::utc(at(text))
}

fn ny() -> Zone {
    Zone::new("America/New_York")
}

fn new_york() -> ZoneTable {
    ZoneTable::new().with(
        "America/New_York",
        Rules {
            initial: Offset(-5 * 3600),
            changes: vec![
                (at("2026-03-08T07:00:00Z"), Offset(-4 * 3600)),
                (at("2026-11-01T06:00:00Z"), Offset(-5 * 3600)),
            ],
        },
    )
}

fn id(text: &str) -> EventId {
    EventId(text.to_string())
}

/// One hour on `day` (UTC), starting at `clock`.
fn hour(day: &str, clock: &str) -> When {
    let start = utc(&alloc::format!("{day}T{clock}:00Z"));
    When::Timed {
        end: start.plus(Duration::hours(1)),
        start,
    }
}

fn weekly(event_id: &str, title: &str, day: &str, clock: &str, rule: &str) -> Event {
    let mut event = Event::new(event_id, title, hour(day, clock));
    event.recurrence = Some(Recurrence::new(rule));
    event
}

fn everything() -> Window {
    Window::new(at("2026-01-01T00:00:00Z"), at("2027-01-01T00:00:00Z"), Zone::utc())
}

fn day(from: &str, to: &str) -> Window {
    Window::new(
        at(&alloc::format!("{from}T00:00:00Z")),
        at(&alloc::format!("{to}T00:00:00Z")),
        Zone::utc(),
    )
}

fn with(events: impl IntoIterator<Item = Event>) -> Calendar {
    Calendar::from_events(events)
}

fn run(calendar: &Calendar, action: EventAction) -> Calendar {
    calendar.apply(&FixedZones, &action).expect("the action is allowed")
}

fn refused(calendar: &Calendar, action: EventAction) -> EventError {
    calendar.apply(&FixedZones, &action).expect_err("the action is refused")
}

fn titles(shown: &[Shown]) -> Vec<&str> {
    shown.iter().map(|shown| shown.event.title.as_str()).collect()
}

fn dates(shown: &[Shown]) -> Vec<Date> {
    shown.iter().map(|shown| shown.event.when.start_date()).collect()
}

fn edit(series: &str, scope: Scope, occurrence: &str, change: Change) -> EventAction {
    EventAction::Edit {
        id: id(series),
        scope,
        occurrence: Some(date(occurrence)),
        change,
        new_id: None,
    }
}

fn retitle(title: &str) -> Change {
    Change {
        title: Some(title.to_string()),
        ..Change::default()
    }
}

// ── ported from Drive's `calendar(from, to)` ────────────────────────────

#[test]
fn a_recurring_event_shows_every_meeting_in_a_range() {
    let calendar = with([weekly("service", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY;BYDAY=SU")]);
    let shown = calendar.range(&FixedZones, &day("2026-11-08", "2026-11-30"), &[]);
    assert_eq!(
        dates(&shown),
        vec![date("2026-11-08"), date("2026-11-15"), date("2026-11-22"), date("2026-11-29")]
    );
    assert!(shown.iter().all(|shown| shown.generated && shown.series == Some(id("service"))));
    assert_eq!(shown[0].id, id("service@2026-11-08"));
    assert!(shown[0].event.recurrence.is_none(), "a laid-out meeting doesn't repeat");
}

#[test]
fn removing_a_series_removes_every_meeting_and_keeps_the_rest() {
    let calendar = with([
        weekly("service", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY;BYDAY=SU"),
        Event::new("dinner", "Dinner", hour("2026-11-10", "18:00")),
    ]);
    let calendar = run(
        &calendar,
        EventAction::Delete {
            id: id("service"),
            scope: Scope::All,
            occurrence: None,
        },
    );
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(titles(&shown), vec!["Dinner"]);
}

// ── ported from old Task's expand_rrule ─────────────────────────────────

#[test]
fn a_weekly_rule_on_given_days() {
    let calendar = with([weekly("a", "Band", "2026-11-02", "19:00", "FREQ=WEEKLY;BYDAY=MO,WE")]);
    let shown = calendar.range(&FixedZones, &day("2026-11-02", "2026-11-16"), &[]);
    assert_eq!(
        dates(&shown),
        vec![date("2026-11-02"), date("2026-11-04"), date("2026-11-09"), date("2026-11-11")]
    );
}

#[test]
fn a_biweekly_rule_skips_the_off_weeks() {
    let calendar = with([weekly("a", "Sync", "2026-11-02", "09:00", "FREQ=WEEKLY;INTERVAL=2")]);
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-12-01"), &[]);
    assert_eq!(dates(&shown), vec![date("2026-11-02"), date("2026-11-16"), date("2026-11-30")]);
}

#[test]
fn a_monthly_rule_keeps_the_day_of_the_month() {
    let calendar = with([weekly("a", "Rent", "2026-01-15", "09:00", "FREQ=MONTHLY")]);
    let shown = calendar.range(&FixedZones, &day("2026-01-01", "2026-04-01"), &[]);
    assert_eq!(dates(&shown), vec![date("2026-01-15"), date("2026-02-15"), date("2026-03-15")]);
}

#[test]
fn a_bad_rule_shows_the_event_once_as_stored() {
    let calendar = with([weekly("a", "Odd", "2026-11-02", "09:00", "FREQ=SOMETIMES")]);
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(shown.len(), 1);
    assert!(!shown[0].generated);
    assert_eq!(
        calendar.get(&id("a")).unwrap().recurrence.as_ref().unwrap().raw(),
        "FREQ=SOMETIMES",
        "the raw rule is kept for the round trip"
    );
}

#[test]
fn a_rule_task_cannot_expand_shows_once_and_is_kept_raw() {
    let raw = "FREQ=MONTHLY;BYDAY=MO;BYSETPOS=2";
    let recurrence = Recurrence::new(&alloc::format!("RRULE:{raw}"));
    assert_eq!(recurrence.raw(), raw);
    let json = serde_json::to_string(&recurrence).unwrap();
    assert_eq!(json, alloc::format!("\"{raw}\""));
    assert_eq!(serde_json::from_str::<Recurrence>(&json).unwrap().raw(), raw);
}

// ── time, zones, sorting ────────────────────────────────────────────────

#[test]
fn a_repeating_evening_stays_on_the_wall_across_the_clocks_changing() {
    let zones = new_york();
    let start = zones
        .at_local(&ny(), DateTime::new(date("2026-10-25"), "19:00".parse().unwrap()))
        .unwrap();
    let mut event = Event::new(
        "band",
        "Band",
        When::Timed {
            end: start.plus(Duration::hours(2)),
            start,
        },
    );
    event.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    let calendar = with([event]);
    let shown = calendar.range(&zones, &day("2026-10-25", "2026-11-10"), &[]);
    let walls: Vec<_> = shown
        .iter()
        .map(|shown| match &shown.event.when {
            When::Timed { start, .. } => (start.local().time.to_string(), start.instant),
            When::AllDay { .. } => panic!("timed"),
        })
        .collect();
    assert_eq!(walls.len(), 3);
    assert!(walls.iter().all(|(wall, _)| wall == "19:00"), "19:00 stays 19:00: {walls:?}");
    assert_eq!(walls[0].1, at("2026-10-25T23:00:00Z"), "still summer time");
    assert_eq!(
        walls[1].1,
        at("2026-11-02T00:00:00Z"),
        "the week the clocks went back, a one-hour-later instant: 19:00 EST is 00:00Z"
    );
}

#[test]
fn the_range_is_sorted_by_instant_not_by_text() {
    let early = Event::new("a", "Late text", hour("2026-11-10", "19:30"));
    let late = Event::new("b", "Early text", hour("2026-11-10", "10:30"));
    let noon = Event::new("c", "Noon", hour("2026-11-10", "12:00"));
    let shown = with([early, late, noon]).range(&FixedZones, &everything(), &[]);
    assert_eq!(titles(&shown), vec!["Early text", "Noon", "Late text"]);
}

#[test]
fn the_range_includes_its_start_and_leaves_out_its_end() {
    let calendar = with([
        Event::new("a", "Ends at start", hour("2026-11-10", "09:00")),
        Event::new("b", "Starts at end", hour("2026-11-10", "11:00")),
        Event::new("c", "Inside", hour("2026-11-10", "10:00")),
    ]);
    let window = Window::new(at("2026-11-10T10:00:00Z"), at("2026-11-10T11:00:00Z"), Zone::utc());
    let shown = calendar.range(&FixedZones, &window, &[]);
    assert_eq!(titles(&shown), vec!["Inside"]);
}

#[test]
fn an_all_day_event_covers_whole_days_of_the_viewers_zone() {
    let mut trip = Event::new(
        "trip",
        "Trip",
        When::AllDay {
            first: date("2026-11-10"),
            days: 2,
        },
    );
    trip.color = Color::Info;
    let calendar = with([trip]);
    assert_eq!(calendar.range(&FixedZones, &day("2026-11-11", "2026-11-12"), &[]).len(), 1);
    assert_eq!(calendar.range(&FixedZones, &day("2026-11-12", "2026-11-13"), &[]).len(), 0);
}

#[test]
fn every_event_shows_whatever_its_id() {
    let calendar = with([
        Event::new("studio:set:cya_2026-11-19", "Set", hour("2026-11-19", "19:00")),
        Event::new("550e8400-e29b-41d4-a716-446655440000", "Uuid", hour("2026-11-19", "20:00")),
        Event::new("weird id / with ?", "Odd", hour("2026-11-19", "21:00")),
    ]);
    assert_eq!(calendar.range(&FixedZones, &everything(), &[]).len(), 3);
}

#[test]
fn another_apps_events_show_without_being_stored() {
    let mut meal = Event::new("season:meal:1", "Dinner", hour("2026-11-10", "18:00"));
    meal.app = Some(app_event("season", "/season/meal/1", true));
    let calendar = Calendar::new();
    let shown = calendar.range(&FixedZones, &everything(), &[meal]);
    assert_eq!(titles(&shown), vec!["Dinner"]);
    assert!(calendar.is_empty());
}

// ── overrides, skips ────────────────────────────────────────────────────

fn series_with_override() -> Calendar {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    run(
        &calendar,
        edit(
            "s",
            Scope::This,
            "2026-11-08",
            Change {
                when: Some(hour("2026-11-08", "16:00")),
                ..retitle("Service (evening)")
            },
        ),
    )
}

#[test]
fn an_override_replaces_its_meeting() {
    let calendar = series_with_override();
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-11-16"), &[]);
    assert_eq!(titles(&shown), vec!["Service", "Service (evening)", "Service"]);
    let moved = &shown[1];
    assert!(!moved.generated);
    assert_eq!(moved.id, id("s@2026-11-08"));
    assert_eq!(moved.occurrence, Some(date("2026-11-08")));
    assert_eq!(
        calendar.get(&id("s@2026-11-08")).unwrap().of,
        Some(Replaces {
            series: id("s"),
            occurrence: date("2026-11-08")
        })
    );
}

#[test]
fn an_override_moved_out_of_the_window_leaves_it_and_one_moved_in_shows() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    // The Nov 8 meeting moves to Nov 20; the Nov 15 one is untouched.
    let calendar = run(
        &calendar,
        edit(
            "s",
            Scope::This,
            "2026-11-08",
            Change {
                when: Some(hour("2026-11-20", "10:00")),
                ..Change::default()
            },
        ),
    );
    let early = calendar.range(&FixedZones, &day("2026-11-07", "2026-11-10"), &[]);
    assert!(early.is_empty(), "the original date no longer has the meeting: {early:?}");
    let late = calendar.range(&FixedZones, &day("2026-11-19", "2026-11-22"), &[]);
    assert_eq!(dates(&late), vec![date("2026-11-20")]);
    assert_eq!(
        late[0].occurrence,
        Some(date("2026-11-08")),
        "it still knows the meeting it replaces"
    );
}

#[test]
fn skipping_on_two_devices_merges_and_skipping_off_restores() {
    let base = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let one = run(
        &base,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-08"),
            on: true,
        },
    );
    let two = run(
        &base,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-15"),
            on: true,
        },
    );
    // The merge of the two is the union: skips are a set.
    let mut merged = one.get(&id("s")).unwrap().clone();
    merged.except.extend(two.get(&id("s")).unwrap().except.iter().copied());
    let merged = with([merged]);
    assert_eq!(
        dates(&merged.range(&FixedZones, &day("2026-11-01", "2026-11-23"), &[])),
        vec![date("2026-11-01"), date("2026-11-22")]
    );
    let back = run(
        &merged,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-08"),
            on: false,
        },
    );
    assert_eq!(
        dates(&back.range(&FixedZones, &day("2026-11-01", "2026-11-23"), &[])),
        vec![date("2026-11-01"), date("2026-11-08"), date("2026-11-22")]
    );
}

#[test]
fn skipping_what_does_not_repeat_is_refused() {
    let calendar = with([Event::new("a", "Once", hour("2026-11-10", "10:00"))]);
    assert_eq!(
        refused(
            &calendar,
            EventAction::Skip {
                id: id("a"),
                date: date("2026-11-10"),
                on: true
            }
        ),
        EventError::NotRecurring { id: id("a") }
    );
}

// ── this one, this and following, all ───────────────────────────────────

#[test]
fn editing_this_one_changes_only_that_meeting() {
    let calendar = series_with_override();
    let series = calendar.get(&id("s")).unwrap();
    assert_eq!(series.title, "Service");
    assert_eq!(series.recurrence.as_ref().unwrap().raw(), "FREQ=WEEKLY");
    assert!(
        refused(&calendar, edit("s", Scope::This, "2026-11-09", retitle("x")))
            == EventError::NotAnOccurrence {
                id: id("s"),
                date: date("2026-11-09")
            }
    );
}

#[test]
fn editing_this_one_again_changes_the_same_override() {
    let calendar = series_with_override();
    let calendar = run(
        &calendar,
        edit(
            "s",
            Scope::This,
            "2026-11-08",
            Change {
                place: Some("Hall".into()),
                ..Change::default()
            },
        ),
    );
    assert_eq!(calendar.overrides_of(&id("s")).len(), 1);
    let moved = calendar.get(&id("s@2026-11-08")).unwrap();
    assert_eq!((moved.title.as_str(), moved.place.as_str()), ("Service (evening)", "Hall"));
}

#[test]
fn editing_this_and_following_splits_the_series() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-15")),
            change: retitle("Late service"),
            new_id: Some(id("s2")),
        },
    );
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-12-07"), &[]);
    assert_eq!(
        titles(&shown),
        vec!["Service", "Service", "Late service", "Late service", "Late service", "Late service"]
    );
    assert_eq!(dates(&shown)[1], date("2026-11-08"));
    assert_eq!(dates(&shown)[2], date("2026-11-15"));
    assert_eq!(calendar.get(&id("s2")).unwrap().when.start_date(), date("2026-11-15"));
}

#[test]
fn a_split_takes_later_skips_and_overrides_with_it() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let calendar = run(
        &calendar,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-08"),
            on: true,
        },
    );
    let calendar = run(
        &calendar,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-22"),
            on: true,
        },
    );
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-29", retitle("Special")));
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-15")),
            change: retitle("Later"),
            new_id: Some(id("s2")),
        },
    );
    assert_eq!(calendar.get(&id("s")).unwrap().except, [date("2026-11-08")].into());
    assert_eq!(calendar.get(&id("s2")).unwrap().except, [date("2026-11-22")].into());
    assert_eq!(calendar.get(&id("s@2026-11-29")).unwrap().of.as_ref().unwrap().series, id("s2"));
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-12-07"), &[]);
    assert_eq!(titles(&shown), vec!["Service", "Later", "Special", "Later"]);
}

#[test]
fn splitting_needs_the_new_id_and_will_not_reuse_one() {
    let calendar = with([
        weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY"),
        Event::new("taken", "Taken", hour("2026-11-10", "10:00")),
    ]);
    let action = |new_id: Option<EventId>| EventAction::Edit {
        id: id("s"),
        scope: Scope::ThisAndFollowing,
        occurrence: Some(date("2026-11-15")),
        change: retitle("x"),
        new_id,
    };
    assert_eq!(refused(&calendar, action(None)), EventError::NeedsNewId { id: id("s") });
    assert_eq!(
        refused(&calendar, action(Some(id("taken")))),
        EventError::Exists { id: id("taken") }
    );
}

#[test]
fn a_counted_series_split_keeps_its_count() {
    let calendar = with([weekly("s", "Class", "2026-11-01", "10:00", "FREQ=WEEKLY;COUNT=6")]);
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-15")),
            change: retitle("Class 2"),
            new_id: Some(id("s2")),
        },
    );
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(shown.len(), 6, "still six classes in all");
    assert_eq!(shown.iter().filter(|shown| shown.event.title == "Class").count(), 2);
}

#[test]
fn editing_all_moves_the_series_by_the_same_amount() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    // Drag the Nov 8 meeting to the next day, an hour later.
    let moved = Change {
        when: Some(hour("2026-11-09", "11:00")),
        ..Change::default()
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-08", moved));
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-11-20"), &[]);
    assert_eq!(dates(&shown), vec![date("2026-11-02"), date("2026-11-09"), date("2026-11-16")]);
    let starts: Vec<_> = shown
        .iter()
        .map(|shown| shown.event.interval(&FixedZones, &Zone::utc()).start)
        .collect();
    assert_eq!(starts[1], at("2026-11-09T11:00:00Z"));
}

#[test]
fn editing_all_can_end_or_change_the_repeat() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let stopped = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::All,
            occurrence: None,
            change: Change {
                recurrence: Some(None),
                ..Change::default()
            },
            new_id: None,
        },
    );
    assert_eq!(stopped.range(&FixedZones, &everything(), &[]).len(), 1);
    let fortnightly = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::All,
            occurrence: None,
            change: Change {
                recurrence: Some(Some("FREQ=WEEKLY;INTERVAL=2".into())),
                ..Change::default()
            },
            new_id: None,
        },
    );
    assert_eq!(fortnightly.range(&FixedZones, &day("2026-11-01", "2026-12-01"), &[]).len(), 3);
}

#[test]
fn one_meeting_cannot_be_given_a_repeat() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let change = Change {
        recurrence: Some(Some("FREQ=DAILY".into())),
        ..Change::default()
    };
    assert_eq!(
        refused(&calendar, edit("s", Scope::This, "2026-11-08", change)),
        EventError::ThisCantRepeat
    );
}

#[test]
fn deleting_one_meeting_leaves_it_out() {
    let calendar = series_with_override();
    let calendar = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::This,
            occurrence: Some(date("2026-11-08")),
        },
    );
    assert!(calendar.get(&id("s@2026-11-08")).is_none(), "its override goes");
    assert!(calendar.get(&id("s")).unwrap().except.contains(&date("2026-11-08")));
    assert_eq!(
        dates(&calendar.range(&FixedZones, &day("2026-11-01", "2026-11-16"), &[])),
        vec![date("2026-11-01"), date("2026-11-15")]
    );
}

#[test]
fn deleting_this_and_following_ends_the_series_before_it() {
    let calendar = series_with_override();
    let calendar = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-08")),
        },
    );
    assert!(calendar.get(&id("s@2026-11-08")).is_none());
    assert_eq!(dates(&calendar.range(&FixedZones, &everything(), &[])), vec![date("2026-11-01")]);
}

#[test]
fn deleting_all_takes_the_overrides_too() {
    let calendar = series_with_override();
    let calendar = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::All,
            occurrence: None,
        },
    );
    assert!(calendar.is_empty());
}

#[test]
fn an_edit_for_a_date_needs_the_date() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let action = EventAction::Edit {
        id: id("s"),
        scope: Scope::This,
        occurrence: None,
        change: retitle("x"),
        new_id: None,
    };
    assert_eq!(refused(&calendar, action), EventError::NeedsOccurrence { id: id("s") });
}

// ── plain adds, refusals ────────────────────────────────────────────────

#[test]
fn a_new_event_covers_what_the_old_ones_and_the_spine_had() {
    let mut event = Event::new("a", "Standup", hour("2026-11-10", "10:00"));
    event.place = "Room 4".into();
    event.notes = "Bring the notes".into();
    event.color = Color::Success;
    event.links = vec![Link::new("task:todo:7", "Todo", "related").expect("a link")];
    event.app = Some(app_event("studio", "/studio/set/a", false));
    let calendar = run(&Calendar::new(), EventAction::Add { event: event.clone() });
    assert_eq!(calendar.get(&id("a")), Some(&event));
    let json = serde_json::to_string(&event).unwrap();
    assert_eq!(
        serde_json::from_str::<Event>(&json).unwrap(),
        event,
        "it survives being written down"
    );
}

#[test]
fn what_is_not_an_event_is_refused() {
    let calendar = with([Event::new("a", "A", hour("2026-11-10", "10:00"))]);
    let add = |event: Event| EventAction::Add { event };
    assert_eq!(
        refused(&calendar, add(Event::new("a", "Again", hour("2026-11-10", "10:00")))),
        EventError::Exists { id: id("a") }
    );
    assert_eq!(
        refused(&calendar, add(Event::new("b", "  ", hour("2026-11-10", "10:00")))),
        EventError::EmptyTitle
    );
    assert_eq!(
        refused(&calendar, add(Event::new("", "B", hour("2026-11-10", "10:00")))),
        EventError::NoId
    );
    let backwards = When::Timed {
        start: utc("2026-11-10T11:00:00Z"),
        end: utc("2026-11-10T10:00:00Z"),
    };
    assert_eq!(
        refused(&calendar, add(Event::new("c", "C", backwards))),
        EventError::EndsBeforeStart
    );
    assert_eq!(
        refused(
            &calendar,
            add(Event::new(
                "d",
                "D",
                When::AllDay {
                    first: date("2026-11-10"),
                    days: 0
                }
            ))
        ),
        EventError::NoDays
    );
    let mut itself = Event::new("e", "E", hour("2026-11-10", "10:00"));
    itself.of = Some(Replaces {
        series: id("e"),
        occurrence: date("2026-11-10"),
    });
    assert_eq!(refused(&calendar, add(itself)), EventError::OverridesItself { id: id("e") });
    assert_eq!(
        refused(
            &calendar,
            EventAction::Edit {
                id: id("a"),
                scope: Scope::All,
                occurrence: None,
                change: Change::default(),
                new_id: None
            }
        ),
        EventError::NothingToChange
    );
    assert_eq!(
        refused(
            &calendar,
            EventAction::Delete {
                id: id("zzz"),
                scope: Scope::All,
                occurrence: None
            }
        ),
        EventError::NoSuchEvent { id: id("zzz") }
    );
}

#[test]
fn an_app_that_owns_an_event_cannot_have_it_edited_here() {
    let mut meal = Event::new("season:meal:1", "Dinner", hour("2026-11-10", "18:00"));
    meal.app = Some(app_event("season", "/season/meal/1", true));
    let calendar = with([meal]);
    let action = EventAction::Edit {
        id: id("season:meal:1"),
        scope: Scope::All,
        occurrence: None,
        change: retitle("Lunch"),
        new_id: None,
    };
    assert_eq!(
        refused(&calendar, action),
        EventError::ReadOnly {
            id: id("season:meal:1"),
            app: "season".into()
        }
    );
    assert!(calendar.get(&id("season:meal:1")).unwrap().is_read_only());
}

#[test]
fn a_replace_by_its_owner_keeps_the_history() {
    let calendar = with([Event::new("a", "A", hour("2026-11-10", "10:00"))]);
    let calendar = run(
        &calendar,
        EventAction::Note {
            id: id("a"),
            at: at("2026-11-11T00:00:00Z"),
            text: "taken over from the server".into(),
        },
    );
    let calendar = run(
        &calendar,
        EventAction::Replace {
            event: Event::new("a", "A, renamed", hour("2026-11-10", "10:00")),
        },
    );
    assert_eq!(calendar.get(&id("a")).unwrap().title, "A, renamed");
    assert_eq!(calendar.get(&id("a")).unwrap().history.len(), 1);
}

// ── the outside calendar ────────────────────────────────────────────────

fn outside(uid: &str) -> Outside {
    Outside {
        integration: "caldav".into(),
        calendar: "home".into(),
        href: alloc::format!("/home/{uid}.ics"),
        etag: Some("\"1\"".into()),
        uid: uid.into(),
        extra: vec![("ORGANIZER".into(), "mailto:a@b.c".into())],
    }
}

#[test]
fn a_second_sync_creates_no_duplicate() {
    let mut event = Event::new("a", "A", hour("2026-11-10", "10:00"));
    event.outside = Some(outside("uid-1"));
    let calendar = run(&Calendar::new(), EventAction::Add { event });
    let mut again = Event::new("b", "A", hour("2026-11-10", "10:00"));
    again.outside = Some(outside("uid-1"));
    assert_eq!(
        refused(&calendar, EventAction::Add { event: again }),
        EventError::AlreadySynced { id: id("a") }
    );
}

#[test]
fn an_override_shares_its_series_uid_and_is_found_by_its_date() {
    let mut series = weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY");
    series.outside = Some(outside("uid-s"));
    let mut moved = Event::new("s@2026-11-08", "Service", hour("2026-11-08", "16:00"));
    moved.of = Some(Replaces {
        series: id("s"),
        occurrence: date("2026-11-08"),
    });
    moved.outside = Some(outside("uid-s"));
    let calendar = with([series, moved]);
    assert_eq!(calendar.find_outside(&outside("uid-s"), None).unwrap().id, id("s"));
    assert_eq!(
        calendar.find_outside(&outside("uid-s"), Some(date("2026-11-08"))).unwrap().id,
        id("s@2026-11-08")
    );
    assert!(calendar.find_outside(&outside("uid-s"), Some(date("2026-11-15"))).is_none());
}

#[test]
fn an_override_maps_to_a_recurrence_id_and_a_skip_to_an_exdate() {
    let calendar = series_with_override();
    let calendar = run(
        &calendar,
        EventAction::Skip {
            id: id("s"),
            date: date("2026-11-22"),
            on: true,
        },
    );
    assert_eq!(
        calendar.recurrence_id(&FixedZones, &id("s@2026-11-08")).unwrap().instant,
        at("2026-11-08T10:00:00Z"),
        "the meeting it replaces, not where it is now"
    );
    assert!(calendar.recurrence_id(&FixedZones, &id("s")).is_none());
    let exdates: Vec<_> = calendar.exdates(&FixedZones, &id("s")).iter().map(|zoned| zoned.instant).collect();
    assert_eq!(exdates, vec![at("2026-11-22T10:00:00Z")]);
}

#[test]
fn what_the_outside_calendar_added_survives_an_edit() {
    let mut event = Event::new("a", "A", hour("2026-11-10", "10:00"));
    event.outside = Some(outside("uid-1"));
    let calendar = with([event]);
    let calendar = run(&calendar, edit("a", Scope::All, "2026-11-10", retitle("B")));
    assert_eq!(
        calendar.get(&id("a")).unwrap().outside.as_ref().unwrap().extra,
        vec![("ORGANIZER".to_string(), "mailto:a@b.c".to_string())]
    );
}

#[test]
fn a_tombstoned_event_is_hidden_unless_asked_for() {
    let calendar = with([Event::new("a", "A", hour("2026-11-10", "10:00"))]);
    let calendar = run(
        &calendar,
        EventAction::Tombstone {
            id: id("a"),
            at: Some(at("2026-11-11T00:00:00Z")),
        },
    );
    assert!(calendar.range(&FixedZones, &everything(), &[]).is_empty());
    let mut window = everything();
    window.include_tombstoned = true;
    assert_eq!(calendar.range(&FixedZones, &window, &[]).len(), 1);
    let calendar = run(&calendar, EventAction::Tombstone { id: id("a"), at: None });
    assert_eq!(calendar.range(&FixedZones, &everything(), &[]).len(), 1);
}

#[test]
fn links_and_set_outside_are_changed_by_action() {
    let calendar = with([Event::new("a", "A", hour("2026-11-10", "10:00"))]);
    let link = Link::new("task:todo:7", "Todo", "related").expect("a link");
    let calendar = run(
        &calendar,
        EventAction::SetLink {
            id: id("a"),
            link: link.clone(),
            on: true,
        },
    );
    let calendar = run(
        &calendar,
        EventAction::SetLink {
            id: id("a"),
            link: link.clone(),
            on: true,
        },
    );
    assert_eq!(
        calendar.get(&id("a")).unwrap().links,
        vec![link.clone()],
        "linking twice links once"
    );
    let calendar = run(
        &calendar,
        EventAction::SetLink {
            id: id("a"),
            link,
            on: false,
        },
    );
    assert!(calendar.get(&id("a")).unwrap().links.is_empty());
    let calendar = run(
        &calendar,
        EventAction::SetOutside {
            id: id("a"),
            outside: Some(outside("u")),
        },
    );
    assert!(calendar.get(&id("a")).unwrap().outside.is_some());
}

// ── the action as data ──────────────────────────────────────────────────

#[test]
fn an_action_is_json_a_person_or_a_program_can_send() {
    let action: EventAction = serde_json::from_str(r#"{"action": "skip", "id": "service", "date": "2026-12-06", "on": true}"#).unwrap();
    assert_eq!(
        action,
        EventAction::Skip {
            id: id("service"),
            date: date("2026-12-06"),
            on: true
        }
    );
    assert!(serde_json::to_string(&action_schema()).unwrap().contains("this_and_following"));
}

#[test]
fn applying_never_changes_the_calendar_it_was_given() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let before = calendar.clone();
    let _ = calendar.apply(
        &FixedZones,
        &EventAction::Skip {
            id: id("s"),
            date: date("2026-11-08"),
            on: true,
        },
    );
    let _ = calendar.apply(
        &FixedZones,
        &EventAction::Delete {
            id: id("zzz"),
            scope: Scope::All,
            occurrence: None,
        },
    );
    assert_eq!(calendar, before);
}
