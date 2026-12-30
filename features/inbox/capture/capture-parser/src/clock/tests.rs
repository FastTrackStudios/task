use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use time::{DateTime, Duration, Instant, Offset, Rules, Zone, ZoneTable};

use crate::{Draft, Piece, PieceKind, parse, parse_at};

fn wall(text: &str) -> DateTime {
    let (day, clock) = text.split_once(' ').unwrap();
    DateTime::new(day.parse().unwrap(), clock.parse().unwrap())
}

/// Friday, ten in the morning.
fn now() -> DateTime {
    wall("2026-12-11 10:00")
}

fn read(input: &str) -> Draft {
    parse_at(input, now())
}

/// The day, the time and the length in one line, `-` for what was not said.
fn when(draft: &Draft) -> String {
    let day = draft.due.map_or_else(|| "-".to_string(), |day| day.to_string());
    let at = draft.at.map_or_else(|| "-".to_string(), |at| at.to_string());
    let length = draft.length.map_or_else(|| "-".to_string(), |length| length.to_string());
    format!("{day} {at} {length}")
}

/// Each case: the input, the title left, and [`when`].
fn check(cases: &[(&str, &str, &str)]) {
    for (input, title, expected) in cases {
        let draft = read(input);
        assert_eq!(draft.title, *title, "{input}");
        assert_eq!(when(&draft), *expected, "{input}");
    }
}

/// The words are the title, whole, and say nothing of when.
fn check_stays_words(cases: &[&str]) {
    for input in cases {
        let draft = read(input);
        assert_eq!(draft.title, *input);
        assert_eq!(when(&draft), "- - -", "{input}");
        assert!(draft.pieces.is_empty(), "{input}");
        assert!(!draft.is_more_than_words(), "{input}");
    }
}

// ── one time ────────────────────────────────────────────────────────────

#[test]
fn a_clock_time_is_read_however_it_is_typed() {
    check(&[
        ("call the drummer tomorrow 3pm", "call the drummer", "2026-12-12 15:00 -"),
        ("call tomorrow 3 pm", "call", "2026-12-12 15:00 -"),
        ("call tomorrow 3:30pm", "call", "2026-12-12 15:30 -"),
        ("call tomorrow 3.30pm", "call", "2026-12-12 15:30 -"),
        ("call tomorrow 3p.m.", "call", "2026-12-12 15:00 -"),
        ("call tomorrow 3 p.m. sharp", "call sharp", "2026-12-12 15:00 -"),
        ("call tomorrow 12am", "call", "2026-12-12 00:00 -"),
        ("call tomorrow 12pm", "call", "2026-12-12 12:00 -"),
        ("call tomorrow 15:00", "call", "2026-12-12 15:00 -"),
        ("call tomorrow 9:05", "call", "2026-12-12 09:05 -"),
        ("call 2026-12-14 15:00", "call", "2026-12-14 15:00 -"),
        ("lunch tomorrow noon", "lunch", "2026-12-12 12:00 -"),
        ("lunch tomorrow midday", "lunch", "2026-12-12 12:00 -"),
    ]);
}

#[test]
fn a_bare_hour_after_at_is_in_the_day_people_mean() {
    check(&[
        ("call tomorrow at 3", "call", "2026-12-12 15:00 -"),
        ("call tomorrow at 1", "call", "2026-12-12 13:00 -"),
        ("call tomorrow at 6", "call", "2026-12-12 18:00 -"),
        ("call tomorrow at 7", "call", "2026-12-12 07:00 -"),
        ("call tomorrow at 11", "call", "2026-12-12 11:00 -"),
        ("call tomorrow at 12", "call", "2026-12-12 12:00 -"),
        ("call tomorrow at 15", "call", "2026-12-12 15:00 -"),
        ("call tomorrow at 0", "call", "2026-12-12 00:00 -"),
        ("call tomorrow at 23", "call", "2026-12-12 23:00 -"),
        // The zero says it is a 24-hour clock.
        ("feed the cat tomorrow at 03", "feed the cat", "2026-12-12 03:00 -"),
        // With minutes it means the same half of the day as without.
        ("call tomorrow at 3:30", "call", "2026-12-12 15:30 -"),
        ("call tomorrow by 5:45", "call", "2026-12-12 17:45 -"),
        ("call tomorrow at 03:30", "call", "2026-12-12 03:30 -"),
        ("call tomorrow at 9:30", "call", "2026-12-12 09:30 -"),
        // Alone it is what a 24-hour clock shows.
        ("flight tomorrow 5:45", "flight", "2026-12-12 05:45 -"),
    ]);
}

