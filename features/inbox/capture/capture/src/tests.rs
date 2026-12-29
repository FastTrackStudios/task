use alloc::{string::ToString, vec, vec::Vec};

use people::Person;

use super::*;

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn id(text: &str) -> CaptureId {
    CaptureId(text.to_string())
}

fn capture(name: &str, at: i64) -> Capture {
    Capture::new(
        name,
        &alloc::format!("words of {name}"),
        Source::Ui,
        Instant(at),
        Creator::new("user:1", "Ana"),
    )
}

fn add(capture: Capture) -> CaptureAction {
    CaptureAction::Add { capture }
}

fn run(list: &CaptureList, action: CaptureAction) -> CaptureList {
    list.apply(&action).expect("the action is allowed")
}

fn refused(list: &CaptureList, action: CaptureAction) -> CaptureError {
    list.apply(&action).expect_err("the action is refused")
}

// ── spaced repetition: old Task's schedule.rs tests, verbatim ───────────

#[test]
fn new_item_good_grows_by_base_ease() {
    // fresh item: interval 0 -> 1, ease 0 -> BASE_EASE(250).
    // Good on-time: (1 + 0) * 2.5 = 2.5 -> 3 (round half away from zero).
    let (i, e) = schedule(Response::Good, 0, 0, 0);
    assert_eq!(e, 250);
    assert_eq!(i, 3);
}

#[test]
fn easy_raises_ease_and_applies_bonus() {
    // interval 10, ease 250, on-time, Easy: e = 270; i = 10 * 2.7 * 1.3 = 35.1 -> 35.
    let (i, e) = schedule(Response::Easy, 10, 250, 0);
    assert_eq!(e, 270);
    assert_eq!(i, 35);
}

#[test]
fn hard_lowers_ease_floored_and_halves_interval() {
    // interval 10, ease 250, on-time, Hard: e = 230; i = max(1, 10 * 0.5) = 5.
    let (i, e) = schedule(Response::Hard, 10, 250, 0);
    assert_eq!(e, 230);
    assert_eq!(i, 5);
}

#[test]
fn hard_floors_ease_at_min() {
    let (_i, e) = schedule(Response::Hard, 10, MIN_EASE, 0);
    assert_eq!(e, MIN_EASE);
}

#[test]
fn interval_capped_at_max() {
    let (i, _e) = schedule(Response::Easy, MAX_INTERVAL, 300, 0);
    assert_eq!(i, MAX_INTERVAL);
}

#[test]
fn delay_folds_into_good() {
    // interval 10, ease 250, 4 days late, Good: i = (10 + 4/2) * 2.5 = 30.
    let (i, _e) = schedule(Response::Good, 10, 250, 4);
    assert_eq!(i, 30);
}

#[test]
fn review_sets_due_and_bumps_reviews() {
    let mut item = capture("id", 0);
    item.interval = 10;
    item.ease = 250;
    item.resurface_on = Some(day("2026-06-10"));
    let next = item.reviewed(Response::Good, day("2026-06-10"));
    assert_eq!(next.ease, 250);
    assert_eq!(next.interval, 25); // (10 + 0) * 2.5
    assert_eq!(next.reviews, 1);
    assert_eq!(next.resurface_on, Some(day("2026-07-05"))); // 2026-06-10 + 25 days
}

#[test]
fn a_hard_review_never_goes_under_one_day() {
    assert_eq!(schedule(Response::Hard, 1, 250, 0).0, 1);
    assert_eq!(schedule(Response::Hard, 0, 0, 0).0, 1);
}

// ── the due rule ────────────────────────────────────────────────────────

fn with(status: Status, resurface: Option<&str>) -> Capture {
    Capture {
        status,
        resurface_on: resurface.map(day),
        ..capture("x", 0)
    }
}

