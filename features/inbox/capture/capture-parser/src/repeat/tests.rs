use alloc::{string::ToString, vec::Vec};

use time::{Date, DateTime};
use todo::Anchor;

use crate::{Draft, PieceKind, parse, parse_at};

/// A Friday.
const TODAY: &str = "2026-12-11";

fn day(text: &str) -> Date {
    text.parse().unwrap()
}

fn read(input: &str) -> Draft {
    parse(input, day(TODAY))
}

/// Each case: the input, the title left, the rule, and the first day.
fn check(anchor: Anchor, cases: &[(&str, &str, &str, &str)]) {
    for (input, title, rule, first) in cases {
        let draft = read(input);
        assert_eq!(draft.title, *title, "{input}");
        assert_eq!(draft.due, Some(day(first)), "{input}");
        let phrase = draft.repeat.unwrap();
        assert_eq!(phrase.rule, *rule, "{input}");
        assert_eq!(phrase.anchor, anchor, "{input}");
        assert_eq!(phrase.first, day(first), "{input}");
        assert!(
            todo::Repeat::new(&phrase.rule, phrase.anchor).is_ok(),
            "{input}: a rule a to-do can keep"
        );
    }
}

#[test]
fn a_day_of_the_month_repeats_on_it() {
    check(
        Anchor::Scheduled,
        &[
            (
                "pay rent every month on the 1st",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=1",
                "2027-01-01",
            ),
            (
                "pay rent monthly on the 15th",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=15",
                "2026-12-15",
            ),
            (
                "pay rent every 1st of the month",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=1",
                "2027-01-01",
            ),
            (
                "pay rent on the 1st of every month",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=1",
                "2027-01-01",
            ),
            (
                "on the 11th of every month pay rent",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=11",
                "2026-12-11",
            ),
            (
                "pay rent every month on the last day",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=-1",
                "2026-12-31",
            ),
            (
                "pay rent on the last day of every month",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=-1",
                "2026-12-31",
            ),
            // The first is the next one there is; the interval counts from it.
            (
                "pay tax every 3 months on the 1st",
                "pay tax",
                "FREQ=MONTHLY;BYMONTHDAY=1;INTERVAL=3",
                "2027-01-01",
            ),
        ],
    );
    let on_the_day = parse("pay rent every month on the 1st", day("2027-01-01"));
    assert_eq!(on_the_day.due, Some(day("2027-01-01")), "today is the 1st");
}

#[test]
fn a_day_some_months_lack_falls_on_their_last() {
    check(
        Anchor::Scheduled,
        &[
            (
                "pay rent every month on the 28th",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=28",
                "2026-12-28",
            ),
            (
                "pay rent every month on the 29th",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=28,29;BYSETPOS=-1",
                "2026-12-29",
            ),
            (
                "pay rent every month on the 30th",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=28,29,30;BYSETPOS=-1",
                "2026-12-30",
            ),
            (
                "pay rent every month on the 31st",
                "pay rent",
                "FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1",
                "2026-12-31",
            ),
        ],
    );
    for nth in ["29th", "30th", "31st"] {
        let input = ["pay rent every month on the ", nth].concat();
        assert_eq!(parse(&input, day("2027-02-10")).due, Some(day("2027-02-28")), "{nth}");
    }
    assert_eq!(
        parse("pay rent monthly on the 30th", day("2027-04-10")).due,
        Some(day("2027-04-30"))
    );
}

#[test]
fn a_weekday_of_the_month_repeats_on_it() {
    check(
        Anchor::Scheduled,
        &[
            (
                "band meeting every first monday",
                "band meeting",
                "FREQ=MONTHLY;BYDAY=1MO",
                "2027-01-04",
            ),
            (
                "band meeting every first monday of the month",
                "band meeting",
                "FREQ=MONTHLY;BYDAY=1MO",
                "2027-01-04",
            ),
            (
                "band meeting every last friday of the month",
                "band meeting",
                "FREQ=MONTHLY;BYDAY=-1FR",
                "2026-12-25",
            ),
            (
                "band meeting monthly on the 2nd friday",
                "band meeting",
                "FREQ=MONTHLY;BYDAY=2FR",
                "2026-12-11",
            ),
            (
                "band meeting on the third sunday of every month",
                "band meeting",
                "FREQ=MONTHLY;BYDAY=3SU",
                "2026-12-20",
            ),
        ],
    );
}