#[test]
fn a_number_that_belongs_to_a_name_is_no_hour() {
    check_stays_words(&[
        "meet at 3 Main Street",
        "snacks at 7 Eleven",
        "cut the vocal at 3 kHz",
        "duck it at 6 dB",
    ]);
    check(&[
        // A day has a capital too, and a full stop ends what the number is of.
        ("call at 3 Friday", "call", "2026-12-18 15:00 -"),
        ("call at 3 Next Monday", "call", "2026-12-14 15:00 -"),
        ("Call at 3. Bring Sam", "Call. Bring Sam", "2026-12-11 15:00 -"),
        ("call at 3 #Band", "call", "2026-12-11 15:00 -"),
        ("call at 3 about the mix", "call about the mix", "2026-12-11 15:00 -"),
    ]);
}

#[test]
fn midnight_ends_the_day_it_is_named_with() {
    check(&[
        ("upload the mix friday midnight", "upload the mix", "2026-12-19 00:00 -"),
        ("upload the mix tomorrow at midnight", "upload the mix", "2026-12-13 00:00 -"),
        ("upload the mix at midnight", "upload the mix", "2026-12-12 00:00 -"),
        ("upload the mix tonight at midnight", "upload the mix", "2026-12-12 00:00 -"),
    ]);
    assert_eq!(when(&parse("upload at midnight", now().date)), "2026-12-12 00:00 -");
}

#[test]
fn a_word_that_only_introduces_a_time_leaves_with_it() {
    for connector in ["at", "from", "by", "@", "around", "for", "to"] {
        let draft = read(&format!("call Ana {connector} 3pm"));
        assert_eq!(draft.title, "call Ana", "{connector}");
        assert_eq!(when(&draft), "2026-12-11 15:00 -", "{connector}");
    }
    assert_eq!(
        read("look at the 3pm notes").title,
        "look at the 3pm notes",
        "it introduced something else"
    );
}

#[test]
fn punctuation_after_a_date_or_a_time_belongs_to_neither() {
    check(&[
        ("tomorrow, 3pm: call Ana", "call Ana", "2026-12-12 15:00 -"),
        ("meet at 3pm.", "meet", "2026-12-11 15:00 -"),
        ("meet at 3 p.m.!", "meet", "2026-12-11 15:00 -"),
        ("tomorrow, call Ana", "call Ana", "2026-12-12 - -"),
        ("call Ana friday.", "call Ana", "2026-12-18 - -"),
        ("call Ana by 2026-12-14; urgent", "call Ana; urgent", "2026-12-14 - -"),
        ("is it at noon?", "is it", "2026-12-11 12:00 -"),
    ]);
    let read = read("tomorrow, 3pm: call Ana").pieces;
    let expected = [(PieceKind::Date, 0, 8), (PieceKind::Time, 10, 13)];
    assert_eq!(read, expected.map(|(kind, from, to)| Piece { kind, from, to }));
}

// ── ranges and lengths ──────────────────────────────────────────────────

#[test]
fn a_range_gives_a_start_and_a_length() {
    let cases = [
        ("rehearsal 12:30-13:30", "2026-12-11 12:30 1h"),
        ("rehearsal 3-4pm", "2026-12-11 15:00 1h"),
        ("rehearsal 3pm-4pm", "2026-12-11 15:00 1h"),
        ("rehearsal 3pm - 4pm", "2026-12-11 15:00 1h"),
        ("rehearsal 3 to 4pm", "2026-12-11 15:00 1h"),
        ("rehearsal from 3 to 4pm", "2026-12-11 15:00 1h"),
        ("rehearsal 3pm until 4 pm", "2026-12-11 15:00 1h"),
        ("rehearsal 10-11:30am", "2026-12-12 10:00 1h30m"),
        ("rehearsal 11am-1pm", "2026-12-11 11:00 2h"),
        ("rehearsal 11-1pm", "2026-12-11 11:00 2h"),
        ("rehearsal 22:00-01:00", "2026-12-11 22:00 3h"),
        ("rehearsal 3–4pm", "2026-12-11 15:00 1h"),
        ("rehearsal 3pm – 4pm", "2026-12-11 15:00 1h"),
        // The half of the day that is not typed makes the range the short one.
        ("rehearsal 10-2am", "2026-12-11 22:00 4h"),
        ("rehearsal 9:30-5pm", "2026-12-12 09:30 7h30m"),
        ("rehearsal 10pm-2", "2026-12-11 22:00 4h"),
        ("rehearsal 3-4:30", "2026-12-11 15:00 1h30m"),
        ("rehearsal at 3:30-4:30", "2026-12-11 15:30 1h"),
        ("rehearsal 11:00-1:00", "2026-12-11 11:00 2h"),
        ("rehearsal 10pm to midnight", "2026-12-11 22:00 2h"),
        ("rehearsal noon-1pm", "2026-12-11 12:00 1h"),
    ];
    for (input, expected) in cases {
        let draft = read(input);
        assert_eq!(draft.title, "rehearsal", "{input}");
        assert_eq!(when(&draft), expected, "{input}");
        assert!(draft.range, "{input}");
    }
    assert!(!read("rehearsal 3pm for 1h").range, "no from and to");
}

