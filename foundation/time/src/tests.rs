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
                (instant("2027-03-14T07:00:00Z"), Offset(-4 * 3600)),
                (instant("2027-11-07T06:00:00Z"), Offset(-5 * 3600)),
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
        dates("FREQ=MONTHLY;BYDAY=-1FR", "2026-11-27", "2026-11-01", "2026-12-31"),
        ["2026-11-27", "2026-12-25"]
    );
    // The 31st: months without one are skipped; -1 is the last day.
    assert_eq!(
        dates("FREQ=MONTHLY", "2026-01-31", "2026-01-01", "2026-05-31"),
        ["2026-01-31", "2026-03-31", "2026-05-31"]
    );
    assert_eq!(
        dates("FREQ=MONTHLY;BYMONTHDAY=-1", "2026-01-31", "2026-01-01", "2026-03-31"),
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
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=SU",
        "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "FREQ=YEARLY;BYWEEKNO=20,-1;BYDAY=MO",
        "FREQ=YEARLY;BYYEARDAY=1,-1;UNTIL=20270601T035959Z",
        "FREQ=DAILY;UNTIL=20270601T190000",
    ] {
        assert_eq!(Rule::parse(text).unwrap().to_string(), text);
    }
    assert_eq!(Rule::weekly(&[Weekday::Sunday]).to_string(), "FREQ=WEEKLY;BYDAY=SU");
    assert_eq!(
        Rule::parse("RRULE:FREQ=WEEKLY;UNTIL=2027-06-01").unwrap().until,
        Some(Until::Day(date("2027-06-01")))
    );
    assert_eq!(
        Rule::parse("FREQ=WEEKLY;UNTIL=20270601T235959Z").unwrap().until,
        Some(Until::At(instant("2027-06-01T23:59:59Z")))
    );
    for bad in [
        "",
        "BYDAY=SU",
        "FREQ=HOURLY",
        "FREQ=WEEKLY;BYDAY=\u{e9}U",
        "FREQ=WEEKLY;BYDAY=1SU",
        "FREQ=DAILY;INTERVAL=0",
        "FREQ=WEEKLY;BYSETPOS=1",
        "FREQ=DAILY;COUNT=0",
        "FREQ=DAILY;BYHOUR=9,17",
        "FREQ=MONTHLY;BYDAY=",
        "FREQ=MONTHLY;BYDAY=+SU",
        "FREQ=MONTHLY;BYMONTHDAY=0",
        "FREQ=MONTHLY;BYMONTHDAY=32",
        "FREQ=YEARLY;BYMONTH=13",
        "FREQ=WEEKLY;BYWEEKNO=3",
        "FREQ=WEEKLY;UNTIL=20270601T99",
        "FREQ=WEEKLY;UNTIL=soon",
        "RSCALE=HEBREW;FREQ=YEARLY",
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
    assert_eq!(open.until, Some(Until::Day(date("2026-11-15"))));
    assert_eq!(open.dates(start, start, date("2027-01-01")).len(), 2);
}

/// 500 random rules, with the days python-dateutil gives for them (the
/// reference every calendar library is held to): rule, start, from, to, days.
const DATEUTIL: &str = include_str!("recur/dateutil.txt");

/// A line's rule, start and days. dateutil leaves out a start the rule
/// doesn't name; here it is the first meeting, and `COUNT` counts it.
fn vector(line: &str) -> (Rule, Date, Vec<Date>) {
    let parts: Vec<&str> = line.split('|').collect();
    let (mut rule, start) = (Rule::parse(parts[0]).unwrap(), date(parts[1]));
    let mut days: Vec<Date> = parts[4].split_whitespace().map(date).collect();
    let uncounted = Rule {
        count: None,
        ..rule.clone()
    };
    if uncounted.first_named(start) != Some(start) {
        rule.count = rule.count.map(|count| count + 1);
        if (date(parts[2])..=date(parts[3])).contains(&start) {
            days.insert(0, start);
        }
    }
    (rule, start, days)
}

