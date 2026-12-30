//! Real-world files in, the same events out, and what was written read back.
//! The fixtures are written in the shapes Google, iCloud, Fastmail,
//! Nextcloud (Sabre) and Exchange write them.

use event::{Event, Recurrence};
use time::{Date, FixedZones, Instant, Offset, Rules, When, Zone, ZoneTable, Zones};

use crate::{IcalError, Origin, Reading, Resource, Writing, parse, render};

const GOOGLE: &str = include_str!("../tests/fixtures/google.ics");
const ICLOUD: &str = include_str!("../tests/fixtures/icloud.ics");
const FASTMAIL: &str = include_str!("../tests/fixtures/fastmail.ics");
const NEXTCLOUD: &str = include_str!("../tests/fixtures/nextcloud.ics");
const EXCHANGE: &str = include_str!("../tests/fixtures/exchange.ics");

fn date(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn rules(initial: i32, changes: &[(&str, i32)]) -> Rules {
    Rules {
        initial: Offset::hours_minutes(initial, 0),
        changes: changes
            .iter()
            .map(|(at_, hours)| (at(at_), Offset::hours_minutes(*hours, 0)))
            .collect(),
    }
}

/// The tz database, for the three zones and the years the fixtures use.
fn database() -> ZoneTable {
    ZoneTable::new()
        .with(
            "America/New_York",
            rules(
                -5,
                &[
                    ("2026-03-08T07:00:00Z", -4),
                    ("2026-11-01T06:00:00Z", -5),
                    ("2027-03-14T07:00:00Z", -4),
                    ("2027-11-07T06:00:00Z", -5),
                    ("2028-03-12T07:00:00Z", -4),
                ],
            ),
        )
        .with(
            "America/Chicago",
            rules(
                -6,
                &[
                    ("2026-03-08T08:00:00Z", -5),
                    ("2026-11-01T07:00:00Z", -6),
                    ("2027-03-14T08:00:00Z", -5),
                ],
            ),
        )
        .with(
            "Europe/Berlin",
            rules(
                1,
                &[
                    ("2026-03-29T01:00:00Z", 2),
                    ("2026-10-25T01:00:00Z", 1),
                    ("2027-03-28T01:00:00Z", 2),
                ],
            ),
        )
}

fn origin() -> Origin {
    Origin {
        integration: "caldav".into(),
        calendar: "/dav/work/".into(),
        href: "/dav/work/e.ics".into(),
        etag: Some("\"e1\"".into()),
    }
}

fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn read_with<Z: Zones>(text: &str, zones: &Z) -> Vec<Resource> {
    let reading = Reading {
        zones,
        floating: Zone::new("America/New_York"),
    };
    parse(&crlf(text), &reading, &origin()).expect("a calendar")
}

fn read(text: &str) -> Vec<Resource> {
    read_with(text, &database())
}

fn write_with<Z: Zones>(events: &[Event], zones: &Z) -> String {
    render(
        events,
        &Writing {
            zones,
            stamp: at("2026-12-11T17:00:00Z"),
        },
    )
    .expect("it can be written")
}

fn resource<'a>(all: &'a [Resource], uid: &str) -> &'a Resource {
    all.iter()
        .find(|resource| resource.uid == uid)
        .unwrap_or_else(|| panic!("no {uid} in {:?}", all.iter().map(|r| &r.uid).collect::<Vec<_>>()))
}

fn extra<'a>(event: &'a Event, name: &str) -> Option<&'a str> {
    event
        .outside
        .as_ref()?
        .extra
        .iter()
        .find(|(have, _)| have == name || have.starts_with(&format!("{name};")))
        .map(|(_, value)| value.as_str())
}

fn timed(event: &Event) -> (Instant, Instant, &str) {
    match &event.when {
        When::Timed { start, end } => (start.instant, end.instant, start.zone.name()),
        When::AllDay { .. } => panic!("{} is all day", event.id),
    }
}

// ── Google ──────────────────────────────────────────────────────────────