#[test]
fn numbers_with_no_clock_sign_are_no_range() {
    check_stays_words(&[
        "buy 3-4 lamps",
        "table for 2-3 people",
        "10-12 chairs",
        "accounts 2026-2027",
        "ring 555-1234",
        "bars 3 to 4 again",
    ]);
}

#[test]
fn a_length_after_for_is_read_with_or_without_a_time() {
    for (typed, minutes) in [
        ("for 45 min", 45),
        ("for 45m", 45),
        ("for 1h", 60),
        ("for an hour", 60),
        ("for half an hour", 30),
        ("for 1.5 hours", 90),
        ("for 2 hours", 120),
        ("for 1h30m", 90),
        ("for 1 hour 30 minutes", 90),
    ] {
        let length = Some(Duration::minutes(minutes));
        let alone = read(&format!("practise {typed}"));
        assert_eq!(
            (alone.title.as_str(), alone.length, alone.estimate),
            ("practise", length, length),
            "{typed}"
        );
        assert_eq!((alone.due, alone.at), (None, None), "{typed}: how long is not when");
        assert!(alone.is_more_than_words(), "{typed}");
        let timed = read(&format!("practise at 3pm {typed}"));
        assert_eq!(
            (timed.title.as_str(), timed.length, timed.estimate),
            ("practise", length, None),
            "{typed}"
        );
        assert_eq!(when(&timed).split(' ').nth(1), Some("15:00"), "{typed}");
    }
    let both = read("practise for 45 min ~2h");
    assert_eq!(both.length, Some(Duration::minutes(45)));
    assert_eq!(both.estimate, Some(Duration::hours(2)), "an estimate typed is kept");
}

#[test]
fn a_plain_length_is_read_only_beside_a_time() {
    check(&[
        ("practise 3pm 1h", "practise", "2026-12-11 15:00 1h"),
        ("practise 3pm 1h30m", "practise", "2026-12-11 15:00 1h30m"),
        ("practise 3pm, 45min", "practise", "2026-12-11 15:00 45m"),
        ("90 minutes of scales at 3pm", "90 minutes of scales", "2026-12-11 15:00 -"),
        // How often is not how long.
        ("eat every 4 hours from 11am", "eat every 4 hours", "2026-12-11 11:00 -"),
    ]);
    check_stays_words(&["watch the 45min cut", "the 1h mix", "a 1h30m set", "90 minutes of scales"]);
}

// ── parts of the day ────────────────────────────────────────────────────

#[test]
fn a_part_of_the_day_is_a_time() {
    check(&[
        ("call Ana tonight", "call Ana", "2026-12-11 20:00 -"),
        ("call Ana this evening", "call Ana", "2026-12-11 19:00 -"),
        // Said at ten, nine has passed: only the day is left.
        ("call Ana this morning", "call Ana", "2026-12-11 - -"),
        ("call Ana this afternoon", "call Ana", "2026-12-11 14:00 -"),
        ("call Ana tomorrow morning", "call Ana", "2026-12-12 09:00 -"),
        ("call Ana tomorrow afternoon", "call Ana", "2026-12-12 14:00 -"),
        ("call Ana tomorrow evening", "call Ana", "2026-12-12 19:00 -"),
        ("call Ana tomorrow night", "call Ana", "2026-12-12 20:00 -"),
        ("call Ana monday morning", "call Ana", "2026-12-14 09:00 -"),
        ("call Ana by friday night", "call Ana", "2026-12-18 20:00 -"),
        ("call Ana next monday afternoon", "call Ana", "2026-12-14 14:00 -"),
        ("finish it by tonight", "finish it", "2026-12-11 20:00 -"),
    ]);
    check_stays_words(&["the morning paper", "evening gown", "cover this night shift", "good morning Ana"]);
}