#[test]
fn review_queue_rule() {
    let today = day("2026-06-14");
    assert!(with(Status::Open, None).in_review_queue(today));
    assert!(with(Status::Open, Some("2026-06-10")).in_review_queue(today));
    assert!(
        with(Status::Open, Some("2026-06-14")).in_review_queue(today),
        "the day itself has come"
    );
    assert!(!with(Status::Open, Some("2026-06-20")).in_review_queue(today));
    assert!(!with(Status::Processed, None).in_review_queue(today));
    assert!(!with(Status::Archived, Some("2026-06-01")).in_review_queue(today));
}

#[test]
fn due_is_open_and_resurfaced_or_suggested() {
    let today = day("2026-06-14");
    assert!(with(Status::Suggested, None).is_due(today));
    assert!(
        with(Status::Suggested, Some("2026-07-01")).is_due(today),
        "a suggestion is due however it is dated"
    );
    assert!(!with(Status::Processed, None).is_due(today));
    assert!(!with(Status::Open, Some("2026-06-15")).is_due(today));
}

#[test]
fn the_queue_is_oldest_first_ties_by_id() {
    let list = CaptureList::from_captures([
        capture("b", 20),
        capture("c", 10),
        capture("a", 20),
        Capture {
            status: Status::Processed,
            ..capture("z", 1)
        },
    ]);
    let queue: Vec<_> = list
        .due_queue(day("2026-06-14"))
        .iter()
        .map(|capture| capture.id.0.clone())
        .collect();
    assert_eq!(queue, vec!["c", "a", "b"]);
}

#[test]
fn later_is_not_due_until_resurface_on() {
    let list = run(&CaptureList::new(), add(capture("a", 1)));
    let list = run(
        &list,
        CaptureAction::Later {
            id: id("a"),
            response: Response::Good,
            today: day("2026-06-14"),
        },
    );
    let snoozed = list.get(&id("a")).unwrap();
    assert_eq!(snoozed.status, Status::Open);
    assert_eq!(snoozed.resurface_on, Some(day("2026-06-17")), "the first Good is three days");
    assert!(list.due_queue(day("2026-06-16")).is_empty());
    assert_eq!(list.due_queue(day("2026-06-17")).len(), 1);
}

// ── the actions ─────────────────────────────────────────────────────────

#[test]
fn every_entry_point_writes_one_capture() {
    let mut list = CaptureList::new();
    for (n, source) in ["ui", "cli", "mcp", "watch", "email"].into_iter().enumerate() {
        let made = Capture::new(
            &alloc::format!("c{n}"),
            "call Sam",
            Source::parse(source),
            Instant(n as i64),
            Creator::nobody(),
        );
        list = run(&list, add(made));
    }
    assert_eq!(list.len(), 5);
    assert!(list.iter().all(|capture| capture.status == Status::Open && capture.into.is_none()));
    assert_eq!(list.due_queue(day("2026-06-14")).len(), 5, "and the count is the queue");
}

#[test]
fn source_is_kept() {
    assert_eq!(Source::parse("agent"), Source::Mcp, "an assistant says mcp, never agent");
    assert_eq!(Source::parse(" CLI "), Source::Cli);
    assert_eq!(Source::parse("Pco").as_str(), "pco");
    let json = serde_json::to_string(&Source::Email).unwrap();
    assert_eq!(json, "\"email\"");
    assert_eq!(serde_json::from_str::<Source>("\"watch\"").unwrap(), Source::Watch);
}

#[test]
fn the_words_are_kept_exactly() {
    let words = "  Call the tuner\nabout Thursday \n";
    let made = Capture::new("a", words, Source::Cli, Instant(1), Creator::nobody());
    let list = run(&CaptureList::new(), add(made));
    let list = run(
        &list,
        CaptureAction::Later {
            id: id("a"),
            response: Response::Easy,
            today: day("2026-06-14"),
        },
    );
    let list = run(
        &list,
        CaptureAction::Process {
            id: id("a"),
            into: Some(Became::Todo("t1".into())),
        },
    );
    assert_eq!(list.get(&id("a")).unwrap().words, words);
}