#[test]
fn google_series_keeps_its_rule_exceptions_and_overridden_meetings() {
    let all = read(GOOGLE);
    assert_eq!(all.len(), 2, "two UIDs");
    let youth = resource(&all, "7q1f0a4c2d@google.com");
    assert_eq!(
        youth.events.len(),
        2,
        "the series and the one meeting that changed; the cancelled one is not an event"
    );

    let series = &youth.events[0];
    assert_eq!(series.id.0, "7q1f0a4c2d@google.com");
    assert_eq!(series.title, "Youth Group");
    assert_eq!(series.place, "Fellowship Hall, 12 Main St");
    assert!(
        series.notes.starts_with("Bring a snack\nWe start with a game, then the talk."),
        "{:?}",
        series.notes
    );
    assert!(
        series.notes.ends_with("past seventy five octets."),
        "folded lines join: {:?}",
        series.notes
    );
    assert_eq!(series.recurrence.as_ref().map(Recurrence::raw), Some("FREQ=WEEKLY;BYDAY=MO"));
    // 19:00 in New York in December is midnight UTC.
    assert_eq!(
        timed(series),
        (at("2026-12-08T00:00:00Z"), at("2026-12-08T01:30:00Z"), "America/New_York")
    );
    assert_eq!(
        series.except.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["2026-12-21", "2026-12-28"],
        "an EXDATE, and a cancelled meeting, are dates left out"
    );

    let moved = &youth.events[1];
    assert_eq!(moved.id.0, "7q1f0a4c2d@google.com@2026-12-14");
    let of = moved.of.as_ref().expect("it replaces a meeting");
    assert_eq!((of.series.0.as_str(), of.occurrence), ("7q1f0a4c2d@google.com", date("2026-12-14")));
    assert_eq!(moved.title, "Youth Group: Christmas party");
    assert_eq!(timed(moved).0, at("2026-12-15T01:00:00Z"), "an hour later than the series' 19:00");
    assert_eq!(
        moved.outside.as_ref().map(|outside| outside.uid.as_str()),
        Some("7q1f0a4c2d@google.com"),
        "overrides share the series' UID"
    );
}

#[test]
fn google_properties_the_event_does_not_model_are_kept() {
    let all = read(GOOGLE);
    let series = &resource(&all, "7q1f0a4c2d@google.com").events[0];
    let outside = series.outside.as_ref().expect("it came from outside");
    assert_eq!(
        (outside.integration.as_str(), outside.href.as_str(), outside.etag.as_deref()),
        ("caldav", "/dav/work/e.ics", Some("\"e1\""))
    );
    assert_eq!(
        extra(
            series,
            "ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=\"Doe, John\";X-NUM-GUESTS=0"
        ),
        Some("mailto:john@example.org")
    );
    assert_eq!(extra(series, "ORGANIZER;CN=Pastor Sam"), Some("mailto:sam@example.org"));
    assert_eq!(extra(series, "X-GOOGLE-CONFERENCE"), Some("https://meet.google.com/abc-defg-hij"));
    assert_eq!(extra(series, "SEQUENCE"), Some("2"));
    assert_eq!(extra(series, "TRANSP"), Some("OPAQUE"));
    let alarm = extra(series, "BEGIN:VALARM").expect("the reminder is kept");
    assert!(
        alarm.contains("TRIGGER:-P0DT0H30M0S") && alarm.contains("ACTION:DISPLAY"),
        "{alarm}"
    );
    assert_eq!(extra(series, "DTSTAMP"), None, "DTSTAMP is written fresh, not kept");
}

#[test]
fn unknown_ical_properties_survive_a_caldav_round_trip() {
    let all = read(GOOGLE);
    let youth = resource(&all, "7q1f0a4c2d@google.com");
    // Folded lines are one line.
    let text = write_with(&youth.events, &database()).replace("\r\n ", "");
    for kept in [
        "ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=\"Doe, John\";X-NUM-GUESTS=0:mailto:john@example.org",
        "ORGANIZER;CN=Pastor Sam:mailto:sam@example.org",
        "X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij",
        "BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:This is an event reminder\r\nTRIGGER:-P0DT0H30M0S\r\nEND:VALARM",
        "SEQUENCE:2",
        "TRANSP:OPAQUE",
    ] {
        assert!(text.contains(kept), "{kept:?} is missing from\n{text}");
    }
}

