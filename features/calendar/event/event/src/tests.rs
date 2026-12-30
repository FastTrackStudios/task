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
    let raw = "FREQ=HOURLY;BYDAY=MO;INTERVAL=2";
    let recurrence = Recurrence::new(&alloc::format!("RRULE:{raw}"));
    assert_eq!(recurrence.raw(), raw);
    assert_eq!(recurrence.rule(), None);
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
    assert_eq!(calendar.get(&id("s2@2026-11-29")).unwrap().of.as_ref().unwrap().series, id("s2"));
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

// ── a series moved as a whole, or from one meeting on ───────────────────

fn moved_to(when: When) -> Change {
    Change {
        when: Some(when),
        ..Change::default()
    }
}

fn skipped(calendar: &Calendar, series: &str, on: &str) -> Calendar {
    run(
        calendar,
        EventAction::Skip {
            id: id(series),
            date: date(on),
            on: true,
        },
    )
}

/// Each meeting's date and time of day, in UTC.
fn starts(calendar: &Calendar, from: &str, to: &str) -> Vec<alloc::string::String> {
    calendar
        .range(&FixedZones, &day(from, to), &[])
        .iter()
        .map(|shown| match &shown.event.when {
            When::Timed { start, .. } => start.local().to_string(),
            When::AllDay { first, .. } => first.to_string(),
        })
        .collect()
}

#[test]
fn dragging_every_tuesday_to_wednesday_makes_it_every_wednesday() {
    // As every calendar writes it: with the day in the rule too.
    let calendar = with([weekly("s", "Rehearsal", "2026-12-01", "19:00", "FREQ=WEEKLY;BYDAY=TU")]);
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-12-15", moved_to(hour("2026-12-16", "18:30"))),
    );
    assert_eq!(
        moved.get(&id("s")).unwrap().recurrence.as_ref().unwrap().raw(),
        "FREQ=WEEKLY;BYDAY=WE"
    );
    assert_eq!(
        starts(&moved, "2026-12-01", "2026-12-20"),
        ["2026-12-02T18:30", "2026-12-09T18:30", "2026-12-16T18:30"]
    );
}

#[test]
fn dragging_one_day_of_several_leaves_the_others() {
    let calendar = with([weekly("s", "Practice", "2026-12-07", "09:00", "FREQ=WEEKLY;BYDAY=MO,WE,FR")]);
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-12-07", moved_to(hour("2026-12-08", "09:00"))),
    );
    assert_eq!(
        dates(&moved.range(&FixedZones, &day("2026-12-07", "2026-12-14"), &[])),
        [date("2026-12-08"), date("2026-12-09"), date("2026-12-11")]
    );
}

#[test]
fn a_skipped_meeting_stays_skipped_when_the_series_moves() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY;BYDAY=SU")]);
    let calendar = skipped(&calendar, "s", "2026-11-15");
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-11-08", moved_to(hour("2026-11-07", "17:00"))),
    );
    assert_eq!(moved.get(&id("s")).unwrap().except, [date("2026-11-14")].into());
    assert_eq!(
        starts(&moved, "2026-10-30", "2026-11-25"),
        ["2026-10-31T17:00", "2026-11-07T17:00", "2026-11-21T17:00"]
    );
}

#[test]
fn a_meeting_changed_on_its_own_shows_once_when_the_series_moves() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY;BYDAY=SU")]);
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-15", retitle("Harvest service")));
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-11-08", moved_to(hour("2026-11-07", "17:00"))),
    );
    // It kept its title, and followed in the time it never had of its own.
    let shown = moved.range(&FixedZones, &day("2026-11-01", "2026-11-25"), &[]);
    assert_eq!(titles(&shown), ["Service", "Harvest service", "Service"]);
    assert_eq!(
        starts(&moved, "2026-11-01", "2026-11-25"),
        ["2026-11-07T17:00", "2026-11-14T17:00", "2026-11-21T17:00"]
    );
    assert!(moved.get(&id("s@2026-11-15")).is_none());
    assert_eq!(
        moved.get(&id("s@2026-11-14")).unwrap().of.as_ref().unwrap().occurrence,
        date("2026-11-14")
    );
}