#[test]
fn days_of_the_week_repeat_on_all_of_them() {
    check(
        Anchor::Scheduled,
        &[
            ("run every monday and thursday", "run", "FREQ=WEEKLY;BYDAY=MO,TH", "2026-12-14"),
            ("run every thursday and monday", "run", "FREQ=WEEKLY;BYDAY=MO,TH", "2026-12-14"),
            ("run every mon, wed and fri", "run", "FREQ=WEEKLY;BYDAY=MO,WE,FR", "2026-12-11"),
            (
                "run every mon, wed, and fri at the gym",
                "run at the gym",
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
                "2026-12-11",
            ),
            ("run every weekend", "run", "FREQ=WEEKLY;BYDAY=SA,SU", "2026-12-12"),
            ("run weekly on tuesday", "run", "FREQ=WEEKLY;BYDAY=TU", "2026-12-15"),
            ("run every 2 weeks on sat", "run", "FREQ=WEEKLY;BYDAY=SA;INTERVAL=2", "2026-12-12"),
            // One weekday is never today, as `friday` alone is not.
            ("run every friday", "run", "FREQ=WEEKLY;BYDAY=FR", "2026-12-18"),
            ("run every monday and rest", "run and rest", "FREQ=WEEKLY;BYDAY=MO", "2026-12-14"),
            (
                "run every monday, then rest",
                "run, then rest",
                "FREQ=WEEKLY;BYDAY=MO",
                "2026-12-14",
            ),
        ],
    );
}

#[test]
fn a_day_of_the_year_repeats_on_it() {
    check(
        Anchor::Scheduled,
        &[
            (
                "wrap gifts every year on december 24",
                "wrap gifts",
                "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24",
                "2026-12-24",
            ),
            (
                "wrap gifts every december 24th",
                "wrap gifts",
                "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24",
                "2026-12-24",
            ),
            (
                "wrap gifts every 24 Dec",
                "wrap gifts",
                "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24",
                "2026-12-24",
            ),
            (
                "call mum yearly on the 5th of may",
                "call mum",
                "FREQ=YEARLY;BYMONTH=5;BYMONTHDAY=5",
                "2027-05-05",
            ),
            (
                "call mum every december 31st",
                "call mum",
                "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=31",
                "2026-12-31",
            ),
            (
                "call Leap every february 29",
                "call Leap",
                "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=28,29;BYSETPOS=-1",
                "2027-02-28",
            ),
        ],
    );
}

#[test]
fn a_unit_with_no_day_counts_from_when_it_was_done() {
    check(
        Anchor::Completion,
        &[
            ("water it every day", "water it", "FREQ=DAILY", TODAY),
            ("water it every 2 weeks.", "water it", "FREQ=WEEKLY;INTERVAL=2", TODAY),
            // The day of a month needs its ending or its name to be one.
            ("water it monthly on 15 plants", "water it on 15 plants", "FREQ=MONTHLY", TODAY),
        ],
    );
}

#[test]
fn until_ends_a_repeat() {
    check(
        Anchor::Completion,
        &[
            ("water it every day until friday", "water it", "FREQ=DAILY;UNTIL=20261218", TODAY),
            (
                "water it every day until next monday",
                "water it",
                "FREQ=DAILY;UNTIL=20261214",
                TODAY,
            ),
            ("daily water it until 2026-12-24", "water it", "FREQ=DAILY;UNTIL=20261224", TODAY),
        ],
    );
    let timed = read("water it every day at 9am until friday");
    assert_eq!(timed.repeat.unwrap().rule, "FREQ=DAILY;UNTIL=20261218");
    assert_eq!((timed.title.as_str(), timed.due), ("water it", Some(day(TODAY))));
    let backwards = read("run every monday until sunday");
    assert_eq!(backwards.repeat.unwrap().rule, "FREQ=WEEKLY;BYDAY=MO", "no monday comes before it");
    assert!(read("rest until friday").repeat.is_none());
}

#[test]
fn a_time_goes_with_every_kind_of_repeat() {
    let now = DateTime::new(day(TODAY), "10:00".parse().unwrap());
    for (input, title, expected) in [
        ("rent every month on the 1st at 9am", "rent", "2027-01-01T09:00"),
        ("rent every month on the 11th at 9am", "rent", "2027-01-11T09:00"),
        ("rent every month on the 11th at 11am", "rent", "2026-12-11T11:00"),
        ("run every mon, wed and fri at 9am", "run", "2026-12-14T09:00"),
        ("run every weekend, 8:30", "run", "2026-12-12T08:30"),
        ("jam every last friday of the month 8-11pm", "jam", "2026-12-25T20:00"),
    ] {
        let draft = parse_at(input, now);
        assert_eq!(draft.title, title, "{input}");
        let start = DateTime::new(draft.due.unwrap(), draft.at.unwrap());
        assert_eq!(start.to_string(), expected, "{input}");
        assert_eq!(draft.repeat.map(|phrase| phrase.first), draft.due, "{input}");
    }
}