#[test]
fn a_series_is_written_with_its_exceptions_and_overridden_meeting() {
    let all = read(GOOGLE);
    let text = write_with(&resource(&all, "7q1f0a4c2d@google.com").events, &database());
    for line in [
        "DTSTART;TZID=America/New_York:20261207T190000",
        "DTEND;TZID=America/New_York:20261207T203000",
        "RRULE:FREQ=WEEKLY;BYDAY=MO",
        "EXDATE;TZID=America/New_York:20261221T190000,20261228T190000",
        "RECURRENCE-ID;TZID=America/New_York:20261214T190000",
        "DTSTART;TZID=America/New_York:20261214T200000",
        "DTSTAMP:20261211T170000Z",
        "LOCATION:Fellowship Hall\\, 12 Main St",
        "UID:7q1f0a4c2d@google.com",
    ] {
        assert!(text.contains(&format!("{line}\r\n")), "{line:?} is missing from\n{text}");
    }
    assert_eq!(text.matches("BEGIN:VEVENT").count(), 2);
    assert_eq!(text.matches("BEGIN:VTIMEZONE").count(), 1, "one VTIMEZONE for the one zone");
    assert!(text.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"), "{text}");
    for physical in text.split("\r\n") {
        assert!(physical.len() <= 75, "{} octets: {physical:?}", physical.len());
    }
}

#[test]
fn an_all_day_event_ends_the_day_after_its_last_day() {
    let all = read(GOOGLE);
    let retreat = &resource(&all, "allday-1@google.com").events[0];
    assert_eq!(
        retreat.when,
        When::AllDay {
            first: date("2026-12-24"),
            days: 2
        }
    );
    let text = write_with(&resource(&all, "allday-1@google.com").events, &database());
    assert!(
        text.contains("DTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\n"),
        "{text}"
    );
    assert_eq!(text.matches("VTIMEZONE").count(), 0, "all-day events need no zone");
}

// ── every provider's file reads back as the same events ─────────────────

#[test]
fn every_fixture_round_trips_through_write_and_read() {
    for (name, text) in [
        ("google", GOOGLE),
        ("icloud", ICLOUD),
        ("fastmail", FASTMAIL),
        ("nextcloud", NEXTCLOUD),
        ("exchange", EXCHANGE),
    ] {
        let first = read(text);
        assert!(!first.is_empty(), "{name} has events");
        for resource in &first {
            let written = write_with(&resource.events, &database());
            let again = parse(
                &written,
                &Reading {
                    zones: &database(),
                    floating: Zone::new("America/New_York"),
                },
                &origin(),
            )
            .unwrap_or_else(|why| panic!("{name}: what we wrote can't be read: {why}\n{written}"));
            assert_eq!(
                again,
                vec![resource.clone()],
                "{name} {} changed in a round trip:\n{written}",
                resource.uid
            );
        }
    }
}

#[test]
fn every_fixture_round_trips_with_no_tz_database_too() {
    // A device with no tz database: the file's own VTIMEZONE says what a
    // TZID means, and what is written says it again.
    for (name, text) in [
        ("google", GOOGLE),
        ("icloud", ICLOUD),
        ("nextcloud", NEXTCLOUD),
        ("exchange", EXCHANGE),
    ] {
        let first = read_with(text, &FixedZones);
        for resource in &first {
            let written = write_with(&resource.events, &FixedZones);
            let reading = Reading {
                zones: &FixedZones,
                floating: Zone::utc(),
            };
            let again = parse(&written, &reading, &origin()).unwrap_or_else(|why| panic!("{name}: {why}\n{written}"));
            assert_eq!(again, vec![resource.clone()], "{name} {} changed:\n{written}", resource.uid);
        }
    }
}

// ── iCloud ──────────────────────────────────────────────────────────────

#[test]
fn icloud_structured_location_and_reminder_are_kept_as_written() {
    let all = read(ICLOUD);
    let service = &resource(&all, "8F2C9A3E-5B1D-4F7E-9C3A-1D2E3F4A5B6C").events[0];
    assert_eq!(service.title, "Sunday service");
    assert_eq!(service.place, "Grace Church\n12 Main St\nSpringfield, IL");
    assert_eq!(
        timed(service),
        (at("2026-12-13T16:00:00Z"), at("2026-12-13T18:00:00Z"), "America/Chicago")
    );
    let structured = service
        .outside
        .as_ref()
        .expect("outside")
        .extra
        .iter()
        .find(|(name, _)| name.starts_with("X-APPLE-STRUCTURED-LOCATION"))
        .expect("kept");
    assert_eq!(structured.1, "geo:39.78,-89.65");
    assert!(structured.0.contains("X-TITLE=Grace Church"), "{}", structured.0);
    assert!(extra(service, "BEGIN:VALARM").expect("alarm").contains("TRIGGER:-PT1H"));
}

#[test]
fn a_utc_series_is_in_utc_and_its_rule_parses() {
    let all = read(ICLOUD);
    let potluck = &resource(&all, "3D1B6F52-77AA-4E0C-8B15-0A9C2E4D7F10").events[0];
    assert_eq!(timed(potluck), (at("2026-12-06T18:00:00Z"), at("2026-12-06T20:00:00Z"), "UTC"));
    assert!(
        potluck.recurrence.as_ref().is_some_and(|rule| rule.rule().is_some()),
        "FREQ=MONTHLY;BYDAY=1SU is a rule Task expands"
    );
}

// ── Fastmail ────────────────────────────────────────────────────────────

#[test]
fn a_duration_is_an_end_and_an_until_date_time_is_understood() {
    let all = read(FASTMAIL);
    let council = &resource(&all, "fm-council-0001@fastmail.com").events[0];
    assert_eq!(timed(council), (at("2026-12-10T15:30:00Z"), at("2026-12-10T17:00:00Z"), "UTC"));
    let rule = council.recurrence.as_ref().expect("it repeats");
    assert_eq!(rule.raw(), "FREQ=WEEKLY;INTERVAL=2;UNTIL=20270601T035959Z");
    assert!(
        rule.rule().is_some(),
        "an UNTIL with a time and a Z, as Fastmail and Google write it, is expanded"
    );
}

#[test]
fn the_last_weekday_of_the_month_is_understood_and_goes_back_exactly_as_it_came() {
    let all = read(FASTMAIL);
    let report = resource(&all, "fm-monthend-0002@fastmail.com");
    let rule = report.events[0].recurrence.as_ref().expect("kept");
    assert_eq!(rule.raw(), "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1");
    assert!(rule.rule().is_some(), "every month-end report shows, not only the first");
    assert!(write_with(&report.events, &database()).contains("RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\r\n"));
}

#[test]
fn a_time_with_no_zone_is_in_the_calendars_own() {
    let all = read(FASTMAIL);
    let standup = &resource(&all, "fm-floating-0003@fastmail.com").events[0];
    // 09:00 in New York in December.
    assert_eq!(
        timed(standup),
        (at("2026-12-11T14:00:00Z"), at("2026-12-11T14:30:00Z"), "America/New_York")
    );
    assert_eq!(standup.notes, "Notes: one, two; three\\ four");
    let text = write_with(&resource(&all, "fm-floating-0003@fastmail.com").events, &database());
    assert!(text.contains("DESCRIPTION:Notes: one\\, two\\; three\\\\ four\r\n"), "{text}");
}

// ── Nextcloud ───────────────────────────────────────────────────────────

#[test]
fn a_yearly_all_day_birthday_and_its_categories() {
    let all = read(NEXTCLOUD);
    let birthday = &resource(&all, "6c1e0f0a-2d5b-4c47-8d0a-1f6a1d5c0001").events[0];
    assert_eq!(
        birthday.when,
        When::AllDay {
            first: date("2026-03-14"),
            days: 1
        }
    );
    assert_eq!(birthday.recurrence.as_ref().map(Recurrence::raw), Some("FREQ=YEARLY"));
    assert_eq!(extra(birthday, "CATEGORIES"), Some("Family,Birthday"), "a list keeps its commas");
    let text = write_with(&resource(&all, "6c1e0f0a-2d5b-4c47-8d0a-1f6a1d5c0001").events, &database());
    assert!(text.contains("CATEGORIES:Family,Birthday\r\n"), "{text}");
}

#[test]
fn rdate_and_custom_properties_are_kept_for_the_way_back() {
    let all = read(NEXTCLOUD);
    let choir = &resource(&all, "6c1e0f0a-2d5b-4c47-8d0a-1f6a1d5c0002").events[0];
    assert_eq!(extra(choir, "RDATE;TZID=Europe/Berlin"), Some("20261212T100000"));
    assert_eq!(extra(choir, "X-NEXTCLOUD-ROOM"), Some("hall"));
    assert_eq!(extra(choir, "URL"), Some("https://cloud.example.org/apps/calendar/e/1"));
}

// ── Exchange: a zone only the file knows ────────────────────────────────

#[test]
fn a_windows_zone_name_is_read_from_the_files_own_timezone() {
    let all = read_with(EXCHANGE, &FixedZones);
    let planning = &resource(&all, "040000008200E00074C5B7101A82E00800000000").events[0];
    // December: +01:00. 10:00 there is 09:00 UTC.
    assert_eq!(
        timed(planning),
        (at("2026-12-15T09:00:00Z"), at("2026-12-15T10:00:00Z"), "W. Europe Standard Time")
    );
    let summer = &resource(&all, "040000008200E00074C5B7101A82E00800000001").events[0];
    // July 2027: +02:00, from a yearly rule that started in 1601.
    assert_eq!(timed(summer).0, at("2027-07-15T08:00:00Z"));
    assert_eq!(
        planning
            .outside
            .as_ref()
            .expect("outside")
            .extra
            .iter()
            .find(|(name, _)| name.starts_with("ORGANIZER"))
            .expect("organizer")
            .0,
        "ORGANIZER;CN=\"Meyer, Anna\""
    );
}

// ── What Task makes ─────────────────────────────────────────────────────

#[test]
fn an_event_made_in_task_is_written_with_its_id_as_uid_and_read_back() {
    let mut event = Event::new(
        "task-event-1",
        "Dentist; 2nd visit, bring forms",
        When::Timed {
            start: time::Zoned::new(
                at("2026-12-14T14:00:00Z"),
                Zone::new("America/New_York"),
                Offset::hours_minutes(-5, 0),
            ),
            end: time::Zoned::new(
                at("2026-12-14T15:00:00Z"),
                Zone::new("America/New_York"),
                Offset::hours_minutes(-5, 0),
            ),
        },
    );
    event.place = "12 Main St".into();
    event.notes = "line one\nline two".into();
    let text = write_with(std::slice::from_ref(&event), &database());
    assert!(
        text.contains("UID:task-event-1\r\n") && text.contains("SUMMARY:Dentist\\; 2nd visit\\, bring forms\r\n"),
        "{text}"
    );
    assert!(text.contains("DESCRIPTION:line one\\nline two\r\n"));
    let back = &read(&text)[0].events[0];
    assert_eq!(
        (back.title.as_str(), back.place.as_str(), back.notes.as_str()),
        (event.title.as_str(), "12 Main St", "line one\nline two")
    );
    assert_eq!(back.when, event.when);
    assert_eq!(back.outside.as_ref().map(|outside| outside.uid.as_str()), Some("task-event-1"));
}

#[test]
fn a_zone_is_written_with_its_changes_as_a_vtimezone() {
    let all = read(GOOGLE);
    let text = write_with(&resource(&all, "7q1f0a4c2d@google.com").events, &database());
    let zone = &text[text.find("BEGIN:VTIMEZONE").expect("one")..text.find("END:VTIMEZONE").expect("closed")];
    assert!(zone.contains("TZID:America/New_York"), "{zone}");
    assert!(
        zone.contains("BEGIN:DAYLIGHT\r\nDTSTART:20270314T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nEND:DAYLIGHT"),
        "{zone}"
    );
    assert!(
        zone.contains("BEGIN:STANDARD\r\nDTSTART:20261101T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD"),
        "{zone}"
    );
}

#[test]
fn an_override_whose_series_is_not_in_the_file_is_kept_for_the_way_back() {
    // An invitation to one meeting of someone else's series.
    let text = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:theirs\nDTSTAMP:20261201T000000Z\nRECURRENCE-ID:20261214T190000Z\nDTSTART:20261214T200000Z\nDTEND:20261214T210000Z\nSUMMARY:One meeting\nEND:VEVENT\nEND:VCALENDAR\n";
    let all = read(text);
    let only = &all[0].events[0];
    assert!(only.of.is_none(), "there is no series here to replace a meeting of");
    assert_eq!(only.id.0, "theirs@2026-12-14");
    let written = write_with(&all[0].events, &database());
    assert!(written.contains("RECURRENCE-ID:20261214T190000Z\r\n"), "{written}");
    assert_eq!(read(&written), all);
}

// ── What is refused ─────────────────────────────────────────────────────

#[test]
fn text_that_is_not_a_calendar_and_events_that_cannot_be_read_are_errors() {
    let reading = Reading {
        zones: &FixedZones,
        floating: Zone::utc(),
    };
    assert!(matches!(parse("hello", &reading, &origin()), Err(IcalError::Syntax(_))));
    let wrap = |body: &str| format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{body}END:VEVENT\r\nEND:VCALENDAR\r\n");
    assert!(matches!(
        parse(&wrap("DTSTART:20261211T100000Z\r\n"), &reading, &origin()),
        Err(IcalError::Missing { what: "UID", .. })
    ));
    assert!(matches!(
        parse(&wrap("UID:a\r\n"), &reading, &origin()),
        Err(IcalError::Missing { what: "DTSTART", .. })
    ));
    assert!(matches!(
        parse(&wrap("UID:a\r\nDTSTART:soon\r\n"), &reading, &origin()),
        Err(IcalError::Bad { .. })
    ));
    let two = format!(
        "{}{}",
        wrap("UID:a\r\nDTSTART:20261211T100000Z\r\n").trim_end_matches("END:VCALENDAR\r\n"),
        "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261212T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    assert!(matches!(parse(&two, &reading, &origin()), Err(IcalError::TwoSeries { .. })));
    assert_eq!(
        render::<FixedZones>(
            &[],
            &Writing {
                zones: &FixedZones,
                stamp: Instant(0)
            }
        ),
        Err(IcalError::NothingToWrite)
    );
}

#[test]
fn a_file_with_other_objects_gives_only_its_events_and_a_byte_order_mark_is_ignored() {
    let text = "\u{feff}BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VTODO\nUID:todo-1\nSUMMARY:Pay rent\nEND:VTODO\nBEGIN:VEVENT\nUID:e1\nDTSTART:20261211T100000Z\nSUMMARY:Lunch\nEND:VEVENT\nEND:VCALENDAR\n";
    let all = read(text);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].events[0].title, "Lunch");
    assert_eq!(
        timed(&all[0].events[0]),
        (at("2026-12-11T10:00:00Z"), at("2026-12-11T10:00:00Z"), "UTC"),
        "no end: no length"
    );
}