#[test]
fn a_meeting_moved_on_its_own_stays_where_it_was_put() {
    let calendar = series_with_override();
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-11-15", moved_to(hour("2026-11-14", "10:00"))),
    );
    assert_eq!(
        starts(&moved, "2026-11-01", "2026-11-20"),
        ["2026-11-08T16:00", "2026-11-14T10:00"],
        "the evening one is where the person put it, and the 7th doesn't come back"
    );
}

#[test]
fn renaming_all_reaches_the_moved_meetings_and_spares_the_renamed_ones() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let calendar = run(
        &calendar,
        edit("s", Scope::This, "2026-11-08", moved_to(hour("2026-11-08", "16:00"))),
    );
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-15", retitle("Harvest")));
    let change = Change {
        place: Some("The hall".into()),
        ..retitle("Morning service")
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-22", change));
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-11-23"), &[]);
    assert_eq!(titles(&shown), ["Morning service", "Morning service", "Harvest", "Morning service"]);
    assert!(shown.iter().all(|shown| shown.event.place == "The hall"));
    assert_eq!(
        starts(&calendar, "2026-11-08", "2026-11-09"),
        ["2026-11-08T16:00"],
        "its own time stays"
    );
}

#[test]
fn editing_all_from_a_changed_meeting_makes_them_all_like_it() {
    let calendar = series_with_override();
    // From the series, on the date of the changed meeting…
    let from_series = run(
        &calendar,
        edit("s", Scope::All, "2026-11-08", moved_to(hour("2026-11-08", "17:00"))),
    );
    assert_eq!(
        starts(&from_series, "2026-11-01", "2026-11-16"),
        ["2026-11-01T17:00", "2026-11-08T17:00", "2026-11-15T17:00"]
    );
    // …and by the changed meeting's own id, it is the same edit.
    let from_meeting = run(
        &calendar,
        EventAction::Edit {
            id: id("s@2026-11-08"),
            scope: Scope::All,
            occurrence: None,
            change: moved_to(hour("2026-11-08", "17:00")),
            new_id: None,
        },
    );
    assert_eq!(from_meeting, from_series);
}

#[test]
fn moving_this_and_following_to_another_day_leaves_the_earlier_ones() {
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY;BYDAY=TU;COUNT=6")]);
    let calendar = skipped(&calendar, "s", "2026-11-24");
    let calendar = run(&calendar, edit("s", Scope::This, "2026-12-01", retitle("Exam")));
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-17")),
            change: moved_to(hour("2026-11-19", "11:00")),
            new_id: Some(id("s2")),
        },
    );
    assert_eq!(
        starts(&calendar, "2026-11-01", "2027-01-01"),
        [
            "2026-11-03T10:00",
            "2026-11-10T10:00",
            "2026-11-19T11:00",
            "2026-12-03T11:00",
            "2026-12-10T11:00"
        ]
    );
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(titles(&shown), ["Class", "Class", "Class", "Exam", "Class"]);
}

#[test]
fn a_split_with_the_repeat_sent_back_as_it_was_keeps_what_is_left_of_the_count() {
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY;COUNT=6")]);
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-17")),
            change: Change {
                recurrence: Some(Some("RRULE:FREQ=WEEKLY;COUNT=6".into())),
                ..retitle("Later class")
            },
            new_id: Some(id("s2")),
        },
    );
    assert_eq!(calendar.range(&FixedZones, &everything(), &[]).len(), 6);
}

#[test]
fn a_changed_meeting_carried_to_a_new_series_is_a_new_one_outside_too() {
    let mut service = weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY");
    service.outside = Some(outside("s"));
    let mut special = Event::new("s@2026-11-29", "Special", hour("2026-11-29", "10:00"));
    special.outside = Some(outside("s"));
    special.of = Some(Replaces {
        series: id("s"),
        occurrence: date("2026-11-29"),
    });
    let calendar = run(
        &with([service, special]),
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-15")),
            change: retitle("Later"),
            new_id: Some(id("s2")),
        },
    );
    assert!(calendar.get(&id("s")).unwrap().outside.is_some());
    // A new event there, with the guests this one had; the changed meeting is
    // one of it.
    for later in ["s2", "s2@2026-11-29"] {
        let there = calendar.get(&id(later)).unwrap().outside.clone().unwrap();
        assert_eq!((there.uid.as_str(), there.etag), ("s2", None), "{later}");
        assert_eq!(there.extra, outside("s").extra, "{later}");
    }
}

