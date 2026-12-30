use alloc::{string::ToString, vec};

use super::*;

/// Friday, 2026-12-11.
fn today() -> Date {
    "2026-12-11".parse().unwrap()
}

fn day(text: &str) -> Date {
    text.parse().unwrap()
}

fn read(input: &str) -> Draft {
    parse(input, today())
}

fn set(words: &[&str]) -> BTreeSet<String> {
    words.iter().map(ToString::to_string).collect()
}

// ── old Task's `capture` tests, in the order they were written ─────────

#[test]
fn extracts_tags_contexts_projects() {
    let t = read("Buy milk #errands #urgent @shopping [[Groceries]]");
    assert_eq!(t.title, "Buy milk");
    assert_eq!(t.tags, set(&["errands", "urgent"]));
    assert_eq!(t.contexts, set(&["shopping"]));
    assert_eq!(t.projects, vec!["Groceries"]);
}

#[test]
fn extracts_priority() {
    let t = read("Fix bug !critical");
    assert_eq!(t.title, "Fix bug");
    assert_eq!(t.priority, Some(Priority::Critical));
}

#[test]
fn extracts_today_tomorrow() {
    let t = read("Buy milk tomorrow");
    assert_eq!(t.due, Some(day("2026-12-12")));
    assert_eq!(t.title, "Buy milk");
    assert_eq!(read("Buy milk today").due, Some(today()));
}

#[test]
fn extracts_next_weekday() {
    let t = read("Standup next monday");
    assert_eq!(t.due, Some(day("2026-12-14")));
    assert_eq!(t.title, "Standup");
}

#[test]
fn the_word_that_introduced_a_date_leaves_with_it() {
    assert_eq!(read("Book the vocal booth for friday").title, "Book the vocal booth");
    assert_eq!(read("Send stems by tomorrow").title, "Send stems");
    assert_eq!(
        read("Plan for the release").title,
        "Plan for the release",
        "no date, the word stays"
    );
}

#[test]
fn empty_input_gets_placeholder_title() {
    assert_eq!(read("").title, "Untitled task");
}

#[test]
fn bare_adverbs_recur() {
    for (input, freq) in [
        ("Mixing practice daily", "FREQ=DAILY"),
        ("Mixing practice weekly", "FREQ=WEEKLY"),
        ("Rent monthly", "FREQ=MONTHLY"),
        ("Renew domain yearly", "FREQ=YEARLY"),
    ] {
        let t = read(input);
        assert_eq!(t.repeat.as_ref().map(|phrase| phrase.rule.as_str()), Some(freq), "{input}");
        assert!(!t.title.contains("daily"), "adverb left in title: {input}");
    }
}

#[test]
fn every_unit_with_interval() {
    let t = read("Mixing practice every 2 weeks");
    assert_eq!(t.repeat.as_ref().map(|phrase| phrase.rule.as_str()), Some("FREQ=WEEKLY;INTERVAL=2"));
    assert_eq!(t.title, "Mixing practice");
    let t = read("Deep clean every other month");
    assert_eq!(
        t.repeat.as_ref().map(|phrase| phrase.rule.as_str()),
        Some("FREQ=MONTHLY;INTERVAL=2")
    );
    assert_eq!(t.title, "Deep clean");
}

#[test]
fn a_named_weekday_is_calendar_anchored() {
    let t = read("Standup every monday");
    let phrase = t.repeat.unwrap();
    assert_eq!(phrase.rule, "FREQ=WEEKLY;BYDAY=MO");
    assert_eq!(phrase.anchor, Anchor::Scheduled);
    assert_eq!(t.title, "Standup");
}

#[test]
fn a_bare_interval_is_completion_anchored() {
    assert_eq!(read("Mixing practice every 2 weeks").repeat.unwrap().anchor, Anchor::Completion);
}