#[test]
fn a_clock_is_more_exact_than_the_part_of_the_day_beside_it() {
    check(&[
        ("dinner tonight at 7pm", "dinner", "2026-12-11 19:00 -"),
        ("dinner tonight at 8", "dinner", "2026-12-11 20:00 -"),
        ("dinner tonight 8:30", "dinner", "2026-12-11 20:30 -"),
        ("run tomorrow morning at 6", "run", "2026-12-12 06:00 -"),
        ("tea at 3 this afternoon", "tea", "2026-12-11 15:00 -"),
        ("sound check friday evening 6-7:30", "sound check", "2026-12-18 18:00 1h30m"),
    ]);
}

// ── what stays words ────────────────────────────────────────────────────

#[test]
fn what_only_looks_like_a_time_stays_words() {
    check_stays_words(&[
        "3 lamps",
        "book for 2",
        "ticket #12",
        "room 15",
        "7 up",
        "ship v3.30",
        "sell it at 3.30",
        "a 16:9 poster",
        "won 3:2",
        "at 25:00",
        "at 13pm",
        "at 13 pm",
        "at 9:75",
        "at 24",
        "3pm-ish",
        "3 amps",
        "3pm\u{301}",
        "15:00:30",
        "mail 3pm@example.com",
        "read https://example.com/3pm",
        "read http://localhost:3000",
    ]);
    let linked = read("notes [[at 3pm for 1h]]");
    assert_eq!((linked.title.as_str(), when(&linked).as_str()), ("notes", "- - -"));
    assert_eq!(linked.projects, vec!["at 3pm for 1h"]);
}

#[test]
fn a_second_time_stays_in_the_title() {
    check(&[
        (
            "call at 3pm about the one at 4pm",
            "call about the one at 4pm",
            "2026-12-11 15:00 -",
        ),
        ("at 3pm for 1h not for 2h", "not for 2h", "2026-12-11 15:00 1h"),
        ("3-4pm for 2h", "for 2h", "2026-12-11 15:00 1h"),
    ]);
}

// ── which day ───────────────────────────────────────────────────────────

#[test]
fn a_time_with_no_day_is_the_next_time_the_clock_shows_it() {
    let due = |input: &str, at: &str| parse_at(input, wall(at)).due.unwrap().to_string();
    assert_eq!(due("call at 3pm", "2026-12-11 10:00"), "2026-12-11");
    assert_eq!(due("call at 3pm", "2026-12-11 15:00"), "2026-12-12", "that is now, not later");
    assert_eq!(due("call at 3pm", "2026-12-11 22:15"), "2026-12-12");
    assert_eq!(due("call at 3pm", "2026-12-31 22:15"), "2027-01-01");
    assert_eq!(due("call today 3pm", "2026-12-11 22:15"), "2026-12-11", "the day was typed");
    assert_eq!(
        parse("call at 3am", now().date).due,
        Some(now().date),
        "with no clock given, it is today"
    );
}

#[test]
fn a_repeat_starts_on_the_first_day_whose_time_is_ahead() {
    for (input, title, rule, expected) in [
        (
            "every monday at 9am standup",
            "standup",
            "FREQ=WEEKLY;BYDAY=MO",
            "2026-12-14 09:00 -",
        ),
        ("daily at 3pm stretch", "stretch", "FREQ=DAILY", "2026-12-11 15:00 -"),
        ("daily at 9am stretch", "stretch", "FREQ=DAILY", "2026-12-12 09:00 -"),
        (
            "every 3 days at 9am water it",
            "water it",
            "FREQ=DAILY;INTERVAL=3",
            "2026-12-14 09:00 -",
        ),
        (
            "inbox every weekday 9:15",
            "inbox",
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
            "2026-12-14 09:15 -",
        ),
        (
            "every monday morning standup",
            "standup",
            "FREQ=WEEKLY;BYDAY=MO",
            "2026-12-14 09:00 -",
        ),
        ("back up daily at midnight", "back up", "FREQ=DAILY", "2026-12-12 00:00 -"),
        ("standup every monday, 9am", "standup", "FREQ=WEEKLY;BYDAY=MO", "2026-12-14 09:00 -"),
    ] {
        let draft = read(input);
        assert_eq!(draft.title, title, "{input}");
        assert_eq!(when(&draft), expected, "{input}");
        let phrase = draft.repeat.unwrap();
        assert_eq!(phrase.rule, rule, "{input}");
        assert_eq!(Some(phrase.first), draft.due, "{input}");
    }
    let given = read("daily 2026-12-20 at 9am stretch");
    assert_eq!(when(&given), "2026-12-20 09:00 -", "a day typed wins");
}