#[test]
fn a_new_repeat_keeps_the_skips_that_still_mean_something() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let calendar = skipped(&skipped(&calendar, "s", "2026-11-08"), "s", "2026-11-15");
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-22", retitle("Off week")));
    let change = Change {
        recurrence: Some(Some("FREQ=WEEKLY;INTERVAL=2".into())),
        ..Change::default()
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-01", change));
    assert_eq!(calendar.get(&id("s")).unwrap().except, [date("2026-11-15")].into());
    assert_eq!(
        dates(&calendar.range(&FixedZones, &day("2026-11-01", "2026-12-01"), &[])),
        [date("2026-11-01"), date("2026-11-29")],
        "a changed meeting on a date that is no meeting any more goes with it"
    );
}

#[test]
fn a_new_repeat_starts_on_the_first_day_it_has() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY")]);
    let change = Change {
        recurrence: Some(Some("FREQ=WEEKLY;BYDAY=WE;COUNT=2".into())),
        ..Change::default()
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-01", change));
    assert_eq!(calendar.get(&id("s")).unwrap().when.start_date(), date("2026-11-04"));
    assert_eq!(
        dates(&calendar.range(&FixedZones, &everything(), &[])),
        [date("2026-11-04"), date("2026-11-11")]
    );
}

#[test]
fn a_series_that_stops_repeating_is_the_meeting_it_was_asked_on() {
    let change = Change {
        recurrence: Some(None),
        ..Change::default()
    };
    let calendar = run(&series_with_override(), edit("s", Scope::All, "2026-11-08", change));
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(titles(&shown), ["Service (evening)"]);
    assert_eq!(starts(&calendar, "2026-11-01", "2026-12-01"), ["2026-11-08T16:00"]);
    assert_eq!(calendar.len(), 1);
}

#[test]
fn a_series_made_all_day_and_back_keeps_its_days() {
    let calendar = with([weekly("s", "Camp", "2026-11-03", "10:00", "FREQ=WEEKLY;BYDAY=TU")]);
    let calendar = skipped(&calendar, "s", "2026-11-10");
    let all_day = moved_to(When::AllDay {
        first: date("2026-11-17"),
        days: 1,
    });
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-17", all_day));
    assert_eq!(
        starts(&calendar, "2026-11-01", "2026-11-25"),
        ["2026-11-03", "2026-11-17", "2026-11-24"]
    );
    let calendar = run(
        &calendar,
        edit("s", Scope::All, "2026-11-24", moved_to(hour("2026-11-24", "09:00"))),
    );
    assert_eq!(
        starts(&calendar, "2026-11-01", "2026-11-25"),
        ["2026-11-03T09:00", "2026-11-17T09:00", "2026-11-24T09:00"]
    );
}

#[test]
fn a_later_time_does_not_cost_a_series_its_last_meeting() {
    // An outside calendar ends it at the last meeting's own moment.
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY;UNTIL=20261117T100000Z")]);
    assert_eq!(calendar.range(&FixedZones, &everything(), &[]).len(), 3);
    let calendar = run(
        &calendar,
        edit("s", Scope::All, "2026-11-03", moved_to(hour("2026-11-03", "15:00"))),
    );
    assert_eq!(calendar.range(&FixedZones, &everything(), &[]).len(), 3);
}

#[test]
fn a_series_ends_on_its_own_wall_not_in_utc() {
    // 19:00 on Tuesdays in New York, through Tuesday 17 November: that last
    // meeting starts on the 18th in UTC.
    let zones = new_york();
    let start = zones
        .at_local(&ny(), DateTime::new(date("2026-11-03"), "19:00".parse().unwrap()))
        .unwrap();
    let mut class = Event::new(
        "s",
        "Class",
        When::Timed {
            end: start.plus(Duration::hours(1)),
            start,
        },
    );
    class.recurrence = Some(Recurrence::new("FREQ=WEEKLY;UNTIL=20261118T000000Z"));
    let calendar = with([class]);
    assert_eq!(calendar.range(&zones, &everything(), &[]).len(), 3);
    // Split at the last one, neither half gains or loses a meeting.
    let split = calendar
        .apply(
            &zones,
            &EventAction::Edit {
                id: id("s"),
                scope: Scope::ThisAndFollowing,
                occurrence: Some(date("2026-11-17")),
                change: retitle("Last class"),
                new_id: Some(id("s2")),
            },
        )
        .unwrap();
    assert_eq!(titles(&split.range(&zones, &everything(), &[])), ["Class", "Class", "Last class"]);
}

