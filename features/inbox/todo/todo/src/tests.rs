use alloc::{format, string::ToString, vec, vec::Vec};

use super::*;

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn todo(id: &str, title: &str) -> Todo {
    Todo::new(id, title, at("2026-12-01T09:00:00Z"))
}

fn tid(text: &str) -> TodoId {
    TodoId(text.to_string())
}

fn list_of(todos: impl IntoIterator<Item = Todo>) -> TodoList {
    todos.into_iter().fold(TodoList::new(), |list, todo| {
        list.apply(&TodoAction::Add { todo }).expect("it's added")
    })
}

fn run(list: &TodoList, action: TodoAction) -> TodoList {
    list.apply(&action).expect("it's allowed")
}

fn child(id: &str, parent: &str) -> Todo {
    Todo {
        parent: Some(tid(parent)),
        ..todo(id, id)
    }
}

fn status(list: &TodoList, id: &str) -> Status {
    list.get(&tid(id)).expect("it's there").status
}

fn repeating(id: &str, rule: &str, anchor: Anchor, due: &str) -> Todo {
    Todo {
        repeat: Some(Repeat::new(rule, anchor).unwrap()),
        due: Some(day(due)),
        ..todo(id, id)
    }
}

// ── fields ──────────────────────────────────────────────────────────────

/// `todo.fields`: every kept field of PARITY 4.2, and the new ones.
#[test]
fn new_todo_covers_every_kept_field() {
    let todo = Todo {
        id: tid("t1"),
        title: "Mix the chorus".into(),
        notes: "Brighter vocals".into(),
        status: Status::Waiting,
        priority: Priority::High,
        due: Some(day("2026-12-20")),
        scheduled: Some(day("2026-12-18")),
        placed: Some(Placed {
            start: time::Zoned::utc(at("2026-12-18T15:00:00Z")),
            length: Duration::hours(2),
        }),
        estimate: Some(Duration::minutes(90)),
        tags: ["mixing".to_string()].into(),
        contexts: ["studio".to_string()].into(),
        project: Some(ProjectId("p1".into())),
        parent: Some(tid("t0")),
        waiting: Some(Waiting {
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-10"),
        }),
        repeat: Some(Repeat::new("RRULE:FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled).unwrap()),
        completed: [day("2026-12-07")].into(),
        completed_on: Some(day("2026-12-07")),
        links: vec![Link::new("doc:chart1", "Know Me chart", "chart").unwrap()],
        links_added: [Link::new("doc:chart1", "Know Me chart", "chart").unwrap()].into(),
        links_removed: [Link::to("doc:old").unwrap()].into(),
        finished_turn: 3,
        reopened_turn: 4,
        creator: Creator::new("user:1", "Cody"),
        created: at("2026-12-01T09:00:00Z"),
    };
    let json = serde_json::to_string(&todo).unwrap();
    assert_eq!(serde_json::from_str::<Todo>(&json).unwrap(), todo);
    assert_eq!(
        todo.repeat.as_ref().unwrap().rule_text(),
        "FREQ=WEEKLY;BYDAY=MO",
        "the prefix is not kept"
    );
}

#[test]
fn status_parses_synonyms() {
    for (word, status) in [
        ("open", Status::Open),
        ("todo", Status::Open),
        ("none", Status::Open),
        ("doing", Status::Open),
        ("in-progress", Status::Open),
        ("blocked", Status::Waiting),
        ("Waiting", Status::Waiting),
        ("completed", Status::Done),
        ("shipped", Status::Done),
        ("canceled", Status::Cancelled),
        ("abandoned", Status::Cancelled),
        ("archived", Status::Cancelled),
    ] {
        assert_eq!(Status::parse(word), Some(status), "{word}");
    }
    assert_eq!(Status::parse("someday"), None);
}

#[test]
fn terminal_set_is_one_function() {
    assert!(Status::Done.is_terminal() && Status::Cancelled.is_terminal());
    assert!(!Status::Open.is_terminal() && !Status::Waiting.is_terminal());
}

#[test]
fn priority_parses_aliases() {
    for (word, priority) in [
        ("medium", Priority::Normal),
        ("med", Priority::Normal),
        ("urgent", Priority::Critical),
        ("p1", Priority::High),
        ("LOW", Priority::Low),
        ("none", Priority::None),
    ] {
        assert_eq!(Priority::parse(word), Some(priority), "{word}");
    }
    assert_eq!(Priority::parse("whenever"), None);
    assert_eq!(Priority::default(), Priority::Normal);
}

#[test]
fn priority_rank_order() {
    let mut all = [Priority::None, Priority::Normal, Priority::Critical, Priority::Low, Priority::High];
    all.sort_by_key(|priority| priority.rank());
    assert_eq!(
        all,
        [Priority::Critical, Priority::High, Priority::Normal, Priority::Low, Priority::None]
    );
}

/// Old `due_counts_due_or_scheduled_by_date_prefix`.
#[test]
fn due_counts_due_or_scheduled_by_date_prefix() {
    let mut task = todo("a", "a");
    task.due = Some(day("2026-10-19"));
    assert!(task.is_due_by(day("2026-10-20")) && task.is_due_by(day("2026-10-19")));
    assert!(!task.is_due_by(day("2026-10-18")));
    let mut soft = todo("b", "b");
    soft.scheduled = Some(day("2026-10-01"));
    assert!(!soft.is_due_by(day("2026-10-20")), "scheduled is a plan, not a deadline");
    assert!(soft.is_due_or_scheduled_by(day("2026-10-20")), "unless the question asks for it");
}

#[test]
fn where_or_when_makes_a_next_action() {
    let vague = todo("a", "Someday: learn the cello");
    assert!(!vague.is_next_action(false));
    assert!(vague.is_next_action(true), "already moving");
    assert!(
        Todo {
            due: Some(day("2026-12-12")),
            ..vague.clone()
        }
        .is_next_action(false)
    );
    assert!(
        Todo {
            contexts: ["@studio".to_string()].into(),
            ..vague
        }
        .is_next_action(false)
    );
}

// ── adding, editing and refusing ────────────────────────────────────────

#[test]
fn empty_title_is_refused() {
    let list = TodoList::new();
    assert_eq!(list.apply(&TodoAction::Add { todo: todo("a", "  ") }), Err(TodoError::EmptyTitle));
    let list = list_of([todo("a", "A")]);
    assert_eq!(
        list.apply(&TodoAction::SetTitle {
            id: tid("a"),
            title: "".into()
        }),
        Err(TodoError::EmptyTitle)
    );
    assert_eq!(
        run(
            &list,
            TodoAction::SetTitle {
                id: tid("a"),
                title: " Better ".into()
            }
        )
        .get(&tid("a"))
        .unwrap()
        .title,
        "Better"
    );
}

#[test]
fn same_title_makes_two_todos() {
    let list = list_of([todo("a", "Buy milk"), todo("b", "Buy milk")]);
    assert_eq!(list.len(), 2);
    assert_eq!(
        list.apply(&TodoAction::Add { todo: todo("a", "Again") }),
        Err(TodoError::Exists { id: tid("a") }),
        "the id is what must be unique"
    );
}

#[test]
fn processed_todo_appears_on_the_list() {
    let list = list_of([todo("a", "Call the tuner")]);
    assert_eq!(
        list.query(&Filter {
            open_only: true,
            ..Filter::default()
        })
        .len(),
        1
    );
}

#[test]
fn creator_is_written_once() {
    let mine = Todo {
        creator: Creator::new("user:1", "Cody"),
        ..todo("a", "A")
    };
    let list = list_of([mine]);
    // A stale copy, an upsert, a replace by an assistant: none takes the credit.
    let stolen = Todo {
        creator: Creator::new("bot:9", "Hermes"),
        created: at("2030-01-01T00:00:00Z"),
        title: "A, edited".into(),
        ..todo("a", "A")
    };
    let after = run(&list, TodoAction::Replace { todo: stolen });
    let kept = after.get(&tid("a")).unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.creator.clone(), kept.created),
        ("A, edited", Creator::new("user:1", "Cody"), at("2026-12-01T09:00:00Z"))
    );
    // The first writer of an unsigned one is its creator.
    let unsigned = list_of([todo("b", "B")]);
    let signed = run(
        &unsigned,
        TodoAction::Replace {
            todo: Todo {
                creator: Creator::new("bot:9", "Hermes"),
                ..todo("b", "B")
            },
        },
    );
    assert_eq!(signed.get(&tid("b")).unwrap().creator, Creator::new("bot:9", "Hermes"));
}