#[test]
fn every_rule_falls_on_the_days_dateutil_says() {
    let mut checked = 0;
    for line in DATEUTIL.lines() {
        let (rule, start, days) = vector(line);
        let range: Vec<Date> = line.split('|').skip(2).take(2).map(date).collect();
        assert_eq!(rule.dates(start, range[0], range[1]), days, "{line}");
        // Written and read again, it is the same rule.
        assert_eq!(Rule::parse(&rule.to_string()).unwrap(), rule, "{rule}");
        checked += 1;
    }
    assert!(checked >= 500, "{checked} rules");
}

#[test]
fn the_first_date_after_agrees_with_the_days_of_the_range() {
    for line in DATEUTIL.lines() {
        let (rule, start, days) = vector(line);
        for pair in days.windows(2) {
            assert_eq!(rule.next_after(start, pair[0]), Some(pair[1]), "{line}");
            assert_eq!(rule.nth(start, rule.count_before(start, pair[1])), Some(pair[1]), "{line}");
            assert!(rule.falls_on(start, pair[0]), "{line}");
        }
        // Split anywhere, the two halves have the days of the whole.
        if let [first, .., middle, last] = days.as_slice() {
            let (before, after) = (rule.ending_before(start, *middle), rule.starting_at(start, *middle));
            let mut both = before.dates(start, *first, *last);
            both.extend(after.dates(*middle, *first, *last));
            // The later half counts its weeks and months from its own start,
            // which is one of the rule's own periods, so nothing shifts.
            assert_eq!(both, days, "{line}");
        }
    }
}

#[test]
fn rules_real_calendars_send() {
    // Google, a fortnight counted from Sunday: the 6th and the 8th are one week.
    assert_eq!(
        dates(
            "FREQ=WEEKLY;WKST=SU;INTERVAL=2;BYDAY=SU,TU",
            "2026-12-06",
            "2026-12-01",
            "2026-12-31"
        ),
        ["2026-12-06", "2026-12-08", "2026-12-20", "2026-12-22"]
    );
    // Outlook: Christmas, the last weekday of the month, the second Tuesday of March.
    assert_eq!(
        dates("FREQ=YEARLY;BYMONTHDAY=25;BYMONTH=12", "2026-12-25", "2026-01-01", "2028-12-31"),
        ["2026-12-25", "2027-12-25", "2028-12-25"]
    );
    assert_eq!(
        dates(
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
            "2026-10-30",
            "2026-10-01",
            "2027-01-31"
        ),
        ["2026-10-30", "2026-11-30", "2026-12-31", "2027-01-29"]
    );
    assert_eq!(
        dates("FREQ=YEARLY;BYDAY=2TU;BYMONTH=3", "2026-03-10", "2026-01-01", "2027-12-31"),
        ["2026-03-10", "2027-03-09"]
    );
    // Friday the 13th.
    assert_eq!(
        dates("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13", "2026-02-13", "2026-01-01", "2026-12-31"),
        ["2026-02-13", "2026-03-13", "2026-11-13"]
    );
}