// ── pieces, case and other alphabets ────────────────────────────────────

/// The pieces, as the words they cover.
fn pieces(input: &str) -> Vec<(PieceKind, &str)> {
    let found = read(input).pieces;
    found.iter().map(|piece| (piece.kind, &input[piece.from..piece.to])).collect()
}

#[test]
fn a_piece_covers_its_whole_phrase() {
    use PieceKind::{Context, Date, Estimate, Length, Priority, Project, Repeat, Tag, Time};
    assert_eq!(
        pieces("Call Ana next monday at 3pm for 1h, #band @phone [[Going Home]] +album !high ~2h"),
        vec![
            (Date, "next monday"),
            (Time, "at 3pm"),
            (Length, "for 1h"),
            (Tag, "#band"),
            (Context, "@phone"),
            (Project, "[[Going Home]]"),
            (Project, "+album"),
            (Priority, "!high"),
            (Estimate, "~2h"),
        ]
    );
    assert_eq!(
        pieces("rent every other friday, 9am"),
        vec![(Repeat, "every other friday"), (Time, "9am")]
    );
    assert_eq!(
        pieces("by friday from 3 to 4pm: rehearse"),
        vec![(Date, "by friday"), (Time, "from 3 to 4pm")]
    );
    assert_eq!(pieces("tonight"), vec![(Time, "tonight")]);
    assert_eq!(pieces("on friday  night"), vec![(Date, "on friday"), (Time, "night")]);
    assert!(pieces("remember the milk").is_empty());
}

#[test]
fn capitals_change_nothing() {
    check(&[
        ("Tomorrow At 3PM Call Ana", "Call Ana", "2026-12-12 15:00 -"),
        ("CALL ANA TOMORROW FROM 3 TO 4 P.M.", "CALL ANA", "2026-12-12 15:00 1h"),
        ("Tonight For An Hour: Scales", "Scales", "2026-12-11 20:00 1h"),
        ("Every Monday At Noon Standup", "Standup", "2026-12-14 12:00 -"),
    ]);
}

#[test]
fn the_words_around_a_time_survive_byte_for_byte() {
    check(&[
        ("☎️ Zoë & Ñandú tomorrow 3pm 🥁🏽", "☎️ Zoë & Ñandú 🥁🏽", "2026-12-12 15:00 -"),
        ("cafe\u{301} 3pm re\u{301}union", "cafe\u{301} re\u{301}union", "2026-12-11 15:00 -"),
        ("練習 3pm スタジオ", "練習 スタジオ", "2026-12-11 15:00 -"),
        ("練習\u{3000}3pm\u{3000}スタジオ", "練習 スタジオ", "2026-12-11 15:00 -"),
    ]);
}