#[test]
fn every_simple_edit_changes_only_its_field() {
    let list = list_of([todo("a", "A")]);
    let edits = [
        TodoAction::SetNotes {
            id: tid("a"),
            notes: "n".into(),
            was: None,
        },
        TodoAction::SetPriority {
            id: tid("a"),
            priority: Priority::Critical,
        },
        TodoAction::SetDue {
            id: tid("a"),
            due: Some(day("2026-12-24")),
        },
        TodoAction::SetScheduled {
            id: tid("a"),
            scheduled: Some(day("2026-12-20")),
        },
        TodoAction::SetEstimate {
            id: tid("a"),
            estimate: Some(Duration::minutes(30)),
        },
        TodoAction::SetTag {
            id: tid("a"),
            tag: "#errands".into(),
            on: true,
        },
        TodoAction::SetContext {
            id: tid("a"),
            context: "studio".into(),
            on: true,
        },
        TodoAction::SetProject {
            id: tid("a"),
            project: Some(ProjectId("p1".into())),
        },
        TodoAction::SetLink {
            id: tid("a"),
            link: Link::to("doc:x").unwrap(),
            on: true,
        },
        TodoAction::Place {
            id: tid("a"),
            placed: Some(Placed {
                start: time::Zoned::utc(Instant(0)),
                length: Duration::hours(1),
            }),
        },
    ];
    let mut now = list;
    for edit in edits {
        let before = now.get(&tid("a")).unwrap().clone();
        now = run(&now, edit);
        assert_ne!(*now.get(&tid("a")).unwrap(), before);
        assert_eq!(now.get(&tid("a")).unwrap().title, "A");
    }
    let done = now.get(&tid("a")).unwrap();
    assert_eq!(
        (
            done.tags.iter().next().map(String::as_str),
            done.contexts.iter().next().map(String::as_str)
        ),
        (Some("errands"), Some("studio"))
    );
    // And back out.
    let undone = run(
        &run(
            &now,
            TodoAction::SetTag {
                id: tid("a"),
                tag: "errands".into(),
                on: false,
            },
        ),
        TodoAction::SetLink {
            id: tid("a"),
            link: Link::to("doc:x").unwrap(),
            on: false,
        },
    );
    assert!(undone.get(&tid("a")).unwrap().tags.is_empty() && undone.get(&tid("a")).unwrap().links.is_empty());
    assert_eq!(
        list_of([todo("z", "Z")]).apply(&TodoAction::Place {
            id: tid("z"),
            placed: Some(Placed {
                start: time::Zoned::utc(Instant(0)),
                length: Duration::ZERO
            })
        }),
        Err(TodoError::EmptySlot)
    );
    assert_eq!(
        undone.apply(&TodoAction::SetTag {
            id: tid("a"),
            tag: " # ".into(),
            on: true
        }),
        Err(TodoError::Empty { what: "tag".into() })
    );
    assert_eq!(
        undone.apply(&TodoAction::SetNotes {
            id: tid("nope"),
            notes: "".into(),
            was: None,
        }),
        Err(TodoError::NoSuchTodo { id: tid("nope") })
    );
}

#[test]
fn belongs_to_project_by_id() {
    let list = list_of([
        Todo {
            project: Some(ProjectId("p1".into())),
            ..todo("a", "A")
        },
        todo("b", "B"),
        Todo {
            project: Some(ProjectId("p2".into())),
            ..todo("c", "C")
        },
    ]);
    let found = list.query(&Filter {
        project: Some(ProjectId("p1".into())),
        ..Filter::default()
    });
    assert_eq!(found.iter().map(|todo| todo.id.0.as_str()).collect::<Vec<_>>(), ["a"]);
}

#[test]
fn filter_by_project_status_open_due() {
    let mut a = todo("a", "A");
    a.due = Some(day("2026-12-01"));
    let mut b = todo("b", "B");
    b.created = at("2026-12-02T09:00:00Z");
    b.scheduled = Some(day("2026-12-05"));
    let c = todo("c", "C");
    let list = run(
        &list_of([a, b, c]),
        TodoAction::Complete {
            id: tid("c"),
            on: day("2026-12-03"),
        },
    );
    let ids = |filter: Filter| list.query(&filter).iter().map(|todo| todo.id.0.clone()).collect::<Vec<_>>();
    assert_eq!(
        ids(Filter {
            open_only: true,
            ..Filter::default()
        }),
        ["a", "b"]
    );
    assert_eq!(
        ids(Filter {
            status: Some(Status::Done),
            ..Filter::default()
        }),
        ["c"]
    );
    assert_eq!(
        ids(Filter {
            open_only: true,
            due_on_or_before: Some(day("2026-12-03")),
            ..Filter::default()
        }),
        ["a"]
    );
    assert_eq!(
        ids(Filter {
            open_only: true,
            due_on_or_before: Some(day("2026-12-05")),
            ..Filter::default()
        }),
        ["a", "b"]
    );
    // limit and offset page the same stable order.
    assert_eq!(
        ids(Filter {
            limit: Some(1),
            offset: 1,
            ..Filter::default()
        }),
        ["c"]
    );
    assert_eq!(
        ids(Filter {
            offset: 5,
            ..Filter::default()
        }),
        Vec::<String>::new()
    );
}

// ── waiting ─────────────────────────────────────────────────────────────