#[test]
fn every_weekday_is_mon_to_fri() {
    let phrase = read("Inbox zero every weekday").repeat.unwrap();
    assert_eq!(phrase.rule, "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
    assert_eq!(phrase.anchor, Anchor::Scheduled);
    assert_eq!(phrase.first, today(), "today is a Friday");
    assert_eq!(
        parse("Inbox zero every weekday", day("2026-12-12")).due,
        Some(day("2026-12-14")),
        "a Saturday starts on Monday"
    );
}

#[test]
fn recurrence_wins_the_weekday_token() {
    // Without the recurrence pass running first, `monday` is read as a due
    // date and the to-do silently becomes a one-off.
    let t = read("Standup every monday");
    assert!(t.repeat.is_some(), "should repeat");
    assert!(!t.title.contains("monday"), "weekday left in title");
}

#[test]
fn an_explicit_date_beats_the_recurrence_start() {
    let t = read("Mixing practice weekly 2026-09-01");
    assert_eq!(t.repeat.unwrap().rule, "FREQ=WEEKLY");
    assert_eq!(t.due, Some(day("2026-09-01")));
}

#[test]
fn a_weekly_habit_starts_today_so_it_surfaces() {
    assert_eq!(read("Mixing practice weekly").due, Some(today()));
}

#[test]
fn unrecognized_every_stays_in_the_title() {
    let t = read("Check every input gain");
    assert!(t.repeat.is_none());
    assert_eq!(t.title, "Check every input gain");
}

#[test]
fn a_second_phrase_is_left_alone() {
    let t = read("Sync weekly and daily");
    assert_eq!(t.repeat.unwrap().rule, "FREQ=WEEKLY");
    assert!(t.title.contains("daily"), "got: {}", t.title);
}

#[test]
fn plain_tasks_gain_no_recurrence() {
    let t = read("Buy milk tomorrow #errands");
    assert!(t.repeat.is_none());
}

#[test]
fn wikilink_capture_resolves_to_project_id() {
    let going_home = ProjectId("p2".to_string());
    let known = vec![
        (ProjectId("p1".to_string()), "Task".to_string()),
        (going_home.clone(), "Going Home - Justin Hayward".to_string()),
    ];
    let t = read("Mix vocals [[going home - justin hayward]] tomorrow");
    assert_eq!(infer_project(&t.projects, &known), Some(going_home));
    // No wikilink: no inference.
    assert_eq!(infer_project(&read("Mix vocals tomorrow").projects, &known), None);
}

// ── new in the rewrite ──────────────────────────────────────────────────

#[test]
fn a_plus_names_a_project_and_a_number_is_not_a_mark() {
    let t = read("Mix +gohome ticket #12 and 1+1");
    assert_eq!(t.projects, vec!["gohome"]);
    assert!(t.tags.is_empty());
    assert_eq!(t.title, "Mix ticket #12 and 1+1");
}

#[test]
fn an_estimate_is_read() {
    assert_eq!(read("Mix ~90m").estimate, Some(Duration::minutes(90)));
    assert_eq!(read("Mix ~1h30m").estimate, Some(Duration::minutes(90)));
    assert_eq!(read("Mix ~2d").estimate, Some(Duration::days(2)));
    assert_eq!(read("Mix ~soon").estimate, None);
    assert_eq!(read("Mix ~soon").title, "Mix ~soon");
}

#[test]
fn a_day_word_is_never_today() {
    // The old rule kept: on a Friday, `friday` means next Friday.
    assert_eq!(read("Pay rent friday").due, Some(day("2026-12-18")));
    assert_eq!(read("Pay rent sat").due, Some(day("2026-12-12")));
}

#[test]
fn a_bad_date_is_just_words() {
    assert_eq!(read("Plan 2026-02-30").due, None);
    assert_eq!(read("Plan 2026-02-30").title, "Plan 2026-02-30");
}

#[test]
fn a_capture_drafts_the_task_quick_add_would_make() {
    let known = vec![(ProjectId("p1".to_string()), "Groceries".to_string())];
    let todo = read("Buy milk tomorrow #errands @shopping [[Groceries]] !high ~15m").todo(
        "t1",
        Instant(1_700_000_000),
        Creator::new("user:1", "Ana"),
        &known,
    );
    assert_eq!(todo.title, "Buy milk");
    assert_eq!(todo.due, Some(day("2026-12-12")));
    assert_eq!(todo.priority, Priority::High);
    assert_eq!(todo.project, Some(ProjectId("p1".to_string())));
    assert_eq!(todo.tags, set(&["errands"]));
    assert_eq!(todo.contexts, set(&["shopping"]));
    assert_eq!(todo.estimate, Some(Duration::minutes(15)));
    assert_eq!(todo.creator, Creator::new("user:1", "Ana"));
    let repeating = read("Standup every monday").todo("t2", Instant(0), Creator::nobody(), &known);
    assert_eq!(repeating.repeat.unwrap().anchor, Anchor::Scheduled);
}

#[test]
fn a_bare_capture_keeps_its_words() {
    let t = read("remember the milk");
    assert_eq!(t.title, "remember the milk");
    assert!(!t.is_more_than_words(), "plain text stays a capture");
    assert!(read("remember the milk tomorrow").is_more_than_words());
    assert!(read("remember the milk @home").is_more_than_words());
    assert!(!read("remember the milk #idea").is_more_than_words(), "a tag alone is still a note");
}

#[test]
fn giving_a_capture_a_date_makes_a_todo() {
    for words in [
        "call Sam tomorrow",
        "call Sam @phone",
        "call Sam !high",
        "call Sam [[Band]]",
        "call Sam weekly",
        "call Sam ~20m",
    ] {
        assert!(read(words).is_more_than_words(), "{words}");
    }
}

#[test]
fn plain_text_stays_a_capture() {
    for words in ["call Sam", "call Sam #idea", "the 12 apostles"] {
        assert!(!read(words).is_more_than_words(), "{words}");
    }
}

// ── the audit of quick capture ──────────────────────────────────────────

#[test]
fn punctuation_after_a_mark_is_not_part_of_it() {
    let t = read("Return the books #chore @errands, then rest");
    assert_eq!(t.title, "Return the books, then rest");
    assert_eq!((t.tags, t.contexts), (set(&["chore"]), set(&["errands"])));
    let t = read("Mix #vocals. Then rest");
    assert_eq!((t.title.as_str(), t.tags), ("Mix. Then rest", set(&["vocals"])));
    let t = read("Mix [[Going Home]], ~30m; !high: @studio.");
    assert_eq!(t.title, "Mix", "nothing goes on after it");
    assert_eq!(t.projects, vec!["Going Home"]);
    assert_eq!(t.estimate, Some(Duration::minutes(30)));
    assert_eq!(t.priority, Some(Priority::High));
    assert_eq!(t.contexts, set(&["studio"]));
    let t = read("Wait, @errands, then rest");
    assert_eq!(t.title, "Wait, then rest", "never two in a row");
}

#[test]
fn a_date_with_punctuation_is_still_a_date() {
    for (input, title) in [
        ("Pay rent tomorrow.", "Pay rent"),
        ("Pay rent tomorrow, then rest", "Pay rent, then rest"),
        ("Tomorrow: pay rent", "pay rent"),
        ("Pay rent by 2026-12-12!", "Pay rent"),
        ("Pay rent by tomorrow; it is late", "Pay rent; it is late"),
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.due), (title, Some(day("2026-12-12"))), "{input}");
    }
}