#[test]
fn skipping_a_changed_meeting_takes_it_off_the_calendar() {
    let calendar = skipped(&series_with_override(), "s", "2026-11-08");
    assert_eq!(
        dates(&calendar.range(&FixedZones, &day("2026-11-01", "2026-11-16"), &[])),
        [date("2026-11-01"), date("2026-11-15")]
    );
}

#[test]
fn removing_only_the_change_gives_the_meeting_back_to_its_series() {
    // What a calendar sync sends when the change was taken back elsewhere.
    let calendar = run(
        &series_with_override(),
        EventAction::Delete {
            id: id("s@2026-11-08"),
            scope: Scope::All,
            occurrence: None,
        },
    );
    assert_eq!(
        starts(&calendar, "2026-11-01", "2026-11-16"),
        ["2026-11-01T10:00", "2026-11-08T10:00", "2026-11-15T10:00"]
    );
}

#[test]
fn a_changed_meeting_outlives_its_series_as_an_event_of_its_own() {
    // One device moved the meeting while another deleted the series.
    let mut calendar = series_with_override();
    calendar.events.remove(&id("s"));
    let shown = calendar.range(&FixedZones, &everything(), &[]);
    assert_eq!(titles(&shown), ["Service (evening)"]);
    assert_eq!((&shown[0].series, shown[0].occurrence), (&None, None));
    let by_its_own_id = |scope| EventAction::Delete {
        id: id("s@2026-11-08"),
        scope,
        occurrence: None,
    };
    assert!(run(&calendar, by_its_own_id(Scope::All)).is_empty());
    let renamed = EventAction::Edit {
        id: id("s@2026-11-08"),
        scope: Scope::All,
        occurrence: None,
        change: retitle("Evening"),
        new_id: None,
    };
    let renamed = run(&calendar, renamed);
    assert_eq!(titles(&renamed.range(&FixedZones, &everything(), &[])), ["Evening"]);
}

#[test]
fn dragging_the_first_sunday_leaves_the_third_and_its_notes() {
    let noted = |calendar: &Calendar, on: &str, notes: &str| {
        let change = Change {
            notes: Some(notes.to_string()),
            ..Change::default()
        };
        run(calendar, edit("s", Scope::This, on, change))
    };
    let calendar = with([weekly("s", "Communion", "2026-11-01", "10:00", "FREQ=MONTHLY;BYDAY=1SU,3SU")]);
    let calendar = noted(&calendar, "2027-01-03", "Bring bread");
    let calendar = noted(&calendar, "2027-01-17", "Youth Sunday");
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-12-06", moved_to(hour("2026-12-05", "10:00"))),
    );
    assert_eq!(
        dates(&moved.range(&FixedZones, &day("2026-11-01", "2027-01-01"), &[])),
        [date("2026-11-07"), date("2026-11-15"), date("2026-12-05"), date("2026-12-20")]
    );
    for notes in ["Bring bread", "Youth Sunday"] {
        assert!(
            moved.overrides_of(&id("s")).iter().any(|event| event.notes == notes),
            "{notes} is gone"
        );
    }
}

#[test]
fn two_days_of_the_week_made_one_lose_no_notes_and_show_where_dropped() {
    let calendar = with([weekly("s", "Class", "2026-11-02", "10:00", "FREQ=WEEKLY;BYDAY=MO,WE,FR")]);
    let mut calendar = skipped(&calendar, "s", "2026-11-11");
    for (on, notes) in [("2026-11-16", "Slides"), ("2026-11-18", "Guest")] {
        let change = Change {
            notes: Some(notes.to_string()),
            ..Change::default()
        };
        calendar = run(&calendar, edit("s", Scope::This, on, change));
    }
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-11-09", moved_to(hour("2026-11-11", "10:00"))),
    );
    assert_eq!(
        dates(&moved.range(&FixedZones, &day("2026-11-09", "2026-11-15"), &[])),
        [date("2026-11-11"), date("2026-11-13")],
        "it is where it was dropped"
    );
    let shown = moved.range(&FixedZones, &everything(), &[]);
    for notes in ["Slides", "Guest"] {
        assert!(shown.iter().any(|shown| shown.event.notes == notes), "{notes} is gone");
    }
}