#[test]
fn a_series_ends_on_the_day_its_own_wall_says() {
    let zones = new_york();
    let evening = |day: &str, clock: &str| {
        let start = zones.at_local(&ny(), wall(&alloc::format!("{day} {clock}"))).unwrap();
        When::timed(start.clone(), start.plus(Duration::hours(2))).unwrap()
    };
    // Google ends a series on May 31 at the last second of that day, in UTC.
    let google = Rule::parse("FREQ=DAILY;UNTIL=20270601T035959Z").unwrap();
    let at_seven = evening("2027-05-28", "19:00");
    assert_eq!(google.read_for(&at_seven, &zones).until, Some(Until::Day(date("2027-05-31"))));
    // Apple ends it at the last meeting's own start: that one still happens.
    let apple = Rule::parse("FREQ=DAILY;UNTIL=20270531T230000Z").unwrap();
    assert_eq!(apple.read_for(&at_seven, &zones).until, Some(Until::Day(date("2027-05-31"))));
    // A second earlier, it doesn't.
    let earlier = Rule::parse("FREQ=DAILY;UNTIL=20270531T225959Z").unwrap();
    assert_eq!(earlier.read_for(&at_seven, &zones).until, Some(Until::Day(date("2027-05-30"))));
    let floating = Rule::parse("FREQ=DAILY;UNTIL=20270531T000000").unwrap();
    assert_eq!(floating.read_for(&at_seven, &zones).until, Some(Until::Day(date("2027-05-30"))));

    // Written out, a day becomes the moment of the last meeting on it.
    let ours = Rule::parse("FREQ=DAILY;UNTIL=20270531").unwrap();
    assert_eq!(ours.written_for(&at_seven, &zones), apple);
    assert_eq!(ours.written_for(&at_seven, &zones).read_for(&at_seven, &zones), ours);
    let all_day = When::AllDay {
        first: date("2027-05-28"),
        days: 1,
    };
    assert_eq!(ours.written_for(&all_day, &zones), ours);
    assert_eq!(
        Rule::parse("FREQ=DAILY;UNTIL=20270531T000000Z").unwrap().read_for(&all_day, &zones),
        ours
    );
}

/// `rule` starting on `start` with its meeting on `from` dragged to `to`: its
/// new text, and its first dates.
fn dragged(rule: &str, start: &str, from: &str, to: &str) -> (alloc::string::String, Vec<alloc::string::String>) {
    let moved = Rule::parse(rule).unwrap().moved(date(start), date(from), date(to));
    let days = moved.rule.dates(moved.start, moved.start, date("2028-12-31"));
    (moved.rule.to_string(), days.iter().take(3).map(ToString::to_string).collect())
}

