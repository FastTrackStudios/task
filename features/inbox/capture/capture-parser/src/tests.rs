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