#[test]
fn only_double_brackets_are_a_project() {
    let t = read("[draft] mix the vocals tomorrow @studio");
    assert_eq!(t.title, "[draft] mix the vocals");
    assert_eq!(t.due, Some(day("2026-12-12")));
    assert_eq!(t.contexts, set(&["studio"]));
    assert_eq!(read("[ ] buy milk tomorrow").title, "[ ] buy milk");
    assert_eq!(read("[[never closed tomorrow").due, Some(day("2026-12-12")));
    let t = read("Mix [[One]][[Two More]] ([[plan friday]])");
    assert_eq!(t.projects, vec!["One", "Two More"]);
    assert_eq!((t.title.as_str(), t.due), ("Mix ([[plan friday]])", None), "a link is never a date");
}

#[test]
fn an_estimate_too_long_for_a_number_is_words() {
    for input in [
        "Mix ~99999999999999999999m",
        "Mix ~999999999999999999d",
        "Mix ~9223372036854775807m1m",
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.estimate), (input, None));
    }
}

#[test]
fn a_plus_word_no_project_is_called_stays_in_the_title() {
    let known = vec![(ProjectId("p1".to_string()), "Album".to_string())];
    let now = DateTime::new(today(), TimeOfDay::MIDNIGHT);
    let slip = parse_known("Mix +Albm vocals", now, &known);
    assert_eq!(slip.title, "Mix +Albm vocals");
    assert!(slip.projects.is_empty() && slip.pieces.is_empty());
    let named = parse_known("Mix +album vocals", now, &known);
    assert_eq!((named.title.as_str(), named.pieces.len()), ("Mix vocals", 1));
    assert_eq!(named.projects, vec!["album"]);
    // Read without the projects, the to-do still keeps the word.
    for (input, title, project) in [
        ("Mix +Albm tomorrow", "Mix +Albm", None),
        ("Mix +album tomorrow", "Mix", Some(ProjectId("p1".to_string()))),
        ("+Albm", "+Albm", None),
        ("Mix [[Nowhere]]", "Mix", None),
    ] {
        let todo = read(input).todo("t1", Instant(0), Creator::nobody(), &known);
        assert_eq!((todo.title.as_str(), todo.project), (title, project), "{input}");
    }
    let once = slip.todo("t1", Instant(0), Creator::nobody(), &known);
    assert_eq!(once.title, "Mix +Albm vocals", "not put back twice");
}