#[test]
fn dragging_a_series_moves_its_rule() {
    // Every Tuesday, dragged to a Wednesday.
    let (rule, days) = dragged("FREQ=WEEKLY;BYDAY=TU", "2026-11-03", "2026-11-17", "2026-11-18");
    assert_eq!((rule.as_str(), days[0].as_str()), ("FREQ=WEEKLY;BYDAY=WE", "2026-11-04"));
    // Only the dragged weekday of several moves.
    let (rule, days) = dragged("FREQ=WEEKLY;BYDAY=MO,WE,FR", "2026-11-02", "2026-11-09", "2026-11-10");
    assert_eq!(rule, "FREQ=WEEKLY;BYDAY=TU,WE,FR");
    assert_eq!(days, ["2026-11-03", "2026-11-04", "2026-11-06"]);
    let (rule, days) = dragged("FREQ=WEEKLY;BYDAY=MO,WE,FR", "2026-11-02", "2026-11-02", "2026-11-05");
    assert_eq!(rule, "FREQ=WEEKLY;BYDAY=WE,TH,FR");
    assert_eq!(days, ["2026-11-04", "2026-11-05", "2026-11-06"]);
    // Every other week, the days stay in the same week…
    let (rule, days) = dragged("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH", "2026-11-02", "2026-11-16", "2026-11-15");
    assert_eq!(rule, "FREQ=WEEKLY;INTERVAL=2;BYDAY=TH,SU;WKST=SU");
    assert_eq!(days, ["2026-11-01", "2026-11-05", "2026-11-15"]);
    // …or all go to the week one of them was dragged to.
    let (rule, days) = dragged("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH", "2026-11-02", "2026-11-16", "2026-11-11");
    assert_eq!(rule, "FREQ=WEEKLY;INTERVAL=2;BYDAY=WE,TH");
    assert_eq!(days, ["2026-10-28", "2026-10-29", "2026-11-11"]);
    // The first Sunday, to the second Saturday; the last Friday, to the last Thursday.
    let (rule, days) = dragged("FREQ=MONTHLY;BYDAY=1SU", "2026-11-01", "2026-12-06", "2026-12-12");
    assert_eq!(
        (rule.as_str(), days[0].as_str(), days[1].as_str()),
        ("FREQ=MONTHLY;BYDAY=2SA", "2026-11-14", "2026-12-12")
    );
    let (rule, days) = dragged("FREQ=MONTHLY;BYDAY=-1FR", "2026-11-27", "2026-11-27", "2026-11-26");
    assert_eq!((rule.as_str(), days[1].as_str()), ("FREQ=MONTHLY;BYDAY=-1TH", "2026-12-31"));
    // The 15th, to the 16th; the last day, to the 1st of the next month.
    let (rule, days) = dragged("FREQ=MONTHLY;BYMONTHDAY=15", "2026-11-15", "2026-12-15", "2026-12-16");
    assert_eq!((rule.as_str(), days[0].as_str()), ("FREQ=MONTHLY;BYMONTHDAY=16", "2026-11-16"));
    let (rule, days) = dragged("FREQ=MONTHLY;BYMONTHDAY=-1", "2027-01-31", "2027-02-28", "2027-03-01");
    assert_eq!((rule.as_str(), days[0].as_str()), ("FREQ=MONTHLY;BYMONTHDAY=1", "2027-02-01"));
    // Christmas on Boxing Day.
    let (rule, days) = dragged("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25", "2026-12-25", "2027-12-25", "2027-12-26");
    assert_eq!(
        (rule.as_str(), days[0].as_str()),
        ("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=26", "2026-12-26")
    );
    // A rule that only says how often follows its start.
    let (rule, days) = dragged("FREQ=MONTHLY", "2026-11-15", "2026-12-15", "2026-12-17");
    assert_eq!((rule.as_str(), days[1].as_str()), ("FREQ=MONTHLY", "2026-12-17"));
    // Back over the end of a month: not every month has a 31st, or a fifth Monday.
    let (rule, days) = dragged("FREQ=MONTHLY;BYDAY=1TU", "2026-11-03", "2026-12-01", "2026-11-30");
    assert_eq!(
        (rule.as_str(), days[0].as_str(), days[1].as_str()),
        ("FREQ=MONTHLY;BYDAY=-1MO", "2026-10-26", "2026-11-30")
    );
    let (rule, days) = dragged("FREQ=MONTHLY;BYMONTHDAY=1", "2026-12-01", "2027-01-01", "2026-12-31");
    assert_eq!(
        (rule.as_str(), days[0].as_str(), days[1].as_str()),
        ("FREQ=MONTHLY;BYMONTHDAY=-1", "2026-11-30", "2026-12-31")
    );
    let (rule, days) = dragged("FREQ=MONTHLY", "2027-01-01", "2027-01-01", "2026-12-31");
    assert_eq!((rule.as_str(), days[2].as_str()), ("FREQ=MONTHLY;BYMONTHDAY=-1", "2027-02-28"));
    // And over the end of it: the last Wednesday, to the first Thursday.
    let (rule, days) = dragged("FREQ=MONTHLY;BYDAY=-1WE", "2027-02-24", "2027-03-31", "2027-04-01");
    assert_eq!((rule.as_str(), days[0].as_str()), ("FREQ=MONTHLY;BYDAY=1TH", "2027-03-04"));
    // Its last meeting moves too, so none is lost at the end.
    let (rule, _) = dragged("FREQ=WEEKLY;BYDAY=TU;UNTIL=20261124", "2026-11-03", "2026-11-17", "2026-11-18");
    assert_eq!(rule, "FREQ=WEEKLY;BYDAY=WE;UNTIL=20261125");
}