/// Inputs of every shape, none with a second time or a second length (those
/// stay in the title on purpose).
const SHAPES: [&str; 62] = [
    "",
    " ",
    "\n\t ",
    ".",
    ",;:.!?",
    "@",
    "#",
    "+",
    "~",
    "!",
    "- - -",
    "–",
    "[",
    "[[",
    "[[]]",
    "[[ ]]",
    "[[3pm",
    "]] 3pm",
    "3",
    "3pm",
    "3pm.",
    "at 3",
    "at",
    "at at 3pm",
    "for",
    "for for 1h",
    "from",
    "from 3 to",
    "3 to",
    "3-",
    "-3pm",
    "3pm-",
    "3pm - ",
    "12:30-13:30",
    "9999999999999999999999pm",
    "99999999999999999999h at 3pm",
    "9999h at 3pm",
    "every",
    "every 0 days",
    "every 4294967295 years at 9am",
    "every monday at 9am standup",
    "daily tonight",
    "next",
    "next monday 3 p.m.",
    "this",
    "this evening",
    "tomorrow",
    "[ ] tomorrow at 3pm",
    "9999-12-31 at midnight",
    "🥁",
    "🥁 3pm 🥁",
    "🥁3pm",
    "3pm🥁",
    "👩‍👩‍👧 dinner tonight at 8 👨‍🍳",
    "e\u{301} at 3\u{301}pm",
    "\u{301}3pm",
    "明日 15:00 会議",
    "15:00に会議",
    "\u{a0}3\u{a0}pm\u{a0}",
    "rock\u{200b} 3pm \u{200b}roll",
    "ﬁnish by 3pm",
    "İstanbul at 3pm for 1h",
];

#[test]
fn every_input_gives_clean_pieces_and_leaves_no_time_behind() {
    let long = format!("{} tomorrow at 3pm for 1h", "écoute la prise ".repeat(3000));
    for input in SHAPES.into_iter().chain([long.as_str()]) {
        let draft = read(input);
        let mut end = 0;
        for piece in &draft.pieces {
            assert!(end <= piece.from && piece.from < piece.to, "{input:?}: {:?}", draft.pieces);
            assert!(input.get(piece.from..piece.to).is_some(), "{input:?}: {piece:?}");
            end = piece.to;
        }
        assert!(!draft.title.is_empty(), "{input:?}");
        if draft.at.is_some() || draft.length.is_some() {
            let again = read(&draft.title);
            assert_eq!(when(&again), "- - -", "{input:?} left {:?}", draft.title);
        }
        assert_eq!(parse(input, now().date).title, draft.title, "{input:?}: the clock changes no words");
    }
}

// ── the slot in the calendar ────────────────────────────────────────────

/// New York in 2026: five hours behind until March 8, then four.
fn new_york() -> (Zone, ZoneTable) {
    let change = Instant::parse_rfc3339("2026-03-08T07:00:00Z").unwrap();
    let rules = Rules {
        initial: Offset::hours_minutes(-5, 0),
        changes: vec![(change, Offset::hours_minutes(-4, 0))],
    };
    (Zone::new("America/New_York"), ZoneTable::new().with("America/New_York", rules))
}

#[test]
fn a_typed_time_is_a_slot_on_the_wall_across_a_clock_change() {
    let (zone, zones) = new_york();
    // Saturday; the clocks go forward tomorrow night at two.
    let now = wall("2026-03-07 10:00");
    let placed = |input: &str| parse_at(input, now).placed(now.date, &zone, &zones).unwrap();
    for (input, start, minutes) in [
        ("rehearse at 3pm", "2026-03-07T20:00:00Z", 30),
        ("rehearse tomorrow at 3pm", "2026-03-08T19:00:00Z", 30),
        ("rehearse tomorrow 3-5pm", "2026-03-08T19:00:00Z", 120),
        ("rehearse tomorrow at 3pm for 45 min", "2026-03-08T19:00:00Z", 45),
        ("rehearse tomorrow at 3pm ~2h", "2026-03-08T19:00:00Z", 120),
        // A time that night does not have is an hour later on the clock.
        ("rehearse tomorrow 2:30am", "2026-03-08T07:30:00Z", 30),
    ] {
        let slot = placed(input);
        assert_eq!(slot.start.instant, Instant::parse_rfc3339(start).unwrap(), "{input}");
        assert_eq!(slot.length, Duration::minutes(minutes), "{input}");
    }
    assert_eq!(placed("rehearse tomorrow at 3pm").start.local(), wall("2026-03-08 15:00"));
}

#[test]
fn only_a_time_in_a_known_zone_has_a_slot() {
    let (zone, zones) = new_york();
    let today = now().date;
    assert_eq!(read("rehearse tomorrow for 1h").placed(today, &zone, &zones), None, "no time");
    assert_eq!(read("rehearse at 3pm").placed(today, &Zone::new("Mars/Olympus"), &zones), None);
    let mut undated = read("rehearse at 3pm");
    undated.due = None;
    let slot = undated.placed(today, &zone, &zones).unwrap();
    assert_eq!(slot.start.date(), today, "today, when no day is left in the draft");
}

