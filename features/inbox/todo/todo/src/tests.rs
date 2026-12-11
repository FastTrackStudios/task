use alloc::{string::ToString, vec, vec::Vec};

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
        contexts: ["@studio".to_string()].into(),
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
        (Some("errands"), Some("@studio"))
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
            notes: "".into()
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

/// Two devices each complete a different subtask while offline. However the
/// two changes meet, the family ends the same way: the parent is done.
#[test]
fn cascade_converges_after_concurrent_edits() {
    let start = list_of([todo("p", "p"), child("a", "p"), child("b", "p"), child("c", "p")]);
    let phone = [
        TodoAction::Complete {
            id: tid("a"),
            on: day("2026-12-11"),
        },
        TodoAction::Complete {
            id: tid("b"),
            on: day("2026-12-11"),
        },
    ];
    let laptop = [TodoAction::Complete {
        id: tid("c"),
        on: day("2026-12-11"),
    }];
    let in_order = |first: &[TodoAction], second: &[TodoAction]| {
        first
            .iter()
            .chain(second)
            .fold(start.clone(), |list, action| run(&list, action.clone()))
    };
    let one = in_order(&phone, &laptop);
    let other = in_order(&laptop, &phone);
    assert_eq!(one, other, "the order the devices' changes arrive in doesn't matter");
    assert_eq!(status(&one, "p"), Status::Done);
    // A reopen of one child afterwards reopens the parent over it.
    let merged = run(&one, TodoAction::Reopen { id: tid("b") });
    assert_eq!(
        (status(&merged, "p"), status(&merged, "a"), status(&merged, "b")),
        (Status::Open, Status::Done, Status::Open)
    );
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