#[test]
fn notes_on_a_meeting_whose_month_lacks_the_new_day_are_kept() {
    let calendar = with([weekly("s", "Rent", "2026-11-28", "10:00", "FREQ=MONTHLY;BYMONTHDAY=28")]);
    let change = Change {
        notes: Some("Ask about the leak".to_string()),
        ..Change::default()
    };
    let calendar = run(&calendar, edit("s", Scope::This, "2027-02-28", change));
    let moved = run(
        &calendar,
        edit("s", Scope::All, "2026-12-28", moved_to(hour("2026-12-29", "10:00"))),
    );
    let february = moved.range(&FixedZones, &day("2027-02-01", "2027-03-01"), &[]);
    assert_eq!(february.len(), 1);
    assert_eq!(february[0].event.notes, "Ask about the leak");
}

#[test]
fn from_this_thursday_on_a_monday_leaves_the_tuesday_between_alone() {
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY;BYDAY=TU,TH")]);
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-12")),
            change: moved_to(hour("2026-11-09", "10:00")),
            new_id: Some(id("s2")),
        },
    );
    assert_eq!(
        dates(&calendar.range(&FixedZones, &day("2026-11-01", "2026-11-19"), &[])),
        ["2026-11-03", "2026-11-05", "2026-11-09", "2026-11-10", "2026-11-16", "2026-11-17"].map(date)
    );
}

#[test]
fn a_counted_series_keeps_its_meetings_when_one_day_passes_another() {
    let calendar = with([weekly("s", "Class", "2026-11-02", "10:00", "FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=5")]);
    let calendar = run(
        &calendar,
        edit("s", Scope::All, "2026-11-09", moved_to(hour("2026-11-14", "10:00"))),
    );
    assert_eq!(
        dates(&calendar.range(&FixedZones, &everything(), &[])),
        ["2026-11-04", "2026-11-06", "2026-11-07", "2026-11-11", "2026-11-14"].map(date)
    );
}

#[test]
fn a_series_is_on_its_first_day_also_when_its_rule_names_another() {
    let calendar = with([weekly("s", "Course", "2026-11-04", "10:00", "FREQ=WEEKLY;BYDAY=MO;COUNT=3")]);
    assert_eq!(
        dates(&calendar.range(&FixedZones, &everything(), &[])),
        [date("2026-11-04"), date("2026-11-09"), date("2026-11-16")]
    );
    let ended = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-09")),
        },
    );
    assert_eq!(dates(&ended.range(&FixedZones, &everything(), &[])), [date("2026-11-04")]);
}

#[test]
fn a_meeting_changed_on_its_own_keeps_what_the_phone_wrote_on_the_series() {
    let mut service = weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY");
    service.outside = Some(outside("s"));
    let calendar = run(&with([service]), edit("s", Scope::This, "2026-11-08", retitle("Harvest")));
    let harvest = calendar.get(&id("s@2026-11-08")).unwrap();
    assert_eq!(
        harvest.outside.as_ref().map(|outside| outside.extra.clone()),
        Some(vec![("ORGANIZER".to_string(), "mailto:a@b.c".to_string())])
    );
}

#[test]
fn moving_the_earlier_half_leaves_the_later_halfs_changed_meetings() {
    let calendar = with([weekly("s", "Walk", "2026-11-01", "10:00", "FREQ=DAILY")]);
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-07", retitle("Seven")));
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-08", retitle("Eight")));
    let calendar = run(
        &calendar,
        EventAction::Edit {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-08")),
            change: Change {
                place: Some("The park".into()),
                ..Change::default()
            },
            new_id: Some(id("s2")),
        },
    );
    let calendar = run(
        &calendar,
        edit("s", Scope::All, "2026-11-03", moved_to(hour("2026-11-04", "10:00"))),
    );
    let shown = calendar.range(&FixedZones, &day("2026-11-08", "2026-11-09"), &[]);
    assert_eq!(titles(&shown), ["Eight", "Seven"]);
}