#[test]
fn a_timed_series_ends_at_a_moment_so_a_phone_keeps_its_last_meeting() {
    let start = time::Zoned::utc(at("2026-11-03T15:00:00Z"));
    let when = When::timed(start.clone(), start.plus(time::Duration::hours(1))).expect("a span");
    let mut class = Event::new("class", "Class", when);
    // What Task's own edits leave: the last day.
    class.recurrence = Some(Recurrence::new("FREQ=WEEKLY;UNTIL=20261117"));
    let text = write_with(&[class], &FixedZones);
    assert!(text.contains("RRULE:FREQ=WEEKLY;UNTIL=20261117T150000Z\r\n"), "{text}");
}

#[test]
fn a_series_cut_short_ends_at_a_moment_in_utc() {
    let zones = database();
    // 19:00 on the wall in New York.
    let start = time::Zoned::new(
        at("2026-11-04T00:00:00Z"),
        Zone::new("America/New_York"),
        Offset::hours_minutes(-5, 0),
    );
    let mut class = Event::new(
        "class",
        "Class",
        When::Timed {
            end: start.plus(time::Duration::hours(1)),
            start,
        },
    );
    class.recurrence = Some(Recurrence::new("FREQ=DAILY"));
    let id = event::EventId("class".into());
    let cut = event::Calendar::from_events([class])
        .apply(
            &zones,
            &event::EventAction::Delete {
                id: id.clone(),
                scope: event::Scope::ThisAndFollowing,
                occurrence: Some(date("2026-11-18")),
            },
        )
        .expect("it can be cut short");
    let text = write_with(&[cut.get(&id).expect("the earlier half").clone()], &zones);
    assert!(text.contains("RRULE:FREQ=DAILY;UNTIL=20261118T000000Z\r\n"), "{text}");
}
