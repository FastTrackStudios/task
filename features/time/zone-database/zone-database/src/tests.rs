use time::{Date, DateTime, Instant, Offset, Resolution, TimeOfDay, Zone, Zones};

use super::{LOCAL, PersonZones, ZoneDatabase, computer::named_by, computer_zone};

fn instant(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn zone(name: &str) -> Zone {
    Zone::new(name)
}

#[test]
fn london_is_an_hour_ahead_in_summer_only() {
    let london = zone("Europe/London");
    assert_eq!(ZoneDatabase.offset_at(&london, instant("2026-01-15T12:00:00Z")), Some(Offset(0)));
    assert_eq!(ZoneDatabase.offset_at(&london, instant("2026-07-15T12:00:00Z")), Some(Offset(3600)));
}

#[test]
fn the_change_of_clocks_is_where_the_database_puts_it() {
    let new_york = zone("America/New_York");
    // 2026-03-08T07:00:00Z is 02:00 EST: the clocks went forward.
    assert_eq!(
        ZoneDatabase.offset_at(&new_york, instant("2026-03-08T06:59:59Z")),
        Some(Offset(-5 * 3600))
    );
    assert_eq!(
        ZoneDatabase.offset_at(&new_york, instant("2026-03-08T07:00:00Z")),
        Some(Offset(-4 * 3600))
    );
}

#[test]
fn fixed_zones_need_no_database_and_a_made_up_name_is_unknown() {
    assert_eq!(
        ZoneDatabase.offset_at(&Zone::utc(), instant("2026-07-15T12:00:00Z")),
        Some(Offset(0))
    );
    assert_eq!(
        ZoneDatabase.offset_at(&Zone::fixed(Offset::hours_minutes(5, 30)), instant("2026-07-15T12:00:00Z")),
        Some(Offset(19_800))
    );
    assert_eq!(ZoneDatabase.offset_at(&zone("Mars/Olympus"), instant("2026-07-15T12:00:00Z")), None);
    assert!(ZoneDatabase.knows(&zone("Asia/Kolkata")));
    assert!(ZoneDatabase.knows(&Zone::utc()));
    assert!(!ZoneDatabase.knows(&zone("Mars/Olympus")));
}

#[test]
fn a_wall_clock_in_the_gap_and_in_the_repeat_is_resolved_the_way_the_trait_says() {
    let london = zone("Europe/London");
    let day = |text: &str| -> Date { text.parse().expect("a date") };
    let at = |date: &str, hour: u8, minute: u8| DateTime::new(day(date), TimeOfDay::new(hour, minute, 0).expect("a time"));
    // 01:30 on 2026-03-29 never happened (01:00 became 02:00).
    assert!(matches!(
        ZoneDatabase.resolve(&london, at("2026-03-29", 1, 30)),
        Some(Resolution::Skipped(_))
    ));
    // 01:30 on 2026-10-25 happened twice.
    assert!(matches!(
        ZoneDatabase.resolve(&london, at("2026-10-25", 1, 30)),
        Some(Resolution::Twice { .. })
    ));
    assert!(matches!(
        ZoneDatabase.resolve(&london, at("2026-06-01", 9, 0)),
        Some(Resolution::Single(_))
    ));
}

#[test]
fn outlooks_zone_names_are_the_databases_own() {
    let outlook = zone("W. Europe Standard Time");
    assert_eq!(
        ZoneDatabase.offset_at(&outlook, instant("2026-01-15T12:00:00Z")),
        Some(Offset(3600))
    );
    assert_eq!(
        ZoneDatabase.offset_at(&outlook, instant("2026-07-15T12:00:00Z")),
        Some(Offset(7200))
    );
    for name in time::windows_zones() {
        assert!(ZoneDatabase.knows(&zone(name)), "{name}");
    }
}

#[test]
fn local_is_the_zone_the_person_is_in_and_is_answered_by_its_real_name() {
    let zones = PersonZones::new(Some(zone("America/New_York")));
    let (winter, summer) = (instant("2026-01-15T12:00:00Z"), instant("2026-07-15T12:00:00Z"));
    assert_eq!(zones.offset_at(&zone(LOCAL), winter), Some(Offset(-5 * 3600)));
    assert_eq!(zones.offset_at(&zone(LOCAL), summer), Some(Offset(-4 * 3600)));

    let read = zones.zoned(&zone(LOCAL), summer).expect("a moment there");
    assert_eq!((read.zone.name(), read.instant), ("America/New_York", summer));
    let seven = DateTime::new(
        "2026-07-14".parse().expect("a date"),
        TimeOfDay::new(19, 0, 0).expect("a time of day"),
    );
    let written = zones.at_local(&zone(LOCAL), seven).expect("a moment there");
    assert_eq!(
        (written.zone.name(), written.instant),
        ("America/New_York", instant("2026-07-14T23:00:00Z"))
    );

    // Every other zone is the database's.
    assert_eq!(
        zones.zoned(&zone("Europe/London"), summer),
        ZoneDatabase.zoned(&zone("Europe/London"), summer)
    );
    assert_eq!(zones.offset_at(&zone("Mars/Olympus"), summer), None);
}

#[test]
fn local_means_nothing_when_nobody_knows_where_the_person_is() {
    let at = instant("2026-07-15T12:00:00Z");
    for home in [None, Some(zone("Mars/Olympus")), Some(zone("Etc/Unknown")), Some(zone(LOCAL))] {
        let zones = PersonZones::new(home);
        assert_eq!(zones.home(), None);
        assert_eq!(zones.zoned(&zone(LOCAL), at), None);
        assert!(zones.zoned(&zone("Europe/London"), at).is_some());
    }
}

#[test]
fn the_computers_own_zone_is_read_by_name() {
    assert_eq!(named_by("America/New_York").as_deref(), Some("America/New_York"));
    assert_eq!(named_by(":Europe/London").as_deref(), Some("Europe/London"));
    assert_eq!(named_by(":/etc/localtime"), None, "a file is not a name");
    assert_eq!(named_by(""), None);
    // Whatever this computer says, it is a name or nothing.
    assert!(computer_zone().is_none_or(|name| !name.is_empty()));
}