#[test]
fn two_days_that_become_one_lose_no_meeting_and_no_change() {
    let standup = with([weekly("s", "Standup", "2026-12-07", "09:00", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")]);
    let standup = skipped(&standup, "s", "2026-12-25");
    let standup = run(&standup, edit("s", Scope::All, "2026-12-18", moved_to(hour("2026-12-17", "09:00"))));
    assert_eq!(
        dates(&standup.range(&FixedZones, &day("2026-12-21", "2026-12-28"), &[])),
        [date("2026-12-21"), date("2026-12-22"), date("2026-12-23"), date("2026-12-24")]
    );

    let practice = with([weekly("p", "Practice", "2026-12-07", "09:00", "FREQ=WEEKLY;BYDAY=MO,WE")]);
    let practice = run(&practice, edit("p", Scope::This, "2026-12-07", retitle("Kickoff")));
    let practice = run(&practice, edit("p", Scope::This, "2026-12-09", retitle("Review")));
    let practice = run(
        &practice,
        edit("p", Scope::All, "2026-12-14", moved_to(hour("2026-12-16", "09:00"))),
    );
    for title in ["Kickoff", "Review"] {
        assert!(practice.iter().any(|event| event.title == title), "{title} was lost");
    }
}

#[test]
fn a_new_day_sent_with_the_repeat_that_says_it_keeps_the_skips_and_changes() {
    let calendar = with([weekly("s", "Service", "2026-11-01", "10:00", "FREQ=WEEKLY;BYDAY=SU")]);
    let calendar = skipped(&calendar, "s", "2026-11-15");
    let calendar = run(&calendar, edit("s", Scope::This, "2026-11-22", retitle("Harvest")));
    let change = Change {
        recurrence: Some(Some("FREQ=WEEKLY;BYDAY=WE".into())),
        ..moved_to(hour("2026-11-11", "10:00"))
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-08", change));
    let shown = calendar.range(&FixedZones, &day("2026-11-01", "2026-12-01"), &[]);
    assert_eq!(dates(&shown), [date("2026-11-04"), date("2026-11-11"), date("2026-11-25")]);
    assert_eq!(titles(&shown), ["Service", "Service", "Harvest"]);
}

#[test]
fn deleting_what_is_left_past_the_end_of_a_series_brings_no_meeting_back() {
    let delete_from = |on: &str| EventAction::Delete {
        id: id("s"),
        scope: Scope::ThisAndFollowing,
        occurrence: Some(date(on)),
    };
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY")]);
    // One device ended it while another renamed a later meeting.
    let mut both = run(&calendar, delete_from("2026-12-01"));
    let renamed = run(&calendar, edit("s", Scope::This, "2026-12-22", retitle("Party")));
    let party = renamed.get(&id("s@2026-12-22")).unwrap().clone();
    both.events.insert(party.id.clone(), party);
    let calendar = run(&both, delete_from("2026-12-22"));
    assert_eq!(
        dates(&calendar.range(&FixedZones, &everything(), &[])),
        [date("2026-11-03"), date("2026-11-10"), date("2026-11-17"), date("2026-11-24")]
    );
}

#[test]
fn the_meeting_that_was_dragged_is_never_the_one_that_goes() {
    let calendar = with([weekly("s", "Class", "2026-11-03", "10:00", "FREQ=WEEKLY")]);
    let renamed = run(&calendar, edit("s", Scope::This, "2026-12-22", retitle("Party")));
    let mut both = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-12-01")),
        },
    );
    let party = renamed.get(&id("s@2026-12-22")).unwrap().clone();
    both.events.insert(party.id.clone(), party);
    let moved = run(&both, edit("s", Scope::All, "2026-12-22", moved_to(hour("2026-12-23", "10:00"))));
    let shown = moved.range(&FixedZones, &day("2026-12-01", "2027-01-01"), &[]);
    assert_eq!((titles(&shown), dates(&shown)), (vec!["Party"], vec![date("2026-12-23")]));
}

#[test]
fn deleting_what_stopped_repeating_spares_a_meeting_changed_elsewhere() {
    // One device stopped the repeat while another changed a later meeting.
    let mut calendar = series_with_override();
    calendar.events.get_mut(&id("s")).unwrap().recurrence = None;
    assert_eq!(
        titles(&calendar.range(&FixedZones, &everything(), &[])),
        ["Service", "Service (evening)"]
    );
    let calendar = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::All,
            occurrence: None,
        },
    );
    assert_eq!(titles(&calendar.range(&FixedZones, &everything(), &[])), ["Service (evening)"]);
}

