//! How the calendar writes a day, a page of days and a stretch of time.

use kit::format::{clock12, date_short, month_long, month_short, weekday_short};
use time::{Date, Weekday};

use crate::{grid::week_start, item::Moment, plan::View};

/// "M", "T", "W": the day's name where only a letter fits.
pub fn weekday_letter(weekday: Weekday) -> &'static str {
    &weekday_short(weekday)[..1]
}

/// "9 – 10:15 AM", "11:30 AM – 1 PM": a stretch of a day, with one AM or PM
/// when both ends share it. `drag.js` writes the same on what it carries.
pub fn time_range(start: u16, end: u16) -> String {
    let (from, to) = (clock12(start), clock12(end));
    match (from.split_once(' '), to.split_once(' ')) {
        (Some((clock, half)), Some((_, other))) if half == other => format!("{clock} – {to}"),
        _ => format!("{from} – {to}"),
    }
}

/// A phone's title for a page: its month (both, for a week that has two),
/// with the year when it is not this one. The days are named under it.
pub fn phone_title(view: View, anchor: Date, today: Date) -> String {
    match view {
        View::Week if week_start(anchor).month() != week_end(anchor).month() => {
            format!(
                "{} – {}",
                month_short(week_start(anchor).month()),
                month_short(week_end(anchor).month())
            )
        }
        _ if anchor.year() == today.year() => month_long(anchor.month()).to_string(),
        _ => format!("{} {}", month_long(anchor.month()), anchor.year()),
    }
}

fn week_end(day: Date) -> Date {
    let first = week_start(day);
    first.plus_days(6).unwrap_or(first)
}

/// A desk's title for a page, in full: "Tue, Dec 29, 2026",
/// "Dec 28 – Jan 3, 2027", "December 2026".
pub fn range_title(view: View, anchor: Date) -> String {
    match view {
        View::Planner | View::Day => format!("{}, {}, {}", weekday_short(anchor.weekday()), date_short(anchor), anchor.year()),
        View::Week => {
            let first = week_start(anchor);
            let last = first.plus_days(6).unwrap_or(first);
            if first.month() == last.month() {
                format!("{} – {}, {}", date_short(first), last.day(), last.year())
            } else {
                format!("{} – {}, {}", date_short(first), date_short(last), last.year())
            }
        }
        View::Month => format!("{} {}", month_long(anchor.month()), anchor.year()),
    }
}

/// Where something was put: "Fri Dec 11, 2 – 3 PM", or the day alone when it
/// takes all of it.
pub fn placed_words(start: Moment, end: Moment, all_day: bool) -> String {
    let day = format!("{} {}", weekday_short(start.date.weekday()), date_short(start.date));
    if all_day {
        day
    } else {
        format!("{day}, {}", time_range(start.minute, end.minute))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    #[test]
    fn a_stretch_says_am_or_pm_once_when_it_can() {
        assert_eq!(time_range(9 * 60, 10 * 60 + 15), "9 – 10:15 AM");
        assert_eq!(time_range(11 * 60 + 30, 13 * 60), "11:30 AM – 1 PM");
        assert_eq!(time_range(23 * 60, 24 * 60), "11 PM – 12 AM");
    }

    #[test]
    fn a_page_says_what_it_covers() {
        let (today, across) = (day("2026-12-11"), day("2026-12-29"));
        assert_eq!(phone_title(View::Week, across, today), "Dec – Jan");
        assert_eq!(phone_title(View::Week, today, today), "December");
        assert_eq!(phone_title(View::Month, day("2027-01-05"), today), "January 2027");
        assert_eq!(phone_title(View::Day, across, today), "December");
        assert_eq!(range_title(View::Week, across), "Dec 28 – Jan 3, 2027");
        assert_eq!(range_title(View::Week, today), "Dec 7 – 13, 2026");
        assert_eq!(range_title(View::Day, across), "Tue, Dec 29, 2026");
    }

    #[test]
    fn where_something_was_put_is_a_day_and_a_time() {
        let at = Moment::new(day("2026-12-11"), 14 * 60);
        assert_eq!(placed_words(at, at.plus_minutes(90), false), "Fri Dec 11, 2 – 3:30 PM");
        assert_eq!(placed_words(at, at, true), "Fri Dec 11");
        assert_eq!(weekday_letter(at.date.weekday()), "F");
    }
}