#[test]
fn a_time_alone_is_more_than_words() {
    let mut draft = read("rehearse at 3pm");
    draft.due = None;
    assert!(draft.is_more_than_words());
}

// ── what an attack on it found ──────────────────────────────────────────

#[test]
fn an_end_on_a_24_hour_clock_puts_the_start_on_one() {
    check(&[
        ("work from 6:00 to 14:00", "work", "2026-12-12 06:00 8h"),
        ("work from 6:30 to 15:00 tomorrow", "work", "2026-12-12 06:30 8h30m"),
        ("shift 6-14:00", "shift", "2026-12-12 06:00 8h"),
        ("work 7:00-20:00", "work", "2026-12-12 07:00 13h"),
        ("work at 9 to 5", "work", "2026-12-12 09:00 8h"),
        ("call between 3pm and 4pm", "call", "2026-12-11 15:00 1h"),
    ]);
}

#[test]
fn a_time_beside_a_day_nobody_can_read_stays_with_it() {
    check_stays_words(&[
        "Dentist 12/20 2pm",
        "Dentist next week at 2pm",
        "gym tuesdays at 6pm",
        "work mon-fri 9am-5pm",
        "Call Ana after friday at 3pm",
    ]);
    check(&[
        ("Dentist dec 20 2pm", "Dentist", "2026-12-20 14:00 -"),
        ("Dentist March 3 at 2pm", "Dentist", "2027-03-03 14:00 -"),
        ("Dentist on the 15th at 2pm", "Dentist", "2026-12-15 14:00 -"),
        ("Dentist the 15th, 2pm", "Dentist", "2026-12-15 14:00 -"),
    ]);
}

#[test]
fn tonight_is_today_whatever_other_day_is_spoken_of() {
    check(&[
        (
            "Pack tonight for the trip tomorrow",
            "Pack for the trip tomorrow",
            "2026-12-11 20:00 -",
        ),
        ("Prep tonight for tomorrow 9am", "Prep for tomorrow 9am", "2026-12-11 20:00 -"),
        ("Call Ana this evening about friday", "Call Ana about friday", "2026-12-11 19:00 -"),
    ]);
    let late = parse_at("call Ana tonight", wall("2026-12-11 22:00"));
    assert_eq!(
        (late.title.as_str(), when(&late).as_str()),
        ("call Ana", "2026-12-11 - -"),
        "eight is over"
    );
}

#[test]
fn a_night_goes_on_past_midnight() {
    check(&[
        ("party tonight at 12", "party", "2026-12-12 00:00 -"),
        ("party friday night at 12", "party", "2026-12-19 00:00 -"),
        ("party tonight at 12:30", "party", "2026-12-12 00:30 -"),
        ("party tonight at 1am", "party", "2026-12-12 01:00 -"),
        ("party tonight 10pm-2", "party", "2026-12-11 22:00 4h"),
    ]);
}

#[test]
fn the_part_of_the_day_after_a_clock_settles_it() {
    check(&[
        ("flight at 4 in the morning", "flight", "2026-12-12 04:00 -"),
        ("dinner at 7 in the evening", "dinner", "2026-12-11 19:00 -"),
        ("call at 10 at night", "call", "2026-12-11 22:00 -"),
        ("dinner tonight 7-9", "dinner", "2026-12-11 19:00 2h"),
        ("dinner tonight 7", "dinner", "2026-12-11 19:00 -"),
        ("run tomorrow morning 7", "run", "2026-12-12 07:00 -"),
        ("rehearsal friday night 7-10", "rehearsal", "2026-12-18 19:00 3h"),
    ]);
    check_stays_words(&["clean room 4 in the morning"]);
}

#[test]
fn what_is_planned_says_which_half_of_the_day() {
    check(&[
        ("Wake up at 6", "Wake up", "2026-12-12 06:00 -"),
        ("Get up at 6 tomorrow", "Get up", "2026-12-12 06:00 -"),
        ("Dinner at 7", "Dinner", "2026-12-11 19:00 -"),
        ("Dinner tomorrow 6:30", "Dinner", "2026-12-12 18:30 -"),
        ("Book the gig at 11", "Book the gig", "2026-12-11 11:00 -"),
        // Nine this morning is over.
        ("call today at 9", "call", "2026-12-11 21:00 -"),
        ("call today at 9am", "call", "2026-12-11 09:00 -"),
    ]);
}