#[test]
fn deleting_from_a_changed_meeting_on_ends_its_series_before_it() {
    let calendar = run(
        &series_with_override(),
        EventAction::Delete {
            id: id("s@2026-11-08"),
            scope: Scope::ThisAndFollowing,
            occurrence: None,
        },
    );
    assert_eq!(dates(&calendar.range(&FixedZones, &everything(), &[])), [date("2026-11-01")]);
}

#[test]
fn a_series_split_where_the_clocks_jump_keeps_its_own_time() {
    let zones = new_york();
    let start = zones
        .at_local(&ny(), DateTime::new(date("2026-03-01"), "02:30".parse().unwrap()))
        .unwrap();
    let mut rounds = Event::new(
        "s",
        "Rounds",
        When::Timed {
            end: start.plus(Duration::hours(1)),
            start,
        },
    );
    rounds.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    let split = with([rounds])
        .apply(
            &zones,
            &EventAction::Edit {
                id: id("s"),
                scope: Scope::ThisAndFollowing,
                occurrence: Some(date("2026-03-08")),
                change: retitle("Night rounds"),
                new_id: Some(id("s2")),
            },
        )
        .unwrap();
    let shown = split.range(&zones, &day("2026-03-14", "2026-03-17"), &[]);
    let When::Timed { start, .. } = &shown[0].event.when else {
        panic!("timed")
    };
    assert_eq!(start.local().time.to_string(), "02:30");
}

#[test]
fn a_repeat_set_on_another_day_starts_on_the_first_one_it_names() {
    // Made on a Sunday, then set to repeat on Wednesdays, five times.
    let calendar = with([Event::new("s", "Class", hour("2026-11-01", "10:00"))]);
    let repeat = Change {
        recurrence: Some(Some("FREQ=WEEKLY;BYDAY=WE;COUNT=5".into())),
        ..Change::default()
    };
    let calendar = run(&calendar, edit("s", Scope::All, "2026-11-01", repeat));
    let shown = dates(&calendar.range(&FixedZones, &everything(), &[]));
    assert_eq!((shown.len(), shown[0]), (5, date("2026-11-04")));
    // From the first of them on is all of it.
    let gone = run(
        &calendar,
        EventAction::Delete {
            id: id("s"),
            scope: Scope::ThisAndFollowing,
            occurrence: Some(date("2026-11-04")),
        },
    );
    assert!(gone.is_empty());
}

