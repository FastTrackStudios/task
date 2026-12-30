//! What the timer's gestures mean, as plain functions: the clock typed into
//! the log-past form, which days a report covers, how entries group by day,
//! and the action each button sends. No screen here, so every rule is a test.

use time::{Date, DateTime, Duration, Instant, Interval, TimeOfDay, Zone, Zones};
use timer::{Entry, EntryId, For, TimerAction, TimerLog};

/// What a report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Span {
    #[default]
    Today,
    /// The seven days ending today.
    Week,
    /// The thirty days ending today.
    Month,
}

impl Span {
    pub const ALL: [Span; 3] = [Span::Today, Span::Week, Span::Month];

    pub fn label(self) -> &'static str {
        match self {
            Span::Today => "Today",
            Span::Week => "7 days",
            Span::Month => "30 days",
        }
    }

    fn days(self) -> i64 {
        match self {
            Span::Today => 1,
            Span::Week => 7,
            Span::Month => 30,
        }
    }
}

fn midnight(day: Date, zone: &Zone, zones: &impl Zones) -> Instant {
    zones
        .at_local(zone, DateTime::new(day, TimeOfDay::MIDNIGHT))
        .map_or_else(|| Instant(day.days_since_epoch() * 86_400), |at| at.instant)
}

/// The window a span covers on `today`, from the start of its first day to
/// the end of today.
pub fn window_of(span: Span, today: Date, zone: &Zone, zones: &impl Zones) -> Interval {
    let first = today.plus_days(1 - span.days()).unwrap_or(today);
    let after = today.plus_days(1).unwrap_or(today);
    Interval {
        start: midnight(first, zone, zones),
        end: midnight(after, zone, zones),
    }
}

/// `9`, `9:30`, `930`, `9:30pm`, `17:05` as a time of day.
pub fn parse_clock(text: &str) -> Option<TimeOfDay> {
    let text = text.trim().to_ascii_lowercase();
    let (digits, meridiem) = match text.strip_suffix("pm") {
        Some(rest) => (rest.trim(), Some(true)),
        None => match text.strip_suffix("am") {
            Some(rest) => (rest.trim(), Some(false)),
            None => (text.as_str(), None),
        },
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?),
        None if digits.len() > 2 => {
            let split = digits.len() - 2;
            (digits[..split].parse::<u8>().ok()?, digits[split..].parse::<u8>().ok()?)
        }
        None => (digits.parse::<u8>().ok()?, 0),
    };
    let hour = match meridiem {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => hour,
    };
    TimeOfDay::new(hour, minute, 0)
}

/// Why a typed range was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NoStart,
    NoEnd,
    Backwards,
}

impl Refused {
    pub fn words(self) -> &'static str {
        match self {
            Refused::NoStart => "Start needs a time like 9:00",
            Refused::NoEnd => "End needs a time like 10:30",
            Refused::Backwards => "The end is before the start",
        }
    }
}

/// The past entry typed as two clocks on `day`: an end earlier than the
/// start is refused (an entry across midnight is two entries).
pub fn past_range(day: Date, start: &str, end: &str, zone: &Zone, zones: &impl Zones) -> Result<(Instant, Instant), Refused> {
    let start = parse_clock(start).ok_or(Refused::NoStart)?;
    let end = parse_clock(end).ok_or(Refused::NoEnd)?;
    let at = |time: TimeOfDay| zones.at_local(zone, DateTime::new(day, time)).map(|zoned| zoned.instant);
    let (start, end) = (at(start).ok_or(Refused::NoStart)?, at(end).ok_or(Refused::NoEnd)?);
    if end <= start {
        return Err(Refused::Backwards);
    }
    Ok((start, end))
}

/// What the Start button sends: it switches, so starting while one runs
/// stops that one at the same moment.
pub fn start(id: String, at: Instant, description: &str, on: For) -> TimerAction {
    TimerAction::Switch {
        id: EntryId(id),
        at,
        description: description.trim().to_string(),
        on,
    }
}

/// What the Log button sends.
pub fn log_past(id: String, range: (Instant, Instant), description: &str, on: For) -> TimerAction {
    TimerAction::Log {
        id: EntryId(id),
        start: range.0,
        end: range.1,
        description: description.trim().to_string(),
        on,
    }
}

