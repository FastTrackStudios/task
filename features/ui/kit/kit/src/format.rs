//! How a time is written on a screen. Pure functions over `time`'s values,
//! carried over from old Task's inbox (`ago`), planner (`clock`, `dur`) and
//! chrome (`fmt_hms`) with their tests.

use time::{Date, Instant, Weekday, Zone, Zones};

/// "0:04:22", "1:02:03": a running clock.
pub fn fmt_hms(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// "1h 20m", "45m", "2h".
pub fn duration_short(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// The day a late to-do was due, in the fewest words that leave no doubt:
/// "Yesterday", "Friday", "Sunday 20", "Dec 1", "Nov 3, 2025".
pub fn was_due(due: Date, today: Date) -> String {
    match today.days_after(due) {
        ..=1 => "Yesterday".to_string(),
        2..=6 => weekday_long(due.weekday()).to_string(),
        7..=13 => format!("{} {}", weekday_long(due.weekday()), due.day()),
        14..=299 => date_short(due),
        _ => format!("{}, {}", date_short(due), due.year()),
    }
}

fn weekday_long(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// "9 AM", "12:30 PM": a 12-hour clock, from minutes since midnight;
/// midnight at either end of the day is 12 AM.
pub fn clock12(minute_of_day: u16) -> String {
    let (h, m) = ((minute_of_day / 60) % 24, minute_of_day % 60);
    let half = if h < 12 { "AM" } else { "PM" };
    let h12 = match h % 12 {
        0 => 12,
        h => h,
    };
    if m == 0 {
        format!("{h12} {half}")
    } else {
        format!("{h12}:{m:02} {half}")
    }
}

/// "Jan" to "Dec".
pub fn month_short(month: u8) -> &'static str {
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    NAMES[usize::from(month.clamp(1, 12)) - 1]
}

/// "January" to "December".
pub fn month_long(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    NAMES[usize::from(month.clamp(1, 12)) - 1]
}

/// "Mon" to "Sun".
pub fn weekday_short(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

/// "Oct 11".
pub fn date_short(date: Date) -> String {
    format!("{} {}", month_short(date.month()), date.day())
}

/// How long ago, the way a list says it: "now", "5m", "3h", "Yesterday",
/// "4d", then the date.
pub fn age(created: Instant, now: Instant, zone: &Zone, zones: &impl Zones) -> String {
    let minutes = (now.0 - created.0).max(0) / 60;
    match minutes {
        0 => "now".to_string(),
        1..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h", minutes / 60),
        1440..=2879 => "Yesterday".to_string(),
        2880..=10079 => format!("{}d", minutes / 1440),
        _ => zones
            .zoned(zone, created)
            .map_or_else(|| "long ago".to_string(), |at| date_short(at.date())),
    }
}

#[cfg(test)]
mod tests {
    use time::FixedZones;

    use super::*;

    #[test]
    fn the_clock_reads_twelve_hour() {
        assert_eq!(clock12(0), "12 AM");
        assert_eq!(clock12(9 * 60 + 30), "9:30 AM");
        assert_eq!(clock12(12 * 60), "12 PM");
        assert_eq!(clock12(13 * 60 + 5), "1:05 PM");
        assert_eq!(clock12(24 * 60), "12 AM");
    }

    #[test]
    fn durations_read_short() {
        assert_eq!(duration_short(45), "45m");
        assert_eq!(duration_short(120), "2h");
        assert_eq!(duration_short(80), "1h 20m");
    }

    #[test]
    fn a_running_clock_pads_its_minutes_and_never_goes_negative() {
        assert_eq!(fmt_hms(3723), "1:02:03");
        assert_eq!(fmt_hms(45_296), "12:34:56");
        assert_eq!(fmt_hms(-5), "0:00:00");
    }

    #[test]
    fn ages_read_like_a_list() {
        let at = |text: &str| Instant::parse_rfc3339(text).expect("a time");
        let now = at("2026-10-15T12:00:00Z");
        let age = |created: &str| age(at(created), now, &Zone::utc(), &FixedZones);
        assert_eq!(age("2026-10-15T11:55:00Z"), "5m");
        assert_eq!(age("2026-10-15T09:00:00Z"), "3h");
        assert_eq!(age("2026-10-14T10:00:00Z"), "Yesterday");
        assert_eq!(age("2026-10-11T12:00:00Z"), "4d");
        assert_eq!(age("2026-10-01T12:00:00Z"), "Oct 1");
    }

    #[test]
    fn a_day_gone_by_is_named_in_the_fewest_words() {
        let day = |text: &str| text.parse::<Date>().expect("a date");
        assert_eq!(
            ["2026-12-28", "2026-12-25", "2026-12-20", "2026-12-01", "2025-11-03"].map(|due| was_due(day(due), day("2026-12-29"))),
            ["Yesterday", "Friday", "Sunday 20", "Dec 1", "Nov 3, 2025"].map(String::from)
        );
    }
}