/// The same numbers every time, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn whatever_was_skipped_or_changed_a_moved_series_has_the_same_meetings() {
    const RULES: [&str; 12] = [
        "FREQ=DAILY",
        "FREQ=DAILY;INTERVAL=3",
        "FREQ=WEEKLY",
        "FREQ=WEEKLY;BYDAY=TU",
        "FREQ=WEEKLY;BYDAY=TU,TH",
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU",
        "FREQ=MONTHLY",
        "FREQ=MONTHLY;BYDAY=1TU",
        "FREQ=MONTHLY;BYDAY=-1TU",
        "FREQ=MONTHLY;BYMONTHDAY=-1",
        "FREQ=YEARLY",
        "FREQ=WEEKLY;BYDAY=TU;COUNT=9",
    ];
    let mut dice = Dice(7);
    for round in 0..600 {
        let raw = RULES[dice.roll(12) as usize];
        // The first meeting is the first the rule has from this Tuesday on.
        let rule: time::Rule = time::Rule::parse(raw).unwrap();
        let tuesday = date("2026-01-06");
        let first = rule.first_named(tuesday).unwrap();
        let mut series = Event::new("s", "Plain", hour(&first.to_string(), "10:00"));
        series.recurrence = Some(Recurrence::new(raw));
        let mut calendar = with([series]);

        let meetings = rule.dates(first, first, first.plus_days(420).unwrap());
        let (mut left_out, mut changed) = (BTreeSet::new(), BTreeSet::new());
        for _ in 0..dice.roll(4) {
            left_out.insert(meetings[dice.roll(meetings.len() as u64) as usize]);
        }
        for _ in 0..dice.roll(4) {
            changed.insert(meetings[dice.roll(meetings.len() as u64) as usize]);
        }
        for on in &changed {
            calendar = run(&calendar, edit("s", Scope::This, &on.to_string(), retitle("Special")));
        }
        for on in &left_out {
            calendar = skipped(&calendar, "s", &on.to_string());
        }
        changed.retain(|on| !left_out.contains(on));

        let candidates: Vec<Date> = meetings.iter().copied().filter(|on| !left_out.contains(on)).collect();
        if candidates.is_empty() {
            // Every meeting of a year is skipped: there is none to drag.
            continue;
        }
        let dragged = candidates[dice.roll(candidates.len() as u64) as usize];
        // Not so far that a day would land on a neighbour's.
        let by = dice.roll(3) as i64 - 1;
        let to = dragged.plus_days(by).unwrap();
        let moved = run(
            &calendar,
            edit("s", Scope::All, &dragged.to_string(), moved_to(hour(&to.to_string(), "12:00"))),
        );
        let case = alloc::format!("round {round}: {raw} from {first}, {dragged} to {to}, without {left_out:?}, changed {changed:?}");

        // As many meetings as there were in a year away from the edges, each
        // still there, at the new time, near where it was.
        let window = Window::new(at("2025-12-01T00:00:00Z"), at("2027-01-20T00:00:00Z"), Zone::utc());
        let before = calendar.range(&FixedZones, &window, &[]);
        let after = moved.range(&FixedZones, &window, &[]);
        let special = |shown: &[Shown]| shown.iter().filter(|shown| shown.event.title == "Special").count();
        assert!(
            before.len().abs_diff(after.len()) <= 1,
            "{case}: {} then {}",
            before.len(),
            after.len()
        );
        assert!(special(&before).abs_diff(special(&after)) <= 1, "{case}");
        assert!(
            to >= date("2027-01-20") || after.iter().any(|shown| shown.event.when.start_date() == to),
            "{case}: it is where it was dropped"
        );
        assert_eq!(moved.get(&id("s")).unwrap().except.len(), left_out.len(), "{case}: a skip was lost");
        assert_eq!(moved.overrides_of(&id("s")).len(), changed.len(), "{case}: a change was lost");
        for shown in &after {
            assert!(starts_at_noon(shown), "{case}: {shown:?}");
        }
        let mut seen = BTreeSet::new();
        assert!(
            after.iter().all(|shown| seen.insert(shown.event.when.start_date())),
            "{case}: one shows twice"
        );
    }
}

fn starts_at_noon(shown: &Shown) -> bool {
    matches!(&shown.event.when, When::Timed { start, .. } if start.local().time.hour() == 12)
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

#[test]
fn a_series_moved_from_another_city_keeps_its_hour_where_it_is_held() {
    let zones = new_york().with(
        "Asia/Tokyo",
        Rules {
            initial: Offset(9 * 3600),
            changes: vec![],
        },
    );
    let start = zones
        .at_local(&ny(), DateTime::new(date("2026-10-20"), "19:00".parse().unwrap()))
        .unwrap();
    let mut choir = Event::new(
        "choir",
        "Choir",
        When::Timed {
            end: start.plus(Duration::hours(1)),
            start,
        },
    );
    choir.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
    // Half an hour later, on a phone in Tokyo, where it is Wednesday morning.
    let there = zones.zoned(&Zone::new("Asia/Tokyo"), at("2026-10-20T23:30:00Z")).unwrap();
    let change = Change {
        when: Some(When::Timed {
            end: there.plus(Duration::hours(1)),
            start: there,
        }),
        ..Change::default()
    };
    let moved = with([choir])
        .apply(&zones, &edit("choir", Scope::All, "2026-10-20", change))
        .unwrap();
    let window = Window::new(at("2026-11-03T00:00:00Z"), at("2026-11-06T00:00:00Z"), Zone::utc());
    let starts: Vec<_> = moved
        .range(&zones, &window, &[])
        .iter()
        .map(|shown| shown.event.interval(&zones, &ny()).start)
        .collect();
    assert_eq!(starts, [at("2026-11-04T00:30:00Z")], "19:30 in New York, winter too");
}