#[test]
fn a_dragged_series_keeps_as_many_meetings_and_says_where_each_went() {
    // Every rule with a few days, one of them dragged by up to nine days.
    let mut tried = 0;
    for (at, line) in DATEUTIL.lines().enumerate() {
        let (rule, start, days) = vector(line);
        let (Some(from), true) = (days.get(days.len() / 2).copied(), rule.freq == Freq::Weekly) else {
            continue;
        };
        let to = from.plus_days(at as i64 % 19 - 9).unwrap();
        // Months the rule leaves out are the calendar's, not the meeting's;
        // "the first and the last of these days" has no day to drag.
        if !rule.by_month.is_empty()
            || rule.by_set_pos.len() > 1
            || (rule.by_day.len() > 1 && rule.by_day.iter().any(|day| day.weekday == to.weekday()))
        {
            continue;
        }
        let moved = rule.moved(start, from, to);
        assert_eq!(moved.date(from), Some(to), "{line} to {to}");
        assert!(
            moved.rule.falls_on(moved.start, to),
            "{line} to {to}: {} from {}",
            moved.rule,
            moved.start
        );
        for old in &days {
            let new = moved.date(*old).unwrap();
            // A first meeting on a day the rule never named, that the others
            // went before: it stays by itself, no part of the series.
            if *old == start && new == start && moved.start != start {
                continue;
            }
            assert!(moved.rule.falls_on(moved.start, new), "{line} to {to}: {old} went to {new}");
        }
        tried += 1;
    }
    assert!(tried > 60, "{tried} drags");
}

#[test]
fn a_drag_keeps_the_series_a_person_would_say() {
    for (rule, start, from, to, now, days) in [
        // A quarter's first day, to the last day before it: every month moves.
        (
            "FREQ=YEARLY;BYMONTH=1,4,7,10;BYMONTHDAY=1",
            "2027-01-01",
            "2027-01-01",
            "2026-12-31",
            "FREQ=YEARLY;BYMONTH=3,6,9,12;BYMONTHDAY=-1",
            ["2026-12-31", "2027-03-31", "2027-06-30"],
        ),
        (
            "FREQ=YEARLY;BYMONTH=1,7;BYMONTHDAY=15",
            "2027-01-15",
            "2027-01-15",
            "2027-02-03",
            "FREQ=YEARLY;BYMONTH=2,8;BYMONTHDAY=3",
            ["2027-02-03", "2027-08-03", "2028-02-03"],
        ),
        // A bare rule is on the day of the month it was dropped on.
        (
            "FREQ=MONTHLY",
            "2026-11-28",
            "2027-02-28",
            "2027-03-02",
            "FREQ=MONTHLY",
            ["2026-12-02", "2027-01-02", "2027-02-02"],
        ),
        (
            "FREQ=MONTHLY",
            "2026-11-30",
            "2027-01-30",
            "2027-01-31",
            "FREQ=MONTHLY",
            ["2026-12-31", "2027-01-31", "2027-03-31"],
        ),
        // Two days of every other month stay in step.
        (
            "FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=1,15",
            "2026-11-01",
            "2026-11-01",
            "2026-10-31",
            "FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=-1,15",
            ["2026-10-15", "2026-10-31", "2026-12-15"],
        ),
        // The second Tuesday, however it is written.
        (
            "FREQ=MONTHLY;BYDAY=2TU",
            "2026-11-10",
            "2026-11-10",
            "2026-11-11",
            "FREQ=MONTHLY;BYDAY=2WE",
            ["2026-11-11", "2026-12-09", "2027-01-13"],
        ),
        (
            "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2",
            "2026-11-10",
            "2026-11-10",
            "2026-11-11",
            "FREQ=MONTHLY;BYDAY=2WE",
            ["2026-11-11", "2026-12-09", "2027-01-13"],
        ),
        (
            "FREQ=YEARLY;BYMONTH=11;BYDAY=TH;BYSETPOS=4",
            "2026-11-26",
            "2026-11-26",
            "2026-11-27",
            "FREQ=YEARLY;BYMONTH=11;BYDAY=4FR",
            ["2026-11-27", "2027-11-26", "2028-11-24"],
        ),
        // Summer Thursdays are summer Fridays; the third Sunday stays when
        // the first one moves.
        (
            "FREQ=YEARLY;BYMONTH=6,7,8;BYDAY=TH",
            "2027-06-03",
            "2027-06-17",
            "2027-06-18",
            "FREQ=YEARLY;BYMONTH=6,7,8;BYDAY=FR",
            ["2027-06-04", "2027-06-11", "2027-06-18"],
        ),
        (
            "FREQ=MONTHLY;BYDAY=1SU,3SU",
            "2026-11-01",
            "2026-12-06",
            "2026-12-05",
            "FREQ=MONTHLY;BYDAY=1SA,3SU",
            ["2026-11-07", "2026-11-15", "2026-12-05"],
        ),
    ] {
        let (got, first) = dragged(rule, start, from, to);
        assert_eq!(got, now, "{rule}");
        assert_eq!(first, days, "{rule}");
    }
}

