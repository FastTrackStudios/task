use super::*;
use crate::words::{day as read_day, moment};

#[test]
fn a_day_is_read_as_a_date_or_as_the_words_quick_add_reads() {
    let friday = day("2026-12-11");
    for (words, date) in [
        ("2026-12-24", "2026-12-24"),
        ("20261224", "2026-12-24"),
        ("today", "2026-12-11"),
        ("Tomorrow", "2026-12-12"),
        ("friday", "2026-12-18"),
        ("next monday", "2026-12-14"),
        ("yesterday", "2026-12-10"),
        ("last monday", "2026-12-07"),
        ("last friday", "2026-12-04"),
    ] {
        assert_eq!(read_day(words, friday), Ok(day(date)), "{words}");
    }
}

#[test]
fn what_is_not_only_a_day_is_refused_and_not_half_read() {
    let friday = day("2026-12-11");
    for words in [
        "",
        "soon",
        "2026-13-40",
        "Call Sam tomorrow",
        "every monday",
        "tomorrow !high",
        "2026-12-1é",
    ] {
        assert!(matches!(read_day(words, friday), Err(Failure::Input(_))), "{words:?}");
    }
}

#[test]
fn a_time_is_a_clock_where_the_person_is_unless_it_says_its_zone() {
    let env = Env {
        zone: Zone::fixed("+02:00".parse().expect("an offset")),
        ..env()
    };
    let meant = day("2026-12-14");
    for (words, at) in [
        ("19:30", "2026-12-14T17:30:00Z"),
        ("9:30", "2026-12-14T07:30:00Z"),
        ("tomorrow 19:30", "2026-12-12T17:30:00Z"),
        ("2026-12-20 19:30", "2026-12-20T17:30:00Z"),
        ("2026-12-20T19:30", "2026-12-20T17:30:00Z"),
        ("2026-12-20T19:30:00Z", "2026-12-20T19:30:00Z"),
        ("2026-12-20T19:30:00-05:00", "2026-12-21T00:30:00Z"),
    ] {
        assert_eq!(moment(&env, words, meant).map(|at| at.to_string()), Ok(at.to_string()), "{words}");
    }
    for words in ["", "half past", "25:00", "someday 19:30", "2026-12-1é 19:30"] {
        assert!(matches!(moment(&env, words, meant), Err(Failure::Input(_))), "{words:?}");
    }
}