#[test]
fn processed_into_walks_back() {
    let list = CaptureList::from_captures([capture("a", 1), capture("b", 2)]);
    let list = run(
        &list,
        CaptureAction::Process {
            id: id("a"),
            into: Some(Became::Project("p1".into())),
        },
    );
    let list = run(&list, CaptureAction::Process { id: id("b"), into: None });
    assert_eq!(
        list.origin_of(&Became::Project("p1".into())).map(|capture| &capture.id),
        Some(&id("a"))
    );
    assert!(list.origin_of(&Became::Todo("none".into())).is_none());
    assert_eq!(list.get(&id("b")).unwrap().into, None, "done links nothing");
    assert!(!list.get(&id("a")).unwrap().is_due(day("2026-06-14")));
    assert_eq!(Became::parse("project:p1").to_string(), "project:p1");
    assert_eq!(Became::parse("Tasks/x.md"), Became::Other("Tasks/x.md".into()));
}

#[test]
fn a_suggestion_is_kept_or_accepted_in_passing() {
    let suggested = Capture {
        status: Status::Suggested,
        source: Source::Mcp,
        ..capture("s", 1)
    };
    let list = run(&CaptureList::new(), add(suggested));
    assert_eq!(
        run(&list, CaptureAction::Keep { id: id("s") }).get(&id("s")).unwrap().status,
        Status::Open
    );
    let later = run(
        &list,
        CaptureAction::Later {
            id: id("s"),
            response: Response::Easy,
            today: day("2026-06-14"),
        },
    );
    assert_eq!(later.get(&id("s")).unwrap().status, Status::Open, "any decision accepts it");
}

#[test]
fn keeping_a_suggestion_twice_leaves_an_ordinary_capture_and_is_no_error() {
    let suggested = Capture {
        source: Source::Mcp,
        ..capture("s", 1)
    }
    .suggested();
    let list = run(&CaptureList::new(), add(suggested));
    let kept = run(&list, CaptureAction::Keep { id: id("s") });
    assert_eq!(kept.get(&id("s")).unwrap().status, Status::Open);
    assert_eq!(
        run(&kept, CaptureAction::Keep { id: id("s") }),
        kept,
        "the second yes changes nothing"
    );
    // One decided since is not opened again by a late yes.
    let done = run(&kept, CaptureAction::Process { id: id("s"), into: None });
    assert_eq!(
        refused(&done, CaptureAction::Keep { id: id("s") }),
        CaptureError::NotWaiting {
            id: id("s"),
            status: Status::Processed
        }
    );
}

#[test]
fn asking_whether_a_capture_still_waits_changes_nothing_and_refuses_plainly() {
    let list = run(&CaptureList::new(), add(capture("a", 1)));
    assert_eq!(run(&list, CaptureAction::StillWaiting { id: id("a") }), list);
    let done = run(&list, CaptureAction::Process { id: id("a"), into: None });
    assert_eq!(
        refused(&done, CaptureAction::StillWaiting { id: id("a") }).to_string(),
        "this capture was already processed"
    );
    let put_away = run(&list, CaptureAction::Archive { id: id("a") });
    assert_eq!(
        refused(&put_away, CaptureAction::StillWaiting { id: id("a") }).to_string(),
        "this capture was already put away"
    );
    assert_eq!(
        refused(&CaptureList::new(), CaptureAction::StillWaiting { id: id("a") }),
        CaptureError::NoSuchCapture { id: id("a") }
    );
}

#[test]
fn what_is_written_beyond_the_first_line_is_read_apart_from_it() {
    let words = |words: &str| Capture::new("a", words, Source::Ui, Instant(1), Creator::nobody());
    assert_eq!(
        words("Dentist\n14 High St\nbring the x-rays \n").beyond_first_line(),
        "14 High St\nbring the x-rays"
    );
    assert_eq!(words("\n\n  Dentist \r\n\r\n14 High St").beyond_first_line(), "14 High St");
    assert_eq!(words("  Dentist\n").beyond_first_line(), "", "one line has nothing beyond it");
}