#[test]
fn every_month_of_a_quarterly_series_says_where_it_went() {
    let rule = Rule::parse("FREQ=YEARLY;BYMONTH=1,4,7,10;BYMONTHDAY=1").unwrap();
    let moved = rule.moved(date("2027-01-01"), date("2027-01-01"), date("2026-12-31"));
    for (old, new) in [
        ("2027-04-01", "2027-03-31"),
        ("2027-07-01", "2027-06-30"),
        ("2027-10-01", "2027-09-30"),
    ] {
        assert_eq!(moved.date(date(old)), Some(date(new)), "{old}");
    }
    let rule = Rule::parse("FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=15,30").unwrap();
    let moved = rule.moved(date("2026-11-15"), date("2026-11-30"), date("2026-12-01"));
    assert!(moved.rule.falls_on(moved.start, date("2026-12-01")), "from {}", moved.start);
    assert_eq!(moved.date(date("2027-01-15")), Some(date("2027-02-15")));
    assert_eq!(moved.date(date("2027-01-30")), Some(date("2027-02-01")));
    // February has no 29th in 2027: that one goes nowhere.
    let rule = Rule::parse("FREQ=MONTHLY;BYMONTHDAY=28").unwrap();
    let moved = rule.moved(date("2026-11-28"), date("2026-12-28"), date("2026-12-29"));
    assert_eq!(moved.date(date("2027-02-28")), None);
    assert_eq!(moved.date(date("2027-03-28")), Some(date("2027-03-29")));
}

/// The dates of a series after a drag, without the ones no meeting went to.
fn left(rule: &str, start: &str, from: &str, to: &str) -> Vec<alloc::string::String> {
    let moved = Rule::parse(rule).unwrap().moved(date(start), date(from), date(to));
    let added = moved.added();
    let days = moved.rule.dates(moved.start, moved.start, date("2028-12-31"));
    days.iter().filter(|day| !added.contains(day)).map(ToString::to_string).collect()
}

#[test]
fn a_day_that_passes_another_makes_and_loses_no_meeting() {
    let five = ["2026-11-04", "2026-11-06", "2026-11-07", "2026-11-11", "2026-11-14"];
    assert_eq!(
        left("FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=5", "2026-11-02", "2026-11-09", "2026-11-14"),
        five
    );
    assert_eq!(
        left(
            "FREQ=WEEKLY;BYDAY=MO,WE,FR;UNTIL=20261111",
            "2026-11-02",
            "2026-11-09",
            "2026-11-14"
        ),
        five
    );
    // The Tuesday between is the earlier half's.
    let days = left("FREQ=WEEKLY;BYDAY=TU,TH", "2026-11-12", "2026-11-12", "2026-11-09");
    assert_eq!(days[..3], ["2026-11-09", "2026-11-16", "2026-11-17"]);
}