#[test]
fn a_short_day_name_inside_a_sentence_is_a_word() {
    for words in [
        "sat by the sun",
        "Wed Ana and Tom",
        "ask mon ami",
        "buy sun cream",
        "the cat sat on it",
        "leave room for sun cream",
        "sing Here Comes the Sun",
    ] {
        let t = read(words);
        assert_eq!((t.title.as_str(), t.due), (words, None));
    }
}

#[test]
fn a_short_day_name_where_a_day_goes_is_one() {
    for (input, title, due) in [
        ("Pay rent sat", "Pay rent", "2026-12-12"),
        ("Pay rent sat. Then rest", "Pay rent. Then rest", "2026-12-12"),
        ("Pay rent sat #home @desk", "Pay rent", "2026-12-12"),
        ("Pay rent on mon with Ana", "Pay rent with Ana", "2026-12-14"),
        ("Pay rent by wed or else", "Pay rent or else", "2026-12-16"),
        ("next sun pay rent", "pay rent", "2026-12-13"),
        ("this sat pay rent", "pay rent", "2026-12-12"),
        ("sat 3pm pay rent", "pay rent", "2026-12-12"),
        ("sat morning pay rent", "pay rent", "2026-12-12"),
        ("pay rent by this friday or else", "pay rent or else", "2026-12-18"),
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.due), (title, Some(day(due))), "{input}");
    }
    assert_eq!(read("Run every sun with Ana").repeat.unwrap().rule, "FREQ=WEEKLY;BYDAY=SU");
}

#[test]
fn of_two_days_one_is_read_and_the_other_stays() {
    for (input, title, due) in [
        ("Call Ana tomorrow about friday", "Call Ana about friday", "2026-12-12"),
        ("Call tomorrow about next monday", "Call about next monday", "2026-12-12"),
        // A time says which of them is meant.
        ("Call friday about the mix on monday 3pm", "Call friday about the mix", "2026-12-14"),
        ("Call friday about tomorrow morning", "Call friday about", "2026-12-12"),
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.due), (title, Some(day(due))), "{input}");
        assert_eq!(t.pieces.iter().filter(|piece| piece.kind == PieceKind::Date).count(), 1, "{input}");
    }
}

#[test]
fn a_connector_leaves_with_next_monday_too() {
    assert_eq!(read("Plan for next monday").title, "Plan");
    assert_eq!(read("Plan for the next friday").title, "Plan");
}

#[test]
fn a_context_is_kept_in_one_spelling() {
    for input in ["Sweep @home", "Sweep @home.", "Sweep @@home"] {
        let todo = read(input).todo("t1", Instant(0), Creator::nobody(), &[]);
        assert_eq!((todo.title.as_str(), todo.contexts), ("Sweep", set(&["home"])), "{input}");
    }
}

#[test]
fn days_said_together_stay_and_the_first_is_the_day() {
    for (input, due) in [
        ("Tell Ana friday or monday", "2026-12-18"),
        ("Ask Ana: tomorrow or friday?", "2026-12-12"),
        ("practise monday and wednesday at 5pm", "2026-12-14"),
        ("practise mon, wed and fri at 5pm", "2026-12-14"),
    ] {
        let t = read(input);
        assert_eq!(
            (t.title.as_str(), t.due),
            (input.trim_end_matches(" at 5pm"), Some(day(due))),
            "{input}"
        );
    }
}