/// Entries whose start falls on each local day, newest day first and the
/// newest entry first within it.
pub fn by_day<'a>(log: &'a TimerLog, window: Interval, zone: &Zone, zones: &impl Zones) -> Vec<(Date, Vec<&'a Entry>)> {
    let mut days: Vec<(Date, Vec<&Entry>)> = Vec::new();
    let mut entries: Vec<&Entry> = log.iter().filter(|entry| window.contains(entry.start)).collect();
    entries.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| a.id.cmp(&b.id)));
    for entry in entries {
        let Some(day) = zones.zoned(zone, entry.start).map(|zoned| zoned.date()) else {
            continue;
        };
        match days.last_mut() {
            Some((last, bucket)) if *last == day => bucket.push(entry),
            _ => days.push((day, vec![entry])),
        }
    }
    days
}

/// "1h 05m" for the report; the kit's short form for a span of seconds.
pub fn hours(duration: Duration) -> String {
    kit::format::duration_short(u32::try_from(duration.as_seconds().max(0) / 60).unwrap_or(u32::MAX))
}

/// The clock on a running entry: seconds since it started, never negative.
pub fn elapsed(start: Instant, now: Instant) -> i64 {
    (now.0 - start.0).max(0)
}

#[cfg(test)]
mod tests {
    use time::FixedZones;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn entry(id: &str, start: i64, end: Option<i64>) -> Entry {
        Entry {
            id: EntryId(id.into()),
            start: Instant(start),
            end: end.map(Instant),
            description: String::new(),
            on: For::None,
            clocked: None,
            project: None,
        }
    }

    #[test]
    fn a_typed_clock_reads_every_way_a_person_writes_it() {
        let hm = |text: &str| parse_clock(text).map(|time| (time.hour(), time.minute()));
        assert_eq!(hm("9"), Some((9, 0)));
        assert_eq!(hm("9:30"), Some((9, 30)));
        assert_eq!(hm("930"), Some((9, 30)));
        assert_eq!(hm("9:30pm"), Some((21, 30)));
        assert_eq!(hm("12am"), Some((0, 0)));
        assert_eq!(hm("12pm"), Some((12, 0)));
        assert_eq!(hm("17:05"), Some((17, 5)));
        assert_eq!(hm("25:00"), None);
        assert_eq!(hm("13pm"), None);
        assert_eq!(hm("soon"), None);
    }

    #[test]
    fn a_past_entry_must_end_after_it_starts() {
        let (zone, zones) = (Zone::utc(), FixedZones);
        let range = past_range(day("2026-12-11"), "9:00", "10:30", &zone, &zones).expect("a range");
        assert_eq!(range.1.0 - range.0.0, 90 * 60);
        assert_eq!(past_range(day("2026-12-11"), "10", "9", &zone, &zones), Err(Refused::Backwards));
        assert_eq!(past_range(day("2026-12-11"), "x", "9", &zone, &zones), Err(Refused::NoStart));
        assert_eq!(past_range(day("2026-12-11"), "9", "", &zone, &zones), Err(Refused::NoEnd));
    }

    #[test]
    fn a_week_is_seven_days_ending_today() {
        let (zone, zones) = (Zone::utc(), FixedZones);
        let week = window_of(Span::Week, day("2026-12-11"), &zone, &zones);
        assert_eq!(week.end.0 - week.start.0, 7 * 86_400);
        let today = window_of(Span::Today, day("2026-12-11"), &zone, &zones);
        assert_eq!(today.end, week.end);
        assert_eq!(today.end.0 - today.start.0, 86_400);
    }

    #[test]
    fn start_switches_so_one_clock_runs_at_a_time() {
        let action = start("e1".into(), Instant(5), "  mix  ", For::Todo("t".into()));
        assert!(matches!(action, TimerAction::Switch { description, .. } if description == "mix"));
    }

    #[test]
    fn entries_group_by_local_day_newest_first() {
        let (zone, zones) = (Zone::utc(), FixedZones);
        let base = day("2026-12-10").days_since_epoch() * 86_400;
        let log = TimerLog::from_entries([
            entry("a", base + 3_600, Some(base + 7_200)),
            entry("b", base + 86_400 + 60, Some(base + 86_400 + 600)),
            entry("c", base + 86_400 + 900, None),
        ]);
        let window = Interval {
            start: Instant(base),
            end: Instant(base + 3 * 86_400),
        };
        let days = by_day(&log, window, &zone, &zones);
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].0, day("2026-12-11"));
        assert_eq!(days[0].1.iter().map(|entry| entry.id.0.as_str()).collect::<Vec<_>>(), ["c", "b"]);
        assert_eq!(elapsed(Instant(10), Instant(4)), 0);
    }
}