#[test]
fn put_writes_a_capture_back_exactly_and_recreates_a_deleted_one() {
    let before = capture("a", 1);
    let list = run(&CaptureList::new(), add(before.clone()));
    let list = run(
        &list,
        CaptureAction::Later {
            id: id("a"),
            response: Response::Good,
            today: day("2026-06-14"),
        },
    );
    let list = run(&list, CaptureAction::Put { capture: before.clone() });
    assert_eq!(list.get(&id("a")), Some(&before));
    let list = run(&list, CaptureAction::Delete { id: id("a") });
    assert!(list.is_empty());
    let list = run(&list, CaptureAction::Put { capture: before.clone() });
    assert_eq!(list.get(&id("a")), Some(&before));
}

#[test]
fn what_is_not_allowed_is_refused() {
    let list = run(&CaptureList::new(), add(capture("a", 1)));
    let done = run(&list, CaptureAction::Process { id: id("a"), into: None });
    assert_eq!(refused(&list, add(capture("a", 2))), CaptureError::Exists { id: id("a") });
    assert_eq!(
        refused(
            &list,
            add(Capture {
                words: " \n".into(),
                ..capture("b", 2)
            })
        ),
        CaptureError::EmptyWords
    );
    assert_eq!(refused(&list, add(capture("", 2))), CaptureError::NoId);
    assert_eq!(
        refused(
            &list,
            add(Capture {
                status: Status::Processed,
                ..capture("b", 2)
            })
        ),
        CaptureError::NotNew { status: Status::Processed }
    );
    assert_eq!(
        refused(&list, CaptureAction::Delete { id: id("zz") }),
        CaptureError::NoSuchCapture { id: id("zz") }
    );
    assert_eq!(
        refused(
            &done,
            CaptureAction::Edit {
                id: id("a"),
                words: "x".into()
            }
        ),
        CaptureError::NotWaiting {
            id: id("a"),
            status: Status::Processed
        }
    );
    assert_eq!(
        refused(
            &done,
            CaptureAction::Later {
                id: id("a"),
                response: Response::Good,
                today: day("2026-06-14")
            }
        ),
        CaptureError::NotWaiting {
            id: id("a"),
            status: Status::Processed
        }
    );
    assert_eq!(
        refused(
            &list,
            CaptureAction::Edit {
                id: id("a"),
                words: "".into()
            }
        ),
        CaptureError::EmptyWords
    );
}

#[test]
fn applying_never_changes_the_list_it_was_given() {
    let list = run(&CaptureList::new(), add(capture("a", 1)));
    let before = list.clone();
    let _ = list.apply(&CaptureAction::Process { id: id("a"), into: None });
    let _ = list.apply(&CaptureAction::Delete { id: id("zz") });
    assert_eq!(list, before);
}

// ── who made it ─────────────────────────────────────────────────────────

#[test]
fn the_creator_is_written_once_by_every_path() {
    let made = capture("a", 1);
    let list = run(&CaptureList::new(), add(made.clone()));
    // A stale copy, an upsert and an edit by someone else never change it.
    let stolen = Capture {
        creator: Creator::new("bot:9", "Helper"),
        ..made.clone()
    };
    let list = run(&list, CaptureAction::Put { capture: stolen });
    assert_eq!(list.get(&id("a")).unwrap().creator, Creator::new("user:1", "Ana"));
    let list = run(
        &list,
        CaptureAction::Edit {
            id: id("a"),
            words: "new words".into(),
        },
    );
    assert_eq!(list.get(&id("a")).unwrap().creator, Creator::new("user:1", "Ana"));
    // A copy that had no creator yet gets one the first time it is said.
    let anon = run(
        &CaptureList::new(),
        add(Capture {
            creator: Creator::nobody(),
            ..made.clone()
        }),
    );
    let said = run(&anon, CaptureAction::Put { capture: made });
    assert_eq!(said.get(&id("a")).unwrap().creator, Creator::new("user:1", "Ana"));
}