#[test]
fn a_day_can_be_said_in_more_than_a_word() {
    for (input, title, due) in [
        ("call Ana the day after tomorrow", "call Ana", "2026-12-13"),
        ("call Ana this coming friday", "call Ana", "2026-12-18"),
        ("Send stems by the end of friday", "Send stems", "2026-12-18"),
        ("Reschedule dentist to friday", "Reschedule dentist", "2026-12-18"),
        ("Start the new schedule from tomorrow", "Start the new schedule", "2026-12-12"),
        ("Dentist dec 20", "Dentist", "2026-12-20"),
        ("Dentist on 20 december", "Dentist", "2026-12-20"),
        ("Dentist march 3rd", "Dentist", "2027-03-03"),
        ("Renew it by 3 march 2028", "Renew it", "2028-03-03"),
        ("Dentist on the 15th", "Dentist", "2026-12-15"),
        ("Dentist on the 5th", "Dentist", "2027-01-05"),
        ("Leap on february 29th", "Leap", "2028-02-29"),
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.due), (title, Some(day(due))), "{input}");
    }
    assert_eq!(parse("call friday next week", day("2026-12-08")).due, Some(day("2026-12-18")));
    assert_eq!(
        parse("next friday call Ana", day("2026-12-10")).due,
        Some(day("2026-12-18")),
        "tomorrow is no next friday"
    );
    assert_eq!(parse("next friday call Ana", day("2026-12-09")).due, Some(day("2026-12-11")));
}

#[test]
fn a_day_word_in_a_name_is_no_day() {
    for words in [
        "Watch Friday Night Lights",
        "Learn Blue Monday",
        "Buy Black Friday deals",
        "prep Good Friday service",
        "Mix the monday song",
        "Sing at the sunday service",
        "Update maps on sat nav",
        "Learn Black Hole Sun",
        "Check where the amp sat",
        "Read the Daily Mail",
        "Cancel monthly subscription",
        "Learn In the Air Tonight",
        "Order may 5 cables",
        "Fix the 2nd verse",
        "Call Ana after friday",
    ] {
        let t = read(words);
        assert_eq!((t.title.as_str(), t.due), (words, None));
        assert!(t.repeat.is_none() && t.pieces.is_empty(), "{words}");
    }
    assert_eq!(read("Read friday").due, Some(day("2026-12-18")));
}

#[test]
fn a_word_that_belongs_to_the_verb_stays() {
    for (input, title) in [
        ("Turn the heater on tomorrow", "Turn the heater on"),
        ("Turn the heater on at 3pm tomorrow", "Turn the heater on"),
        ("Log on tomorrow", "Log on"),
        ("Drop by tomorrow", "Drop by"),
        ("Drop by at 3pm tomorrow", "Drop by"),
    ] {
        let t = read(input);
        assert_eq!((t.title.as_str(), t.due), (title, Some(day("2026-12-12"))), "{input}");
    }
    assert_eq!(read("Turn the amp on tonight").title, "Turn the amp on");
}

#[test]
fn what_led_to_a_date_leaves_no_loose_ends() {
    for (input, title) in [
        ("Dinner with Sam, tomorrow 7pm", "Dinner with Sam"),
        ("Dentist - tomorrow 3pm", "Dentist"),
        ("tomorrow 3pm - call Ana", "call Ana"),
        ("Call Ana! tomorrow", "Call Ana!"),
        ("Fix the e- tomorrow", "Fix the e-"),
    ] {
        assert_eq!(read(input).title, title, "{input}");
    }
    assert_eq!(read("a list:").title, "a list:", "nothing was read");
}

#[test]
fn a_long_paste_is_read_in_one_go() {
    for word in ["[[ ", "#ab ", "at 3 ", "every ", "friday and "] {
        let pasted = word.repeat(4000);
        assert!(!read(&pasted).title.is_empty(), "{word}");
    }
}

#[test]
fn a_typed_time_is_never_lost_on_the_way_to_a_todo() {
    use time::{FixedZones, Zone};
    let input = "Call Ana tomorrow at 3pm for 1h";
    let draft = read(input);
    let todo = |zone: &str| {
        let mut todo = draft.todo("t1", Instant(0), Creator::nobody(), &[]);
        draft.place(&mut todo, input, today(), &Zone::new(zone), &FixedZones);
        todo
    };
    let placed = todo("UTC").placed.unwrap();
    assert_eq!(
        (placed.start.local().to_string().as_str(), placed.length),
        ("2026-12-12T15:00", Duration::hours(1))
    );
    let unknown = todo("Mars/Olympus");
    assert_eq!((unknown.title.as_str(), unknown.placed), ("Call Ana at 3pm for 1h", None));
}
