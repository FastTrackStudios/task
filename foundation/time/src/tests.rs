use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn date(text: &str) -> Date {
    text.parse().expect("a date")
}

fn instant(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

// ── dates ───────────────────────────────────────────────────────────────

#[test]
fn calendar_arithmetic() {
    for text in ["1970-01-01", "2000-02-29", "2026-11-22", "1899-12-31", "2400-03-01"] {
        assert_eq!(Date::from_days(date(text).days_since_epoch()).unwrap().to_string(), text);
    }
    assert_eq!(date("2026-11-22").weekday(), Weekday::Sunday);
    assert_eq!(date("2026-11-24").weekday(), Weekday::Tuesday);
    assert_eq!(date("1970-01-01").weekday(), Weekday::Thursday);
    assert!(Date::new(2026, 2, 29).is_none());
    assert!(Date::new(2026, 13, 1).is_none());
    assert!(Date::new(0, 1, 1).is_none());
    assert_eq!(date("2026-12-31").plus_days(1), Some(date("2027-01-01")));
    assert_eq!(date("2027-03-01").plus_days(-1), Some(date("2027-02-28")));
    assert_eq!(date("2026-12-11").days_after(date("2026-12-01")), 10);
}

#[test]
fn dates_are_written_and_read_the_way_files_have_them() {
    assert_eq!(date("2026-12-11").to_string(), "2026-12-11");
    // An old `due` kept a full timestamp: its day is the date.
    assert_eq!(date("2026-12-11T17:07:00Z"), date("2026-12-11"));
    // iCalendar writes it without dashes.
    assert_eq!(date("20261211"), date("2026-12-11"));
    for bad in ["", "tomorrow", "2026-02-30", "2026-1-1", "26-12-11"] {
        assert!(bad.parse::<Date>().is_err(), "{bad}");
    }
    let json = serde_json::to_string(&date("2026-12-11")).unwrap();
    assert_eq!(json, "\"2026-12-11\"");
    assert_eq!(serde_json::from_str::<Date>(&json).unwrap(), date("2026-12-11"));
    assert!(serde_json::from_str::<Date>("\"2026-02-30\"").is_err(), "a bad date never loads");
}

#[test]
fn a_time_of_day_is_a_wall_clock_reading() {
    let at: TimeOfDay = "19:30".parse().unwrap();
    assert_eq!((at.hour(), at.minute(), at.second()), (19, 30, 0));
    assert_eq!(at.to_string(), "19:30");
    assert_eq!("07:05:09".parse::<TimeOfDay>().unwrap().to_string(), "07:05:09");
    for bad in ["24:00", "7:30", "12:60", "12", "12:00:00:00", "ab:cd"] {
        assert!(bad.parse::<TimeOfDay>().is_err(), "{bad}");
    }
}

// ── instants and zones ──────────────────────────────────────────────────

#[test]
fn an_instant_reads_rfc_3339_with_any_offset() {
    assert_eq!(instant("1970-01-01T00:00:00Z"), Instant(0));
    assert_eq!(instant("2026-12-11T12:07:00-05:00"), instant("2026-12-11T17:07:00Z"));
    assert_eq!(instant("2026-12-11T17:07:00.250Z"), instant("2026-12-11T17:07:00Z"));
    assert_eq!(instant("2026-12-11T17:07:00Z").to_string(), "2026-12-11T17:07:00Z");
    assert!(Instant::parse_rfc3339("yesterday").is_err());
}

#[test]
fn an_offset_is_written_the_way_calendars_write_it() {
    assert_eq!("+05:30".parse::<Offset>().unwrap(), Offset(19_800));
    assert_eq!("-0500".parse::<Offset>().unwrap(), Offset(-18_000));
    assert_eq!("Z".parse::<Offset>().unwrap(), Offset::UTC);
    assert_eq!(Offset(-18_000).to_string(), "-05:00");
    assert_eq!(Zone::fixed(Offset(19_800)).name(), "+05:30");
    assert_eq!(Zone::fixed(Offset::UTC), Zone::utc());
    assert!("+25:00".parse::<Offset>().is_err());
}

/// New York in 2026: EST (-05:00) until 2:00 on March 8, EDT (-04:00) until
/// 2:00 on November 1.
fn new_york() -> ZoneTable {
    ZoneTable::new().with(
        "America/New_York",
        Rules {
            initial: Offset(-5 * 3600),
            changes: vec![
                (instant("2026-03-08T07:00:00Z"), Offset(-4 * 3600)),
                (instant("2026-11-01T06:00:00Z"), Offset(-5 * 3600)),
            ],
        },
    )
}

fn ny() -> Zone {
    Zone::new("America/New_York")
}

fn wall(text: &str) -> DateTime {
    let (day, clock) = text.split_once(' ').unwrap();
    DateTime::new(date(day), clock.parse().unwrap())
}

#[test]
fn a_zoned_instant_shows_the_wall_clock_its_person_saw() {
    let zones = new_york();
    let winter = zones.zoned(&ny(), instant("2026-01-15T00:30:00Z")).unwrap();
    assert_eq!(winter.offset, Offset(-18_000));
    assert_eq!(winter.local(), wall("2026-01-14 19:30"));
    let summer = zones.zoned(&ny(), instant("2026-07-15T00:30:00Z")).unwrap();
    assert_eq!(summer.offset, Offset(-14_400));
    assert_eq!(summer.local(), wall("2026-07-14 20:30"));
    assert_eq!(
        zones.zoned(&Zone::new("Mars/Olympus"), Instant(0)),
        None,
        "an unknown zone is not guessed"
    );
}

#[test]
fn the_same_wall_time_is_a_different_instant_after_the_clocks_change() {
    let zones = new_york();
    let before = zones.at_local(&ny(), wall("2026-03-07 19:00")).unwrap();
    let after = zones.at_local(&ny(), wall("2026-03-09 19:00")).unwrap();
    assert_eq!(before.instant, instant("2026-03-08T00:00:00Z"));
    assert_eq!(after.instant, instant("2026-03-09T23:00:00Z"));
    assert_eq!(after.instant.0 - before.instant.0, 47 * 3600, "a day of 23 hours in between");
}

#[test]
fn a_wall_time_that_happened_twice_or_never_has_one_answer() {
    let zones = new_york();
    // 01:30 on November 1 happened twice: the first is the one a calendar uses.
    match zones.resolve(&ny(), wall("2026-11-01 01:30")).unwrap() {
        Resolution::Twice { first, second } => {
            assert_eq!(first.instant, instant("2026-11-01T05:30:00Z"));
            assert_eq!(second.instant, instant("2026-11-01T06:30:00Z"));
        }
        other => panic!("{other:?}"),
    }
    // 02:30 on March 8 never happened: the offset before the jump, so 03:30 on the wall.
    match zones.resolve(&ny(), wall("2026-03-08 02:30")).unwrap() {
        Resolution::Skipped(at) => {
            assert_eq!(at.instant, instant("2026-03-08T07:30:00Z"));
            assert_eq!(at.local(), wall("2026-03-08 03:30"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        zones.resolve(&ny(), wall("2026-06-01 12:00")).unwrap(),
        Resolution::Single(_)
    ));
}

#[test]
fn fixed_zones_need_no_table() {
    let at = FixedZones.at_local(&Zone::fixed(Offset(19_800)), wall("2026-12-11 08:00")).unwrap();
    assert_eq!(at.instant, instant("2026-12-11T02:30:00Z"));
    assert_eq!(FixedZones.offset_at(&ny(), Instant(0)), None);
}

// ── intervals and what an occasion covers ──────────────────────────────

#[test]
fn an_interval_includes_its_start_and_not_its_end() {
    let morning = Interval::new(Instant(0), Instant(3600)).unwrap();
    let next = Interval::new(Instant(3600), Instant(7200)).unwrap();
    assert!(morning.contains(Instant(0)) && !morning.contains(Instant(3600)));
    assert!(!morning.overlaps(&next), "back to back shares an edge, not time");
    assert!(Interval::new(Instant(5), Instant(1)).is_none());
    let instant_event = Interval::new(Instant(3600), Instant(3600)).unwrap();
    assert!(instant_event.overlaps(&next) && !instant_event.overlaps(&morning));
    assert_eq!(
        morning
            .clipped_to(&Interval::new(Instant(1800), Instant(9000)).unwrap())
            .unwrap()
            .length(),
        Duration::minutes(30)
    );
}

#[test]
fn a_duration_is_written_the_short_way() {
    assert_eq!(Duration::minutes(90).to_string(), "1h30m");
    assert_eq!(Duration::minutes(45).to_string(), "45m");
    assert_eq!(Duration::hours(2).to_string(), "2h");
    assert_eq!(Duration(0).to_string(), "0s");
    assert_eq!(Duration(-5).clamped(), Duration::ZERO);
}

#[test]
fn all_day_is_days_and_timed_is_instants() {
    let day = When::AllDay {
        first: date("2026-12-24"),
        days: 3,
    };
    assert!(day.is_all_day());
    assert_eq!(day.end_date(), date("2026-12-27"), "iCalendar's DTEND, the day after the last");
    assert_eq!(day.length(), Duration::days(3));
    let start = FixedZones.zoned(&Zone::utc(), instant("2026-12-11T17:00:00Z")).unwrap();
    let end = start.plus(Duration::hours(1));
    let timed = When::timed(start.clone(), end).unwrap();
    assert_eq!(timed.length(), Duration::hours(1));
    assert!(
        When::timed(start.plus(Duration::hours(1)), start).is_none(),
        "an end before its start is refused"
    );
}

// ── recurrence (Drive's recur.rs tests, onto Date) ──────────────────────

fn dates(rule: &str, start: &str, from: &str, to: &str) -> Vec<alloc::string::String> {
    Rule::parse(rule)
        .unwrap()
        .dates(date(start), date(from), date(to))
        .into_iter()
        .map(|d| d.to_string())
        .collect()
}

#[test]
fn every_sunday_and_every_other_tuesday() {
    assert_eq!(
        dates("FREQ=WEEKLY;BYDAY=SU", "2026-11-01", "2026-11-20", "2026-12-10"),
        ["2026-11-22", "2026-11-29", "2026-12-06"]
    );
    // Without BYDAY: the start's weekday.
    assert_eq!(
        dates("FREQ=WEEKLY;INTERVAL=2", "2026-11-03", "2026-11-01", "2026-12-15"),
        ["2026-11-03", "2026-11-17", "2026-12-01", "2026-12-15"]
    );
    // Two weekdays, starting mid-week: nothing before the start.
    assert_eq!(
        dates("FREQ=WEEKLY;BYDAY=TU,TH", "2026-11-26", "2026-11-01", "2026-12-04"),
        ["2026-11-26", "2026-12-01", "2026-12-03"]
    );
}

#[test]
fn monthly_by_weekday_or_day() {
    // The first Sunday, and the last Friday.
    assert_eq!(
        dates("FREQ=MONTHLY;BYDAY=1SU", "2026-11-01", "2026-11-01", "2027-02-28"),
        ["2026-11-01", "2026-12-06", "2027-01-03", "2027-02-07"]
    );
    assert_eq!(
        dates("FREQ=MONTHLY;BYDAY=-1FR", "2026-11-01", "2026-11-01", "2026-12-31"),
        ["2026-11-27", "2026-12-25"]
    );
    // The 31st: months without one are skipped; -1 is the last day.
    assert_eq!(
        dates("FREQ=MONTHLY", "2026-01-31", "2026-01-01", "2026-05-31"),
        ["2026-01-31", "2026-03-31", "2026-05-31"]
    );
    assert_eq!(
        dates("FREQ=MONTHLY;BYMONTHDAY=-1", "2026-01-01", "2026-01-01", "2026-03-31"),
        ["2026-01-31", "2026-02-28", "2026-03-31"]
    );
}

#[test]
fn until_count_daily_and_yearly() {
    assert_eq!(
        dates("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261206", "2026-11-22", "2026-01-01", "2027-12-31"),
        ["2026-11-22", "2026-11-29", "2026-12-06"]
    );
    // COUNT counts from the first date, even before the range.
    assert_eq!(
        dates("FREQ=WEEKLY;BYDAY=TH;COUNT=4", "2026-11-05", "2026-11-20", "2027-12-31"),
        ["2026-11-26"]
    );
    assert_eq!(
        dates("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", "2026-11-20", "2026-11-20", "2026-11-25"),
        ["2026-11-20", "2026-11-23", "2026-11-24", "2026-11-25"]
    );
    // Feb 29 only in leap years.
    assert_eq!(
        dates("FREQ=YEARLY", "2024-02-29", "2024-01-01", "2028-12-31"),
        ["2024-02-29", "2028-02-29"]
    );
    // A rule from far back still expands quickly over a near range.
    assert_eq!(
        dates("FREQ=DAILY", "1990-01-01", "2026-11-22", "2026-11-23"),
        ["2026-11-22", "2026-11-23"]
    );
}

#[test]
fn rules_read_and_write() {
    for text in [
        "FREQ=WEEKLY;BYDAY=SU",
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH;UNTIL=20270601",
        "FREQ=MONTHLY;BYDAY=1SU,-1FR",
        "FREQ=MONTHLY;BYMONTHDAY=15;COUNT=6",
        "FREQ=DAILY",
    ] {
        assert_eq!(Rule::parse(text).unwrap().to_string(), text);
    }
    assert_eq!(Rule::weekly(&[Weekday::Sunday]).to_string(), "FREQ=WEEKLY;BYDAY=SU");
    assert_eq!(
        Rule::parse("RRULE:FREQ=WEEKLY;UNTIL=2027-06-01").unwrap().until,
        Some(date("2027-06-01"))
    );
    assert_eq!(
        Rule::parse("FREQ=WEEKLY;UNTIL=20270601T235959Z").unwrap().until,
        Some(date("2027-06-01"))
    );
    for bad in [
        "",
        "BYDAY=SU",
        "FREQ=HOURLY",
        "FREQ=WEEKLY;BYDAY=\u{e9}U",
        "FREQ=WEEKLY;BYDAY=1SU",
        "FREQ=DAILY;INTERVAL=0",
        "FREQ=WEEKLY;BYSETPOS=1",
    ] {
        assert!(Rule::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_rule_says_what_it_is_the_way_the_editor_does() {
    // Old Task's `describes_common_cadences`.
    assert_eq!(Rule::parse("FREQ=WEEKLY;BYDAY=SU").unwrap().describe(), "weekly");
    assert_eq!(Rule::parse("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU").unwrap().describe(), "biweekly");
    assert_eq!(Rule::parse("FREQ=MONTHLY").unwrap().describe(), "monthly");
    assert_eq!(Rule::parse("FREQ=DAILY").unwrap().describe(), "daily");
    assert_eq!(Rule::parse("FREQ=WEEKLY;INTERVAL=3").unwrap().describe(), "every 3 weeks");
}

#[test]
fn the_next_date_after_one_and_the_two_halves_of_a_split_rule() {
    let weekly = Rule::parse("FREQ=WEEKLY;BYDAY=MO").unwrap();
    let start = date("2026-11-02");
    assert_eq!(weekly.next_after(start, date("2026-11-02")), Some(date("2026-11-09")));
    assert_eq!(weekly.next_after(start, date("2026-11-04")), Some(date("2026-11-09")));
    let ten = Rule::parse("FREQ=DAILY;COUNT=10").unwrap();
    assert_eq!(
        ten.next_after(date("2026-11-01"), date("2026-11-10")),
        None,
        "ten days is all there is"
    );
    // Split at the 6th: the first part has five dates, the second the other five.
    let (first, second) = (
        ten.ending_before(date("2026-11-01"), date("2026-11-06")),
        ten.starting_at(date("2026-11-01"), date("2026-11-06")),
    );
    assert_eq!((first.count, second.count), (Some(5), Some(5)));
    let open = weekly.ending_before(start, date("2026-11-16"));
    assert_eq!(open.until, Some(date("2026-11-15")));
    assert_eq!(open.dates(start, start, date("2027-01-01")).len(), 2);
}