#[test]
fn creator_is_write_once_across_merge() {
    // Two devices start from the same capture. One stamps a creator, the other
    // two other stamps; messages arrive in any order, some lost and resent.
    let base = Capture {
        creator: Creator::nobody(),
        ..capture("a", 5)
    };
    let a = Capture {
        creator: Creator::new("user:2", "Bo"),
        ..base.clone()
    };
    let b = Capture {
        creator: Creator::new("user:1", "Ana"),
        words: base.words.clone(),
        ..base.clone()
    };
    let c = base.clone();
    let lists: Vec<CaptureList> = [a, b, c].into_iter().map(|capture| CaptureList::from_captures([capture])).collect();
    let orders: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let mut results = Vec::new();
    for order in orders {
        let mut seen = CaptureList::new();
        for index in order {
            seen = seen.merged_with(&lists[index]);
            seen = seen.merged_with(&lists[index]); // a resend changes nothing
        }
        results.push(seen);
    }
    assert!(results.windows(2).all(|pair| pair[0] == pair[1]), "every order converges");
    assert_eq!(results[0].get(&id("a")).unwrap().creator, Creator::new("user:1", "Ana"));
}

#[test]
fn concurrent_review_and_processing_converge() {
    let base = capture("a", 1);
    let reviewed = base.reviewed(Response::Good, day("2026-06-14"));
    let processed = Capture {
        status: Status::Processed,
        into: Some(Became::Todo("t".into())),
        ..base.clone()
    };
    assert_eq!(reviewed.merged_with(&processed), processed.merged_with(&reviewed));
    assert_eq!(reviewed.merged_with(&reviewed), reviewed);
}

// ── marks ───────────────────────────────────────────────────────────────

#[test]
fn marks_read_tags_and_contexts_not_numbers_or_emails() {
    assert_eq!(
        marks("Call Sam #music @phone about #12, mail a@b.com or see x#y"),
        vec![Mark::Tag("music".into()), Mark::Context("phone".into())]
    );
    assert_eq!(
        marks("(#planning) and @home."),
        vec![Mark::Tag("planning".into()), Mark::Context("home".into())]
    );
    assert_eq!(marks("# heading and @ alone"), Vec::<Mark>::new());
    assert_eq!(marks("#sub/tag-1"), vec![Mark::Tag("sub/tag-1".into())]);
}

#[test]
fn named_person_is_a_mark() {
    let sam = Person::named("Sam Rivera").unwrap();
    let found = marks("ask @sam about the amp");
    assert_eq!(found, vec![Mark::Context("sam".into())]);
    assert!(found[0].names(&sam));
    assert!(Mark::Context("SamRivera".into()).names(&sam));
    assert!(!Mark::Context("home".into()).names(&sam));
    assert!(!Mark::Tag("sam".into()).names(&sam));
}

// ── as data ─────────────────────────────────────────────────────────────

#[test]
fn an_action_is_json_a_person_or_a_program_can_send() {
    let action: CaptureAction =
        serde_json::from_str(r#"{"action": "later", "id": "a", "response": "good", "today": "2026-06-14"}"#).unwrap();
    assert_eq!(
        action,
        CaptureAction::Later {
            id: id("a"),
            response: Response::Good,
            today: day("2026-06-14")
        }
    );
    let json = serde_json::to_string(&capture("a", 1)).unwrap();
    assert_eq!(serde_json::from_str::<Capture>(&json).unwrap(), capture("a", 1));
    assert!(serde_json::to_string(&action_schema()).unwrap().contains("later"));
}