#[test]
fn what_a_number_counts_is_no_hour() {
    check_stays_words(&[
        "look at 3 houses",
        "cut the vocal at 3 khz",
        "duck the bass at 6 db",
        "start the solo at 8 bars",
        "meet at 7 main street",
        "Buy 12 at 3 euros",
        "meet at 3 or 4",
        "look at 3 to 4 houses",
    ]);
}

#[test]
fn a_verse_a_song_and_a_film_are_no_clock() {
    check_stays_words(&[
        "Read John 3:16",
        "Read John 3:16-18",
        "Read Romans 8:28 with Sam",
        "Bar 12:30 is out of tune",
        "Fix the click at 2:15 in the second verse",
        "Watch 3:10 to Yuma",
        "Learn 4:33",
        "Watch Midnight in Paris",
        "Learn Midnight Train to Georgia",
        "Buy midnight blue paint",
        "Watch High Noon",
        "Cancel the 3pm call",
        "Buy tickets for 8pm show",
        "Don't call Ana before 9am",
        "Practise until 5pm",
        "Arrive 15 minutes before 8pm",
    ]);
    check(&[
        ("Read John 3:16 tomorrow", "Read John 3:16", "2026-12-12 - -"),
        ("Call John tomorrow 3:30", "Call John", "2026-12-12 03:30 -"),
        (
            "Call about the 3pm session tomorrow at 10am",
            "Call about the 3pm session",
            "2026-12-12 10:00 -",
        ),
    ]);
}

#[test]
fn moving_something_reads_where_it_goes() {
    check(&[
        ("Move rehearsal from 3pm to 5pm", "Move rehearsal from 3pm", "2026-12-11 17:00 -"),
        ("Move the 3pm call to 4pm", "Move the 3pm call", "2026-12-11 16:00 -"),
        ("Move lesson from monday to tuesday", "Move lesson from monday", "2026-12-15 - -"),
        ("Move friday call to monday 3pm", "Move friday call", "2026-12-14 15:00 -"),
        ("Move the amp to the van tomorrow", "Move the amp to the van", "2026-12-12 - -"),
    ]);
    assert_eq!(read("Move @studio call to 4pm").contexts.len(), 1, "a mark is read anywhere");
}

#[test]
fn a_time_after_an_at_sign_is_no_context() {
    check(&[
        ("call Ana @3pm", "call Ana", "2026-12-11 15:00 -"),
        ("@3pm call Ana", "call Ana", "2026-12-11 15:00 -"),
        ("call Ana @3", "call Ana", "2026-12-11 15:00 -"),
        ("call at 5 o'clock tomorrow", "call", "2026-12-12 17:00 -"),
        ("call tomorrow at 3 oclock", "call", "2026-12-12 15:00 -"),
    ]);
    assert!(read("call Ana @3pm").contexts.is_empty());
}

#[test]
fn a_length_says_all_of_itself_or_nothing() {
    for (typed, minutes) in [("for an hour and a half", 90), ("for 1 hour and 30 minutes", 90), ("for 1h30", 90)] {
        let draft = read(&format!("practise {typed}"));
        assert_eq!(
            (draft.title.as_str(), draft.length),
            ("practise", Some(Duration::minutes(minutes))),
            "{typed}"
        );
    }
    check_stays_words(&[
        "practise for an hour or two",
        "Pay for 2 hours of parking",
        "Budget for 40 hours of mixing",
    ]);
    check(&[
        ("swim 400m at 6pm", "swim 400m", "2026-12-11 18:00 -"),
        ("swim 50m at 6pm", "swim 50m", "2026-12-11 18:00 -"),
        ("buy 1.5m cable friday at 3pm", "buy 1.5m cable", "2026-12-18 15:00 -"),
        ("practise 3pm 45m", "practise", "2026-12-11 15:00 45m"),
        ("Call back in 10 min at 3pm", "Call back in 10 min", "2026-12-11 15:00 -"),
    ]);
}

#[test]
fn a_repeat_at_midnight_ends_the_day_it_names() {
    check(&[
        ("upload every friday at midnight", "upload", "2026-12-18 23:59 -"),
        ("run every morning at 8", "run", "2026-12-12 08:00 -"),
        ("run every weekday morning", "run", "2026-12-14 09:00 -"),
        ("take pill every night at 9pm", "take pill", "2026-12-11 21:00 -"),
    ]);
}