#[test]
fn a_repeat_is_one_piece() {
    for (input, phrase) in [
        ("rent every month on the 1st, 9am", "every month on the 1st"),
        ("rent on the last day of every month", "on the last day of every month"),
        ("run every mon, wed and fri.", "every mon, wed and fri"),
        ("jam Every First Monday Of The Month", "Every First Monday Of The Month"),
    ] {
        let piece = read(input).pieces[0];
        assert_eq!((piece.kind, &input[piece.from..piece.to]), (PieceKind::Repeat, phrase));
    }
    let ended = read("water it daily until friday").pieces;
    assert_eq!(ended.iter().map(|piece| piece.kind).collect::<Vec<_>>(), [PieceKind::Repeat; 2]);
}

#[test]
fn an_ordinal_that_counts_something_else_stays_words() {
    for input in [
        "listen to every 3rd take",
        "every second week",
        "every last detail",
        "every 1st",
        "every december",
        "every april 31",
        "every 32nd of the month",
        "on the 1st of the album",
        "the last of the month",
    ] {
        let draft = read(input);
        assert_eq!(draft.title, input);
        assert!(draft.repeat.is_none() && draft.due.is_none(), "{input}");
    }
    // No repeat, and still a day.
    let draft = read("every 0 months on the 1st");
    assert_eq!((draft.repeat, draft.title.as_str()), (None, "every 0 months"));
}

#[test]
fn a_list_of_days_is_read_to_its_end() {
    check(
        Anchor::Scheduled,
        &[
            ("gym every mon wed fri", "gym", "FREQ=WEEKLY;BYDAY=MO,WE,FR", "2026-12-11"),
            ("run every tue & thu", "run", "FREQ=WEEKLY;BYDAY=TU,TH", "2026-12-15"),
            ("run every tue/thu", "run", "FREQ=WEEKLY;BYDAY=TU,TH", "2026-12-15"),
            ("Standup each monday", "Standup", "FREQ=WEEKLY;BYDAY=MO", "2026-12-14"),
            ("Review weekly on mondays", "Review", "FREQ=WEEKLY;BYDAY=MO", "2026-12-14"),
            (
                "standup every monday to friday",
                "standup",
                "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
                "2026-12-11",
            ),
            ("gig every fri-sun", "gig", "FREQ=WEEKLY;BYDAY=FR,SA,SU", "2026-12-11"),
            (
                "Pay staff every month on the 1st and 15th",
                "Pay staff",
                "FREQ=MONTHLY;BYMONTHDAY=1,15",
                "2026-12-15",
            ),
            (
                "Pay staff every month on the 15th and last day",
                "Pay staff",
                "FREQ=MONTHLY;BYMONTHDAY=15,-1",
                "2026-12-15",
            ),
            (
                "Pay staff every month on the 15th and 30th",
                "Pay staff",
                "FREQ=MONTHLY;BYMONTHDAY=15,28,29,30;BYSETPOS=1,-1",
                "2026-12-15",
            ),
            (
                "jam every first and third friday",
                "jam",
                "FREQ=MONTHLY;BYDAY=1FR,3FR",
                "2026-12-18",
            ),
        ],
    );
    let last = read("Pay staff every month on the 15th and 30th").repeat.unwrap();
    let rule = time::Rule::parse(&last.rule).unwrap();
    let next = |from: &str| rule.next_after(day("2026-12-15"), day(from)).unwrap().to_string();
    assert_eq!(
        (next("2027-02-01"), next("2027-02-15")),
        ("2027-02-15".to_string(), "2027-02-28".to_string())
    );
}

#[test]
fn a_part_of_every_day_repeats_daily() {
    check(
        Anchor::Completion,
        &[
            ("stretch every morning", "stretch", "FREQ=DAILY", TODAY),
            ("read each night", "read", "FREQ=DAILY", TODAY),
        ],
    );
    assert_eq!(read("stretch every morning").at.unwrap().to_string(), "09:00");
}