#[test]
fn waiting_has_person_and_asked_date() {
    let list = list_of([todo("a", "Get the contract signed")]);
    let sam = Person::contact(people::ContactKey::parse("doc:sam").unwrap(), "Sam").unwrap();
    let waiting = run(
        &list,
        TodoAction::WaitOn {
            id: tid("a"),
            person: sam.clone(),
            asked_on: day("2026-12-01"),
        },
    );
    let one = waiting.get(&tid("a")).unwrap();
    assert_eq!(one.status, Status::Waiting);
    assert_eq!(
        one.waiting,
        Some(Waiting {
            person: sam,
            asked_on: day("2026-12-01")
        })
    );
    assert_eq!(one.waiting.as_ref().unwrap().days(day("2026-12-11")), 10);
    assert_eq!(one.waiting.as_ref().unwrap().days(day("2026-11-01")), 0, "never negative");
    let back = run(&waiting, TodoAction::StopWaiting { id: tid("a") });
    assert_eq!(
        (back.get(&tid("a")).unwrap().status, back.get(&tid("a")).unwrap().waiting.clone()),
        (Status::Open, None)
    );
    assert_eq!(
        back.apply(&TodoAction::StopWaiting { id: tid("a") }),
        Err(TodoError::NotWaiting { id: tid("a") })
    );
    // Finishing it ends the wait.
    let done = run(
        &waiting,
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(
        (done.get(&tid("a")).unwrap().status, done.get(&tid("a")).unwrap().waiting.clone()),
        (Status::Done, None)
    );
    assert_eq!(
        done.apply(&TodoAction::WaitOn {
            id: tid("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-11")
        }),
        Err(TodoError::FinishedCantWait { id: tid("a") })
    );
    // A to-do is waiting exactly when it says on whom.
    let mismatch = Todo {
        status: Status::Waiting,
        ..todo("b", "B")
    };
    assert_eq!(
        list.apply(&TodoAction::Add { todo: mismatch }),
        Err(TodoError::WaitingMismatch { id: tid("b") })
    );
}

// ── completing, reopening, the checkbox ─────────────────────────────────

#[test]
fn click_completes_and_reopens() {
    let list = list_of([todo("a", "A")]);
    let done = run(&list, click(list.get(&tid("a")).unwrap(), day("2026-12-11")));
    assert_eq!(
        (status(&done, "a"), done.get(&tid("a")).unwrap().completed_on),
        (Status::Done, Some(day("2026-12-11")))
    );
    let open = run(&done, click(done.get(&tid("a")).unwrap(), day("2026-12-12")));
    assert_eq!(
        (status(&open, "a"), open.get(&tid("a")).unwrap().completed_on),
        (Status::Open, None)
    );
    // Waiting is not special to the checkbox.
    let waiting = run(
        &list,
        TodoAction::WaitOn {
            id: tid("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        },
    );
    assert!(matches!(
        click(waiting.get(&tid("a")).unwrap(), day("2026-12-11")),
        TodoAction::Complete { .. }
    ));
    assert_eq!(
        list.apply(&TodoAction::Reopen { id: tid("a") }),
        Err(TodoError::NotFinished { id: tid("a") })
    );
    assert_eq!(
        done.apply(&TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11")
        }),
        Err(TodoError::AlreadyFinished { id: tid("a") })
    );
    assert_eq!(
        done.apply(&TodoAction::Cancel { id: tid("a") }),
        Err(TodoError::AlreadyFinished { id: tid("a") })
    );
}

// ── subtasks: old relations.rs tests, ported ───────────────────────────

#[test]
fn last_child_done_completes_parent() {
    let list = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(status(&list, "p"), Status::Open, "a alone done, b still open: nothing");
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("b"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(status(&list, "p"), Status::Done);
    assert_eq!(list.get(&tid("p")).unwrap().completed_on, Some(day("2026-12-11")));
}

#[test]
fn parent_done_completes_open_children_only() {
    let list = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let list = run(&list, TodoAction::Cancel { id: tid("a") });
    let list = run(&list, TodoAction::Cancel { id: tid("p") });
    assert_eq!(
        (status(&list, "a"), status(&list, "b")),
        (Status::Cancelled, Status::Cancelled),
        "cancelled propagates as cancelled"
    );
    let list = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
    );
    let list = run(&list, TodoAction::Cancel { id: tid("b") });
    assert_eq!(status(&list, "p"), Status::Done, "every child is finished, one way or the other");
    let list = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("p"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!((status(&list, "a"), status(&list, "b")), (Status::Done, Status::Done));
}

#[test]
fn reopening_child_reopens_done_parent_but_not_vice_versa() {
    let list = list_of([todo("p", "p"), child("a", "p")]);
    let done = run(
        &list,
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(status(&done, "p"), Status::Done);
    let reopened = run(&done, TodoAction::Reopen { id: tid("a") });
    assert_eq!((status(&reopened, "p"), status(&reopened, "a")), (Status::Open, Status::Open));
    // Reopening the parent leaves children alone.
    let parent_reopened = run(&done, TodoAction::Reopen { id: tid("p") });
    assert_eq!(
        (status(&parent_reopened, "p"), status(&parent_reopened, "a")),
        (Status::Open, Status::Done)
    );
}

#[test]
fn cascade_reaches_every_level() {
    let list = list_of([todo("g", "g"), child("p", "g"), child("a", "p")]);
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(
        (status(&list, "p"), status(&list, "g")),
        (Status::Done, Status::Done),
        "one hop per step, all the way up"
    );
    let list = run(&list, TodoAction::Reopen { id: tid("a") });
    assert_eq!((status(&list, "p"), status(&list, "g")), (Status::Open, Status::Open));
}

#[test]
fn a_subtask_can_only_hang_from_a_real_parent_and_never_in_a_loop() {
    let list = list_of([todo("a", "a"), child("b", "a")]);
    assert_eq!(
        list.apply(&TodoAction::SetParent {
            id: tid("a"),
            parent: Some(tid("b"))
        }),
        Err(TodoError::Cycle {
            id: tid("a"),
            parent: tid("b")
        })
    );
    assert_eq!(
        list.apply(&TodoAction::SetParent {
            id: tid("a"),
            parent: Some(tid("a"))
        }),
        Err(TodoError::Cycle {
            id: tid("a"),
            parent: tid("a")
        })
    );
    assert_eq!(
        list.apply(&TodoAction::SetParent {
            id: tid("a"),
            parent: Some(tid("zz"))
        }),
        Err(TodoError::NoSuchParent {
            id: tid("a"),
            parent: tid("zz")
        })
    );
    assert_eq!(
        list.apply(&TodoAction::Add { todo: child("c", "zz") }),
        Err(TodoError::NoSuchParent {
            id: tid("c"),
            parent: tid("zz")
        })
    );
    // Deleting a parent leaves its subtasks as roots.
    let orphaned = run(&list, TodoAction::Delete { id: tid("a") });
    assert_eq!(orphaned.get(&tid("b")).unwrap().parent, None);
    // Moving an open child under a finished parent reopens the parent.
    let list = run(
        &list_of([todo("p", "p"), todo("x", "x")]),
        TodoAction::Complete {
            id: tid("p"),
            on: day("2026-12-11"),
        },
    );
    let list = run(
        &list,
        TodoAction::SetParent {
            id: tid("x"),
            parent: Some(tid("p")),
        },
    );
    assert_eq!(status(&list, "p"), Status::Open);
}

/// Old `children_follow_their_parent_and_orphans_stay_roots`.
#[test]
fn children_follow_their_parent_and_orphans_stay_roots() {
    // (id, parent, label)
    let rows = vec![
        (3, Some(1), "a-kid-1"),
        (2, None, "b"),
        (1, None, "a"),
        (4, Some(99), "orphan"),
        (5, Some(1), "a-kid-2"),
    ];
    let out = arrange_families(rows, |row| row.0, |row| row.1);
    let view: Vec<(u8, &str)> = out.iter().map(|(depth, row)| (*depth, row.2)).collect();
    assert_eq!(view, vec![(0, "b"), (0, "a"), (1, "a-kid-1"), (1, "a-kid-2"), (0, "orphan")]);
}

#[test]
fn a_subtask_of_a_subtask_is_shown_under_it() {
    let rows = vec![
        ("bass", Some("song")),
        ("song", Some("album")),
        ("album", None),
        ("mix", Some("song")),
    ];
    let out = arrange_families(rows, |row| row.0, |row| row.1);
    let view: Vec<(u8, &str)> = out.iter().map(|(depth, row)| (*depth, row.0)).collect();
    assert_eq!(view, vec![(0, "album"), (1, "song"), (2, "bass"), (2, "mix")]);
}

#[test]
fn rows_in_a_loop_of_parents_are_each_shown_once() {
    let rows = vec![
        ("a", Some("b")),
        ("b", Some("a")),
        ("under a", Some("a")),
        ("self", Some("self")),
        ("other", None),
    ];
    let out = arrange_families(rows, |row| row.0, |row| row.1);
    let mut names: Vec<&str> = out.iter().map(|(_, row)| row.0).collect();
    names.sort_unstable();
    assert_eq!(names, ["a", "b", "other", "self", "under a"]);
}

// ── recurrence: the roll-forward ────────────────────────────────────────

#[test]
fn recurring_todo_round_trips() {
    let weekly = repeating("r", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-12-07");
    let json = serde_json::to_string(&weekly).unwrap();
    assert_eq!(serde_json::from_str::<Todo>(&json).unwrap(), weekly);
    assert!(
        Repeat::new("FREQ=HOURLY", Anchor::Scheduled).is_err(),
        "a rule it can't expand is not a repeat"
    );
    assert!(matches!(
        Repeat::new("nonsense", Anchor::Scheduled),
        Err(TodoError::BadRepeat { .. })
    ));
}

/// The decision old Task never made: completing a repeating to-do records
/// that occurrence and moves it to the next, open again.
#[test]
fn recurring_todo_next_occurrence_after_complete() {
    let list = list_of([repeating("r", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-12-07")]);
    let rolled = run(
        &list,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    let one = rolled.get(&tid("r")).unwrap();
    assert_eq!((one.status, one.due), (Status::Open, Some(day("2026-12-14"))));
    assert_eq!(one.completed.iter().copied().collect::<Vec<_>>(), [day("2026-12-07")]);
    assert_eq!(one.completed_on, Some(day("2026-12-07")));
    // Again: the history grows, the date moves on.
    let again = run(
        &rolled,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-14"),
        },
    );
    assert_eq!(again.get(&tid("r")).unwrap().due, Some(day("2026-12-21")));
    assert_eq!(again.get(&tid("r")).unwrap().completed.len(), 2);
}

#[test]
fn a_scheduled_repeat_skips_what_was_missed_instead_of_piling_up() {
    let list = list_of([repeating("r", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-11-23")]);
    // Three Mondays late: the next one is the Monday coming, not the next missed one.
    let rolled = run(
        &list,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-11"),
        },
    );
    let one = rolled.get(&tid("r")).unwrap();
    assert_eq!(one.due, Some(day("2026-12-14")));
    assert_eq!(
        one.completed.iter().copied().collect::<Vec<_>>(),
        [day("2026-11-23")],
        "the occurrence that was finished"
    );
    // Done early: still the one after the date it was for.
    let early = run(
        &list_of([repeating("r", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-12-14")]),
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(early.get(&tid("r")).unwrap().due, Some(day("2026-12-21")));
}

#[test]
fn a_completion_repeat_counts_from_when_it_was_done() {
    let list = list_of([repeating("r", "FREQ=WEEKLY;INTERVAL=2", Anchor::Completion, "2026-12-01")]);
    let rolled = run(
        &list,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(
        rolled.get(&tid("r")).unwrap().due,
        Some(day("2026-12-25")),
        "two weeks after I did it, not after it was due"
    );
    let daily = run(
        &list_of([repeating("d", "FREQ=DAILY", Anchor::Completion, "2026-12-01")]),
        TodoAction::Complete {
            id: tid("d"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(daily.get(&tid("d")).unwrap().due, Some(day("2026-12-12")));
}

#[test]
fn a_repeat_that_runs_out_finishes() {
    // Two Mondays, then no more: the second completion is the last.
    let list = list_of([repeating("r", "FREQ=WEEKLY;BYDAY=MO;COUNT=2", Anchor::Scheduled, "2026-12-07")]);
    let first = run(
        &list,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    assert_eq!(
        (status(&first, "r"), first.get(&tid("r")).unwrap().due),
        (Status::Open, Some(day("2026-12-14")))
    );
    let last = run(
        &first,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-14"),
        },
    );
    assert_eq!(status(&last, "r"), Status::Done, "no next date: it is done for good");
    assert_eq!(last.get(&tid("r")).unwrap().completed.len(), 2);
    let until = run(
        &list_of([repeating("e", "FREQ=DAILY;UNTIL=20261211", Anchor::Scheduled, "2026-12-11")]),
        TodoAction::Complete {
            id: tid("e"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(status(&until, "e"), Status::Done);
}

#[test]
fn rolling_forward_moves_the_plan_with_it_and_clears_the_slot() {
    let mut weekly = repeating("r", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-12-07");
    weekly.scheduled = Some(day("2026-12-05"));
    weekly.placed = Some(Placed {
        start: time::Zoned::utc(at("2026-12-07T15:00:00Z")),
        length: Duration::hours(1),
    });
    weekly.waiting = Some(Waiting {
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-12-01"),
    });
    weekly.status = Status::Waiting;
    let rolled = run(
        &list_of([weekly]),
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    let one = rolled.get(&tid("r")).unwrap();
    assert_eq!(
        (one.due, one.scheduled),
        (Some(day("2026-12-14")), Some(day("2026-12-12"))),
        "the plan stays a week ahead of the deadline"
    );
    assert_eq!((one.placed.clone(), one.waiting.clone(), one.status), (None, None, Status::Open));
    // With no date at all it gets one, so the next occurrence surfaces.
    let bare = Todo {
        repeat: Some(Repeat::new("FREQ=DAILY", Anchor::Completion).unwrap()),
        ..todo("b", "b")
    };
    let rolled = run(
        &list_of([bare]),
        TodoAction::Complete {
            id: tid("b"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(rolled.get(&tid("b")).unwrap().due, Some(day("2026-12-12")));
}

#[test]
fn a_repeating_parent_resets_its_checklist_and_isnt_finished_by_it() {
    let parent = repeating("p", "FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled, "2026-12-07");
    let list = list_of([parent, child("a", "p"), child("b", "p")]);
    // Finishing every subtask does not finish a repeating parent.
    let list = run(
        &run(
            &list,
            TodoAction::Complete {
                id: tid("a"),
                on: day("2026-12-07"),
            },
        ),
        TodoAction::Complete {
            id: tid("b"),
            on: day("2026-12-07"),
        },
    );
    assert_eq!(status(&list, "p"), Status::Open);
    // Finishing the parent rolls it forward and the checklist starts again.
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("p"),
            on: day("2026-12-07"),
        },
    );
    assert_eq!(list.get(&tid("p")).unwrap().due, Some(day("2026-12-14")));
    assert_eq!((status(&list, "a"), status(&list, "b")), (Status::Open, Status::Open));
}

#[test]
fn a_cancelled_repeat_stops_repeating() {
    let list = run(
        &list_of([repeating("r", "FREQ=DAILY", Anchor::Scheduled, "2026-12-11")]),
        TodoAction::Cancel { id: tid("r") },
    );
    assert_eq!(status(&list, "r"), Status::Cancelled);
}

#[test]
fn the_service_and_its_schema_exist() {
    let _ = action_schema();
    let fake = FakeTodos::new();
    fake.on_list(TodoList::new);
    assert!(fake.list().is_empty());
}

// ── recurrence: months, counts, and taking one back ─────────────────────

/// The due date after a to-do repeating by `rule`, counted from when it was
/// done, is done on `on`; none when that was the last.
fn next_from_completion(rule: &str, on: &str) -> Option<Date> {
    let list = run(
        &list_of([repeating("r", rule, Anchor::Completion, "2026-12-01")]),
        TodoAction::Complete { id: tid("r"), on: day(on) },
    );
    let one = list.get(&tid("r")).unwrap();
    one.is_open().then_some(one.due).flatten()
}

#[test]
fn every_month_done_on_the_31st_comes_back_next_month() {
    assert_eq!(next_from_completion("FREQ=MONTHLY", "2027-01-31"), Some(day("2027-02-28")));
    assert_eq!(next_from_completion("FREQ=MONTHLY", "2027-01-15"), Some(day("2027-02-15")));
    assert_eq!(next_from_completion("FREQ=MONTHLY", "2027-03-31"), Some(day("2027-04-30")));
    assert_eq!(
        next_from_completion("FREQ=MONTHLY;INTERVAL=2", "2026-12-31"),
        Some(day("2027-02-28"))
    );
    assert_eq!(next_from_completion("FREQ=YEARLY", "2028-02-29"), Some(day("2029-02-28")));
    // A rule that names its days still means those days.
    assert_eq!(
        next_from_completion("FREQ=MONTHLY;BYMONTHDAY=31", "2027-01-31"),
        Some(day("2027-03-31"))
    );
    // And it still ends when it says so.
    assert_eq!(next_from_completion("FREQ=MONTHLY;UNTIL=20270227", "2027-01-31"), None);
    assert_eq!(next_from_completion("FREQ=MONTHLY;COUNT=1", "2027-01-31"), None);
}

#[test]
fn a_counted_repeat_ends_on_its_last_date_however_late_one_was_done() {
    let done_late = |rule: &str| {
        run(
            &list_of([repeating("r", rule, Anchor::Scheduled, "2026-11-23")]),
            TodoAction::Complete {
                id: tid("r"),
                on: day("2026-12-11"),
            },
        )
    };
    // Mondays 11-23, 11-30 and 12-07: all past.
    assert_eq!(status(&done_late("FREQ=WEEKLY;COUNT=3"), "r"), Status::Done);
    // Two more, 12-14 and 12-21, and not five from today.
    let mut list = done_late("FREQ=WEEKLY;COUNT=5");
    for due in ["2026-12-14", "2026-12-21"] {
        assert_eq!(list.get(&tid("r")).unwrap().due, Some(day(due)));
        list = run(
            &list,
            TodoAction::Complete {
                id: tid("r"),
                on: day(due),
            },
        );
    }
    assert_eq!(status(&list, "r"), Status::Done);
}

#[test]
fn reopening_a_repeating_to_do_takes_back_the_last_time_it_was_done() {
    let mut weekly = repeating("r", "FREQ=WEEKLY;COUNT=9", Anchor::Scheduled, "2026-12-07");
    weekly.scheduled = Some(day("2026-12-05"));
    let start = list_of([weekly]);
    let complete = |on: &str| TodoAction::Complete { id: tid("r"), on: day(on) };
    let once = run(&start, complete("2026-12-07"));
    let twice = run(&once, complete("2026-12-14"));
    let back = run(&twice, TodoAction::Reopen { id: tid("r") });
    let one = back.get(&tid("r")).unwrap();
    assert_eq!((one.due, one.scheduled), (Some(day("2026-12-14")), Some(day("2026-12-12"))));
    assert_eq!(
        one.completed,
        BTreeSet::from([day("2026-12-07")]),
        "the week before still counts as done"
    );
    assert_eq!(
        one.repeat,
        once.get(&tid("r")).unwrap().repeat,
        "and there are as many to go as before it"
    );
    let first = run(&back, TodoAction::Reopen { id: tid("r") });
    assert_eq!(first.get(&tid("r")).unwrap().due, Some(day("2026-12-07")));
    assert_eq!(
        first.apply(&TodoAction::Reopen { id: tid("r") }),
        Err(TodoError::NotFinished { id: tid("r") }),
        "it was never done before that"
    );
}

#[test]
fn a_date_a_person_sets_is_asked_for_though_it_was_done() {
    let list = list_of([repeating("r", "FREQ=WEEKLY", Anchor::Scheduled, "2026-12-07")]);
    let done = run(
        &list,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    let again = run(
        &done,
        TodoAction::SetDue {
            id: tid("r"),
            due: Some(day("2026-12-07")),
        },
    );
    let one = again.get(&tid("r")).unwrap();
    assert_eq!((one.due, one.completed.len()), (Some(day("2026-12-07")), 0));
    // A repeat that ran out is open on its last date again.
    let last = list_of([repeating("e", "FREQ=DAILY;COUNT=1", Anchor::Scheduled, "2026-12-11")]);
    let last = run(
        &last,
        TodoAction::Complete {
            id: tid("e"),
            on: day("2026-12-11"),
        },
    );
    let open = run(&last, TodoAction::Reopen { id: tid("e") });
    assert_eq!(
        (status(&open, "e"), open.get(&tid("e")).unwrap().due),
        (Status::Open, Some(day("2026-12-11")))
    );
}

#[test]
fn a_new_round_opens_the_whole_checklist_but_not_what_was_cancelled() {
    let weekly = repeating("p", "FREQ=WEEKLY", Anchor::Scheduled, "2026-12-07");
    let list = list_of([
        weekly,
        child("a", "p"),
        child("under a", "a"),
        child("off", "p"),
        child("under off", "off"),
    ]);
    let complete = |id: &str| TodoAction::Complete {
        id: tid(id),
        on: day("2026-12-07"),
    };
    let list = run(&list, complete("under a"));
    let list = run(&list, complete("under off"));
    let list = run(
        &run(&list, TodoAction::Reopen { id: tid("off") }),
        TodoAction::Cancel { id: tid("off") },
    );
    assert_eq!((status(&list, "a"), status(&list, "off")), (Status::Done, Status::Cancelled));
    let list = run(&list, complete("p"));
    assert_eq!((status(&list, "a"), status(&list, "under a")), (Status::Open, Status::Open));
    assert_eq!(
        (status(&list, "off"), status(&list, "under off")),
        (Status::Cancelled, Status::Done)
    );
}

// ── contexts, links, a time slot ────────────────────────────────────────

#[test]
fn a_context_is_one_context_however_it_is_written() {
    let stored = TodoList::from_todos([
        Todo {
            contexts: ["@home".to_string(), "Home".to_string(), "home".to_string(), "@".to_string()].into(),
            ..todo("old", "from an older app")
        },
        todo("new", "new"),
    ]);
    let words = |list: &TodoList, id: &str| list.get(&tid(id)).unwrap().contexts.iter().cloned().collect::<Vec<_>>();
    assert_eq!(words(&stored.settled(), "old"), ["home"]);
    let set = |id: &str, context: &str, on: bool| TodoAction::SetContext {
        id: tid(id),
        context: context.into(),
        on,
    };
    let list = run(&run(&stored, set("new", " @phone ", true)), set("new", "Phone", true));
    assert_eq!(words(&list, "new"), ["phone"]);
    assert!(words(&run(&list, set("old", "@HOME", false)), "old").is_empty());
    // One that comes with the to-do is spelled the same way.
    let added = run(
        &list,
        TodoAction::Add {
            todo: Todo {
                contexts: ["@Studio".to_string()].into(),
                ..todo("s", "s")
            },
        },
    );
    assert_eq!(words(&added, "s"), ["Studio"]);
}

#[test]
fn a_slot_is_as_long_as_the_to_do_should_take() {
    let start = time::Zoned::utc(at("2026-12-18T15:00:00Z"));
    let mut mix = todo("a", "Mix chorus");
    assert_eq!(mix.slot_at(start.clone()).length, Duration::minutes(30));
    mix.estimate = Some(Duration::hours(2));
    assert_eq!(mix.slot_at(start).length, Duration::hours(2));
}

#[test]
fn what_has_no_slot_yet_is_offered_soonest_due_first_then_what_has_no_date() {
    let due = |id: &str, on: &str| Todo {
        due: Some(day(on)),
        ..todo(id, id)
    };
    let placed = Todo {
        placed: Some(todo("p", "p").slot_at(time::Zoned::utc(Instant(0)))),
        ..todo("placed", "placed")
    };
    let done = Todo {
        status: Status::Done,
        ..todo("done", "done")
    };
    let list = list_of([
        todo("anytime", "Restring guitar"),
        due("later", "2026-12-20"),
        due("now", "2026-12-11"),
        placed,
        done,
    ]);
    let offered: Vec<&str> = list.unplaced().iter().map(|todo| todo.id.0.as_str()).collect();
    assert_eq!(offered, ["now", "later", "anytime"]);
}

// ── adding to a family, and taking an action back ───────────────────────

/// `import.todo`: an old list is added parent first, then its subtasks.
#[test]
fn a_parent_keeps_its_state_while_its_old_subtasks_are_added() {
    let sam = Waiting {
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-12-01"),
    };
    let done = |id: &str, parent: &str| Todo {
        status: Status::Done,
        completed_on: Some(day("2026-12-02")),
        ..child(id, parent)
    };
    let list = list_of([
        Todo {
            status: Status::Waiting,
            waiting: Some(sam.clone()),
            ..todo("p", "p")
        },
        done("a", "p"),
        child("b", "p"),
        todo("open", "open"),
        done("c", "open"),
    ]);
    let parent = list.get(&tid("p")).unwrap();
    assert_eq!((parent.status, parent.waiting.as_ref()), (Status::Waiting, Some(&sam)));
    assert_eq!(status(&list, "open"), Status::Open, "it was open with its only subtask done");
    // From here on its subtasks finish it as they finish any.
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("b"),
            on: day("2026-12-11"),
        },
    );
    assert_eq!(status(&list, "p"), Status::Done);
}

#[test]
fn undoing_a_ticked_parent_opens_the_subtasks_it_closed() {
    let list = list_of([
        todo("p", "p"),
        child("a", "p"),
        child("b", "p"),
        child("under b", "b"),
        child("done", "p"),
    ]);
    let list = run(
        &list,
        TodoAction::Complete {
            id: tid("done"),
            on: day("2026-12-10"),
        },
    );
    let list = run(
        &list,
        TodoAction::WaitOn {
            id: tid("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        },
    );
    let tick = TodoAction::Complete {
        id: tid("p"),
        on: day("2026-12-11"),
    };
    let undo = list.undo_of(&tick).expect("a tick can be taken back");
    let ticked = run(&list, tick);
    assert!(ticked.iter().all(|todo| !todo.is_open()));
    assert_eq!(
        run(&ticked, undo),
        list,
        "open again, still waiting on Sam, and what was done is done"
    );
}

#[test]
fn undoing_a_deleted_parent_gives_it_its_subtasks_back() {
    let list = list_of([
        todo("p", "p"),
        child("a", "p"),
        child("under a", "a"),
        child("b", "p"),
        todo("x", "x"),
    ]);
    let delete = TodoAction::Delete { id: tid("p") };
    let undo = list.undo_of(&delete).expect("a delete can be taken back");
    let without = run(&list, delete);
    assert_eq!(without.get(&tid("a")).unwrap().parent, None);
    assert_eq!(without.get(&tid("under a")).unwrap().parent, Some(tid("a")));
    assert_eq!(run(&without, undo), list);
}

#[test]
fn undoing_the_last_subtask_opens_the_parent_it_completed() {
    let list = list_of([todo("g", "g"), child("p", "g"), child("a", "p")]);
    let tick = TodoAction::Complete {
        id: tid("a"),
        on: day("2026-12-11"),
    };
    let undo = list.undo_of(&tick).expect("a tick can be taken back");
    let ticked = run(&list, tick);
    assert_eq!(status(&ticked, "g"), Status::Done);
    assert_eq!(run(&ticked, undo), list);
    // What does nothing, is refused, or adds one has nothing to put back.
    assert_eq!(list.undo_of(&TodoAction::Reopen { id: tid("a") }), None);
    assert_eq!(list.undo_of(&TodoAction::Add { todo: child("n", "p") }), None);
    assert_eq!(
        list.undo_of(&TodoAction::SetDue { id: tid("a"), due: None }),
        None,
        "it had no due date"
    );
}

// ── two devices apart, then together ────────────────────────────────────

/// What a store holds once two devices that both started from `base` meet:
/// for each field the value of whoever changed it, the `later` one's where
/// both did; for a set, what each put in and took out.
fn met(base: &TodoList, earlier: &TodoList, later: &TodoList) -> TodoList {
    let ids: BTreeSet<TodoId> = earlier.ids().into_iter().chain(later.ids()).collect();
    let merged = ids.iter().filter_map(|id| match (base.get(id), earlier.get(id), later.get(id)) {
        (Some(was), Some(one), Some(two)) => Some(fields_met(was, one, two)),
        (None, Some(new), _) | (None, _, Some(new)) => Some(new.clone()),
        // One of them deleted it.
        _ => None,
    });
    TodoList::from_todos(merged)
}

fn fields_met(was: &Todo, earlier: &Todo, later: &Todo) -> Todo {
    let [was, mut merged, later] = [was, earlier, later].map(|todo| serde_json::to_value(todo).unwrap());
    for (name, value) in later.as_object().unwrap() {
        let is_set = ["tags", "contexts", "completed", "links_added", "links_removed"].contains(&name.as_str());
        if is_set {
            let elements = |set: &serde_json::Value| set.as_array().unwrap().clone();
            let (old, one, two) = (elements(&was[name]), elements(&merged[name]), elements(value));
            let mut both = one.clone();
            both.extend(two.iter().filter(|new| !one.contains(new)).cloned());
            both.retain(|element| !old.contains(element) || (one.contains(element) && two.contains(element)));
            merged[name] = both.into();
        } else if *value != was[name] {
            merged[name] = value.clone();
        }
    }
    serde_json::from_value(merged).unwrap()
}

/// Both orders two devices' changes can settle in, as everyone then reads it.
fn meeting(base: &TodoList, phone: &TodoList, laptop: &TodoList) -> [TodoList; 2] {
    [met(base, phone, laptop).settled(), met(base, laptop, phone).settled()]
}

fn complete(id: &str) -> TodoAction {
    TodoAction::Complete {
        id: tid(id),
        on: day("2026-12-11"),
    }
}

#[test]
fn the_last_two_subtasks_finished_on_two_devices_finish_the_parent() {
    let base = list_of([todo("g", "g"), child("p", "g"), child("a", "p"), child("b", "p")]);
    for list in meeting(&base, &run(&base, complete("a")), &run(&base, complete("b"))) {
        assert_eq!((status(&list, "p"), status(&list, "g")), (Status::Done, Status::Done));
        assert_eq!(list.get(&tid("p")).unwrap().completed_on, Some(day("2026-12-11")));
    }
}

#[test]
fn a_parent_opened_by_hand_stays_open_until_something_under_it_is_finished_again() {
    let base = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let done = run(&base, complete("p"));
    let opened = run(&done, TodoAction::Reopen { id: tid("p") });
    assert_eq!(status(&opened.settled(), "p"), Status::Open, "everything under it is still done");
    // The other device only renamed it.
    let renamed = run(
        &done,
        TodoAction::SetTitle {
            id: tid("p"),
            title: "Renamed".into(),
        },
    );
    for list in meeting(&done, &opened, &renamed) {
        assert_eq!(status(&list, "p"), Status::Open);
        let list = run(&run(&list, TodoAction::Reopen { id: tid("a") }), complete("a"));
        assert_eq!(status(&list, "p"), Status::Done);
    }
}

#[test]
fn work_reopened_or_added_under_a_parent_finished_elsewhere_opens_it() {
    let base = list_of([todo("p", "p"), child("a", "p"), child("b", "p")]);
    let base = run(&base, complete("a"));
    let finished = run(&base, complete("b"));
    let reopened = run(&base, TodoAction::Reopen { id: tid("a") });
    let added = run(&base, TodoAction::Add { todo: child("c", "p") });
    for (elsewhere, left) in [(&reopened, "a"), (&added, "c")] {
        for list in meeting(&base, &finished, elsewhere) {
            assert_eq!((status(&list, "p"), status(&list, left)), (Status::Open, Status::Open));
            assert_eq!(status(&run(&list, complete(left)), "p"), Status::Done);
        }
    }
}

#[test]
fn two_to_dos_put_under_each_other_are_both_still_there() {
    let base = list_of([
        todo("a", "a"),
        Todo {
            created: at("2026-11-01T09:00:00Z"),
            ..todo("b", "older")
        },
    ]);
    let under = |id: &str, parent: &str| {
        run(
            &base,
            TodoAction::SetParent {
                id: tid(id),
                parent: Some(tid(parent)),
            },
        )
    };
    for list in meeting(&base, &under("a", "b"), &under("b", "a")) {
        assert_eq!(list.get(&tid("b")).unwrap().parent, None, "the older one is let loose");
        assert_eq!(list.get(&tid("a")).unwrap().parent, Some(tid("b")));
    }
}

#[test]
fn a_subtask_added_under_a_parent_deleted_elsewhere_is_a_to_do_of_its_own() {
    let base = list_of([todo("p", "p")]);
    let deleted = run(&base, TodoAction::Delete { id: tid("p") });
    let added = run(&base, TodoAction::Add { todo: child("a", "p") });
    for list in meeting(&base, &deleted, &added) {
        assert_eq!(list.get(&tid("a")).unwrap().parent, None);
    }
}

#[test]
fn a_to_do_finished_on_one_device_and_waited_on_from_another_is_one_or_the_other() {
    let base = list_of([todo("a", "Get stems")]);
    let waiting = run(
        &base,
        TodoAction::WaitOn {
            id: tid("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        },
    );
    for list in meeting(&base, &run(&base, complete("a")), &waiting) {
        let one = list.get(&tid("a")).unwrap();
        assert_eq!(one.status == Status::Waiting, one.waiting.is_some(), "{one:?}");
        // So a whole-row undo of what comes next isn't refused.
        assert!(list.apply(&TodoAction::Replace { todo: one.clone() }).is_ok());
    }
}

#[test]
fn a_repeating_to_do_is_not_asked_for_again_when_the_other_device_is_behind() {
    let base = list_of([repeating("r", "FREQ=WEEKLY", Anchor::Scheduled, "2026-12-07")]);
    let done = |list: &TodoList, on: &str| run(list, TodoAction::Complete { id: tid("r"), on: day(on) });
    let phone = done(&done(&base, "2026-12-07"), "2026-12-14");
    let laptop = done(&base, "2026-12-07");
    for list in meeting(&base, &phone, &laptop) {
        let one = list.get(&tid("r")).unwrap();
        assert_eq!((one.due, one.completed.len()), (Some(day("2026-12-21")), 2));
    }
}

#[test]
fn links_added_on_two_devices_are_both_kept_and_one_taken_off_stays_off() {
    let link = |target: &str| Link::to(target).unwrap();
    let set = |list: &TodoList, target: &str, on: bool| {
        run(
            list,
            TodoAction::SetLink {
                id: tid("a"),
                link: link(target),
                on,
            },
        )
    };
    let base = list_of([Todo {
        links: vec![link("doc:old")],
        ..todo("a", "a")
    }]);
    let phone = set(&set(&base, "doc:chart", true), "doc:old", false);
    let laptop = set(&base, "doc:venue", true);
    for list in meeting(&base, &phone, &laptop) {
        let kept: BTreeSet<&str> = list.get(&tid("a")).unwrap().links.iter().map(Link::target).collect();
        assert_eq!(kept, BTreeSet::from(["doc:chart", "doc:venue"]));
    }
}

/// The same numbers every time, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    fn name(&mut self) -> TodoId {
        tid(["a", "b", "c", "d", "e"][self.roll(5) as usize])
    }

    fn day(&mut self) -> Date {
        Date::new(2027, 1, 1 + self.roll(9) as u8).unwrap()
    }
}

/// A to-do with anything at all in the fields a merge can mix up.
fn mixed_up(dice: &mut Dice, id: &str) -> Todo {
    let statuses = [Status::Open, Status::Waiting, Status::Done, Status::Cancelled];
    let rules = ["FREQ=DAILY", "FREQ=DAILY;COUNT=2", "FREQ=WEEKLY", "FREQ=MONTHLY"];
    let mut todo = todo(id, id);
    todo.created = Instant(dice.roll(3) as i64);
    todo.status = statuses[dice.roll(4) as usize];
    todo.parent = (dice.roll(4) > 0).then(|| dice.name());
    todo.due = (dice.roll(3) > 0).then(|| dice.day());
    todo.scheduled = (dice.roll(3) == 0).then(|| dice.day());
    todo.completed = (0..dice.roll(6)).map(|_| dice.day()).collect();
    todo.completed_on = (dice.roll(2) == 0).then(|| dice.day());
    todo.waiting = (dice.roll(2) == 0).then(|| Waiting {
        person: Person::named("Sam").unwrap(),
        asked_on: day("2026-12-01"),
    });
    if dice.roll(2) == 0 {
        let anchor = if dice.roll(2) == 0 { Anchor::Scheduled } else { Anchor::Completion };
        todo.repeat = Some(Repeat::new(rules[dice.roll(4) as usize], anchor).unwrap());
    }
    todo.finished_turn = dice.roll(4);
    todo.reopened_turn = dice.roll(4);
    todo
}

#[test]
fn whatever_the_fields_hold_the_list_read_from_them_keeps_the_rules() {
    let mut dice = Dice(11);
    for round in 0..3000 {
        let held = TodoList::from_todos(["a", "b", "c", "d"].map(|id| mixed_up(&mut dice, id)));
        let list = held.settled();
        let case = format!("round {round}: {held:#?} reads {list:#?}");
        assert_eq!(list.settled(), list, "settled twice, {case}");
        assert_eq!(list.len(), held.len(), "{case}");
        let rows = arrange_families(list.iter().collect(), |todo| todo.id.clone(), |todo| todo.parent.clone());
        let roots = rows.iter().filter(|(depth, _)| *depth == 0).count();
        let without_parent = list.iter().filter(|todo| todo.parent.is_none()).count();
        assert_eq!((rows.len(), roots), (list.len(), without_parent), "one is in a loop, {case}");
        for todo in list.iter() {
            assert_eq!(todo.status == Status::Waiting, todo.waiting.is_some(), "{case}");
            let any_open = list.children(&todo.id).iter().any(|child| child.is_open());
            assert!(todo.is_open() || !any_open, "{} hides open work, {case}", todo.id);
            let done_for_it = todo.occurrence_date().is_some_and(|date| todo.completed.contains(&date));
            let asks_again = todo.is_open() && todo.repeat.is_some() && done_for_it;
            assert!(!asks_again, "{} was done for that date, {case}", todo.id);
        }
    }
}

#[test]
fn one_done_early_does_not_use_up_a_day_still_to_come() {
    let start = |rule: &str, due: &str| list_of([repeating("r", rule, Anchor::Completion, due)]);
    let done = |list: &TodoList, on: &str| run(list, TodoAction::Complete { id: tid("r"), on: day(on) });
    let water = done(&done(&start("FREQ=DAILY;INTERVAL=3", "2027-01-10"), "2027-01-04"), "2027-01-07");
    assert_eq!(water.get(&tid("r")).unwrap().due, Some(day("2027-01-10")));
    let counted = done(
        &done(&start("FREQ=DAILY;INTERVAL=3;COUNT=3", "2027-01-10"), "2027-01-04"),
        "2027-01-07",
    );
    assert_eq!(status(&counted, "r"), Status::Open, "only two of three are done");
    let twice = done(&done(&start("FREQ=WEEKLY", "2027-01-03"), "2027-01-03"), "2027-01-03");
    assert_eq!(twice.get(&tid("r")).unwrap().due, Some(day("2027-01-10")));
}

#[test]
fn taking_the_last_open_subtask_away_does_not_finish_the_parent() {
    let list = list_of([todo("p", "p"), todo("q", "q"), child("a", "p"), child("b", "p")]);
    let list = run(&list, complete("a"));
    assert_eq!(status(&run(&list, TodoAction::Delete { id: tid("b") }), "p"), Status::Open);
    let moved = run(
        &list,
        TodoAction::SetParent {
            id: tid("b"),
            parent: Some(tid("q")),
        },
    );
    assert_eq!(status(&moved, "p"), Status::Open);
}

#[test]
fn a_last_occurrence_an_older_app_opened_again_is_open() {
    let stored = TodoList::from_todos([Todo {
        completed: [day("2026-12-11")].into(),
        ..repeating("e", "FREQ=DAILY;COUNT=1", Anchor::Scheduled, "2026-12-11")
    }]);
    assert_eq!(status(&stored.settled(), "e"), Status::Open);
}

#[test]
fn a_new_round_opens_what_was_ticked_under_an_unfinished_subtask() {
    let list = list_of([
        repeating("p", "FREQ=WEEKLY", Anchor::Scheduled, "2026-12-07"),
        child("inbox", "p"),
        child("email", "inbox"),
        child("paper", "inbox"),
    ]);
    let list = run(&run(&list, complete("email")), complete("p"));
    assert_eq!(status(&list, "email"), Status::Open);
}

#[test]
fn taking_one_back_gives_back_only_what_it_used() {
    let start = list_of([repeating("r", "FREQ=WEEKLY;COUNT=9", Anchor::Scheduled, "2026-12-07")]);
    let list = run(
        &start,
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    let list = run(
        &list,
        TodoAction::SetDue {
            id: tid("r"),
            due: Some(day("2026-12-28")),
        },
    );
    let back = run(&list, TodoAction::Reopen { id: tid("r") });
    assert_eq!(back.get(&tid("r")).unwrap().repeat, start.get(&tid("r")).unwrap().repeat);
}

#[test]
fn a_whole_row_edit_keeps_the_rules_a_single_edit_keeps() {
    let list = run(
        &list_of([repeating("r", "FREQ=WEEKLY", Anchor::Scheduled, "2026-12-07")]),
        TodoAction::Complete {
            id: tid("r"),
            on: day("2026-12-07"),
        },
    );
    let back = Todo {
        due: Some(day("2026-12-07")),
        ..list.get(&tid("r")).unwrap().clone()
    };
    let list = run(&list, TodoAction::Replace { todo: back });
    assert_eq!(list.get(&tid("r")).unwrap().due, Some(day("2026-12-07")));
    let list = run(&list_of([todo("a", "a"), todo("p", "p")]), complete("a"));
    let moved = Todo {
        parent: Some(tid("p")),
        ..list.get(&tid("a")).unwrap().clone()
    };
    assert_eq!(status(&run(&list, TodoAction::Replace { todo: moved }), "p"), Status::Open);
}

#[test]
fn undo_leaves_the_words_written_since() {
    let list = TodoList::from_todos([todo("a", "Mix")]);
    let tick = TodoAction::Complete {
        id: tid("a"),
        on: day("2026-12-11"),
    };
    let undo = list.undo_of(&tick).unwrap();
    let mut ticked = list.apply(&tick).unwrap().get(&tid("a")).unwrap().clone();
    ticked.title = "Mix the bridge".into();
    let since = TodoList::from_todos([ticked]);
    let back = since.apply(&since.undo_over(&undo)).unwrap();
    let todo = back.get(&tid("a")).unwrap();
    assert_eq!((todo.title.as_str(), todo.is_open()), ("Mix the bridge", true));
    let gone = TodoList::new();
    let back = gone.apply(&gone.undo_over(&undo)).unwrap();
    assert_eq!(back.get(&tid("a")).unwrap().title, "Mix", "one that is gone comes back whole");
}