#[test]
fn a_first_meeting_on_a_day_its_rule_does_not_name_counts() {
    assert_eq!(
        dates("FREQ=WEEKLY;BYDAY=MO;COUNT=3", "2026-11-04", "2026-01-01", "2027-12-31"),
        ["2026-11-04", "2026-11-09", "2026-11-16"]
    );
    let rule = Rule::parse("FREQ=WEEKLY;BYDAY=MO;COUNT=3").unwrap();
    assert_eq!(rule.first_named(date("2026-11-04")), Some(date("2026-11-09")));
    assert_eq!(rule.first_named(date("2026-11-09")), Some(date("2026-11-09")));
    let cut = rule.ending_before(date("2026-11-04"), date("2026-11-09"));
    assert_eq!(
        cut.dates(date("2026-11-04"), date("2026-01-01"), date("2027-12-31")),
        [date("2026-11-04")]
    );
    // Dragging a Monday leaves it where it is.
    assert_eq!(
        left("FREQ=WEEKLY;BYDAY=MO;COUNT=3", "2026-11-04", "2026-11-09", "2026-11-10"),
        ["2026-11-04", "2026-11-10", "2026-11-17"]
    );
    // Dragged itself, it goes alone.
    assert_eq!(
        left("FREQ=WEEKLY;BYDAY=MO;COUNT=3", "2026-11-04", "2026-11-04", "2026-11-05"),
        ["2026-11-05", "2026-11-09", "2026-11-16"]
    );
}

#[test]
fn a_rule_at_the_ends_of_the_calendar_is_read_and_written() {
    // What a program with no word for "forever" writes, further east.
    let start = FixedZones.at_local(&Zone::fixed(Offset(3600)), wall("2026-12-01 09:00")).unwrap();
    let when = When::timed(start.clone(), start.plus(Duration::hours(1))).unwrap();
    let rule = Rule::parse("FREQ=WEEKLY;UNTIL=99991231T235959Z").unwrap();
    assert_eq!(rule.read_for(&when, &FixedZones).until, Some(Until::Day(date("9999-12-31"))));
    // An evening in New York on the last day is past it in UTC.
    let start = new_york().at_local(&ny(), wall("2026-12-01 19:00")).unwrap();
    let when = When::timed(start.clone(), start.plus(Duration::hours(1))).unwrap();
    let rule = Rule::parse("FREQ=WEEKLY;UNTIL=99991231").unwrap();
    assert_eq!(rule.written_for(&when, &new_york()).to_string(), "FREQ=WEEKLY;UNTIL=99991231");
    assert_eq!(
        Rule::parse("FREQ=DAILY")
            .unwrap()
            .dates(date("9999-12-30"), date("9999-12-01"), date("9999-12-31")),
        [date("9999-12-30"), date("9999-12-31")]
    );
    assert_eq!(
        Rule::parse("FREQ=DAILY")
            .unwrap()
            .next_after(date("9999-12-30"), date("9999-12-31")),
        None
    );
    // Cut where it had ended already, it ends where it did.
    let ended = Rule::parse("FREQ=DAILY;UNTIL=20261110").unwrap();
    assert_eq!(ended.ending_before(date("2026-11-01"), date("2026-12-01")), ended);
}

#[test]
fn a_windows_zone_name_stands_for_an_iana_one() {
    assert_eq!(crate::iana_name("W. Europe Standard Time"), Some("Europe/Berlin"));
    assert_eq!(crate::iana_name("Eastern Standard Time"), Some("America/New_York"));
    assert_eq!(crate::iana_name("Europe/Berlin"), None);
    assert!(
        crate::windows::NAMES.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "sorted, to be searched"
    );
}

#[test]
fn text_that_only_looks_like_a_date_is_refused() {
    // The tenth byte is inside a letter: refused, never a panic.
    for text in ["2026-12-1é", "2026-12-é1", "abcd-ef-gh", "é026-12-11"] {
        assert!(text.parse::<Date>().is_err(), "{text}");
    }
}
