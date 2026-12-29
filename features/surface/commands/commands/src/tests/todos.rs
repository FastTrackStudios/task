use super::*;
use todo::{Priority, Status};

fn added(services: &Services, words: &str) -> String {
    id_of(run(services, Command::AddTodo { words: words.into() }))
}

fn edited(services: &Services, edit: TodoEdit) -> Todo {
    let id = TodoId(edit.id.clone());
    run(services, Command::EditTodo(Box::new(edit)));
    services.todos.get(id).expect("the to-do is there")
}

fn asked(services: &Services, query: TodoQuery) -> (Vec<String>, usize) {
    let Reply::Todos { todos, total } = run(services, Command::Todos(query)) else {
        panic!("to-dos")
    };
    (todos.into_iter().map(|todo| todo.title).collect(), total)
}

#[test]
fn a_todo_already_there_is_given_a_date_a_project_tags_and_the_rest() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let parent = added(&services, "Plan the party");
    let id = added(&services, "Buy gifts");
    let todo = edited(
        &services,
        TodoEdit {
            id,
            title: Some("Buy the gifts".into()),
            notes: Some("Something small".into()),
            due: Some("2026-12-24".into()),
            scheduled: Some("next friday".into()),
            project: Some("album".into()),
            add_tags: vec!["shopping".into()],
            add_contexts: vec!["town".into()],
            parent: Some(parent.clone()),
            estimate: Some("1h 30m".into()),
            priority: Some("high".into()),
            ..TodoEdit::default()
        },
    );
    assert_eq!((todo.title.as_str(), todo.notes.as_str()), ("Buy the gifts", "Something small"));
    assert_eq!(todo.due, Some(day("2026-12-24")));
    assert_eq!(todo.scheduled, Some(day("2026-12-18")));
    assert_eq!(todo.project, Some(ProjectId("p1".into())), "found by its name, in any case");
    assert!(todo.tags.contains("shopping") && todo.contexts.contains("@town"), "{todo:?}");
    assert_eq!(todo.parent, Some(TodoId(parent)));
    assert_eq!(todo.estimate, Some(Duration::minutes(90)));
    assert_eq!(todo.priority, Priority::High);
}

#[test]
fn none_takes_away_what_a_todo_had_and_the_rest_stays() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let id = added(&services, "Mix the intro tomorrow #mix #late ~2h +Album");
    let todo = edited(
        &services,
        TodoEdit {
            id,
            due: Some("none".into()),
            project: Some("none".into()),
            estimate: Some("none".into()),
            remove_tags: vec!["#Late".into()],
            ..TodoEdit::default()
        },
    );
    assert_eq!((todo.due, todo.project, todo.estimate), (None, None, None));
    assert_eq!(todo.title, "Mix the intro");
    assert_eq!(todo.tags.into_iter().collect::<Vec<_>>(), ["mix"]);
}

#[test]
fn a_repeat_is_set_from_words_moves_on_when_completed_and_stops_when_told() {
    let services = in_memory();
    let id = added(&services, "Water the plants");
    let todo = edited(
        &services,
        TodoEdit {
            id: id.clone(),
            repeat: Some("every monday".into()),
            ..TodoEdit::default()
        },
    );
    assert_eq!(todo.repeat.expect("it repeats").rule_text(), "FREQ=WEEKLY;BYDAY=MO");
    assert_eq!(todo.due, Some(day("2026-12-14")), "with no day of its own, it is due on the first");
    run(&services, Command::Complete { id: id.clone() });
    let next = services.todos.get(TodoId(id.clone())).expect("still there");
    assert_eq!((next.status, next.due), (Status::Open, Some(day("2026-12-21"))));

    let stopped = edited(
        &services,
        TodoEdit {
            id,
            repeat: Some("none".into()),
            ..TodoEdit::default()
        },
    );
    assert_eq!(stopped.repeat, None);
    assert_eq!(stopped.due, Some(day("2026-12-21")), "the day it is due stays");
}

#[test]
fn a_todo_waits_on_someone_since_the_day_they_were_asked_and_stops_when_they_answer() {
    let services = in_memory();
    let id = added(&services, "Get the stems");
    let edit = |waiting_on: Option<&str>, asked_on: Option<&str>| TodoEdit {
        id: id.clone(),
        waiting_on: waiting_on.map(Into::into),
        asked_on: asked_on.map(Into::into),
        ..TodoEdit::default()
    };
    let who_and_when = |todo: &Todo| {
        let waiting = todo.waiting.as_ref().expect("it waits");
        (waiting.person.name().to_string(), waiting.asked_on)
    };
    let todo = edited(&services, edit(Some("Sam"), Some("last friday")));
    assert_eq!(todo.status, Status::Waiting);
    assert_eq!(who_and_when(&todo), ("Sam".to_string(), day("2026-12-04")));
    let todo = edited(&services, edit(None, Some("2026-12-02")));
    assert_eq!(
        who_and_when(&todo),
        ("Sam".to_string(), day("2026-12-02")),
        "a day alone corrects the day"
    );
    let todo = edited(&services, edit(Some("Robin"), None));
    assert_eq!(
        who_and_when(&todo),
        ("Robin".to_string(), day("2026-12-11")),
        "someone else was asked today"
    );
    let todo = edited(&services, edit(Some("none"), None));
    assert_eq!((todo.status, todo.waiting), (Status::Open, None));
}

#[test]
fn a_todo_is_done_cancelled_and_opened_again_by_its_status() {
    let services = in_memory();
    let id = added(&services, "Ring the venue");
    let become_ = |status: &str| {
        edited(
            &services,
            TodoEdit {
                id: id.clone(),
                status: Some(status.into()),
                ..TodoEdit::default()
            },
        )
        .status
    };
    assert_eq!(become_("done"), Status::Done);
    assert_eq!(become_("open"), Status::Open);
    assert_eq!(become_("open"), Status::Open, "said twice, it is still open");
    assert_eq!(become_("cancelled"), Status::Cancelled);
}

#[test]
fn an_edit_with_one_wrong_part_changes_nothing() {
    let services = in_memory();
    let id = added(&services, "Buy gifts");
    let refused = |edit: TodoEdit| execute(&services, &env(), Command::EditTodo(Box::new(edit))).expect_err("refused");
    let wrong_parent = refused(TodoEdit {
        id: id.clone(),
        title: Some("Buy the gifts".into()),
        parent: Some("nobody".into()),
        ..TodoEdit::default()
    });
    assert!(
        matches!(wrong_parent, Failure::Todo(TodoError::NoSuchParent { .. })),
        "{wrong_parent}"
    );
    let wrong_day = refused(TodoEdit {
        id: id.clone(),
        title: Some("Buy the gifts".into()),
        due: Some("whenever".into()),
        ..TodoEdit::default()
    });
    assert!(matches!(wrong_day, Failure::Input(_)), "{wrong_day}");
    let nothing = refused(TodoEdit {
        id: id.clone(),
        ..TodoEdit::default()
    });
    assert!(matches!(nothing, Failure::Input(_)), "{nothing}");
    assert_eq!(services.todos.get(TodoId(id)).expect("there").title, "Buy gifts");
}

#[test]
fn todos_are_asked_for_by_project_tag_context_status_and_day_with_a_total() {
    let services = in_memory();
    project(&services, "p1", "Album");
    added(&services, "Mix the intro 2026-12-12 +Album #mix");
    added(&services, "Master it 2026-12-20 +Album");
    let milk = added(&services, "Buy milk @town");
    let one = |title: &str| (vec![title.to_string()], 1_usize);

    let album = TodoQuery {
        project: Some("album".into()),
        ..TodoQuery::default()
    };
    assert_eq!(asked(&services, album.clone()).1, 2);
    let (page, total) = asked(
        &services,
        TodoQuery {
            limit: Some(1),
            skip: Some(1),
            ..album
        },
    );
    assert_eq!((page.len(), total), (1, 2), "one is given, and how many there are");
    let due_by = TodoQuery {
        due_by: Some("tomorrow".into()),
        ..TodoQuery::default()
    };
    assert_eq!(asked(&services, due_by), one("Mix the intro"));
    let tag = TodoQuery {
        tag: Some("#Mix".into()),
        ..TodoQuery::default()
    };
    assert_eq!(asked(&services, tag), one("Mix the intro"));
    let context = TodoQuery {
        context: Some("@town".into()),
        ..TodoQuery::default()
    };
    assert_eq!(asked(&services, context), one("Buy milk"));
    run(&services, Command::Complete { id: milk });
    let done = TodoQuery {
        status: Some("done".into()),
        ..TodoQuery::default()
    };
    assert_eq!(asked(&services, done), one("Buy milk"));
    assert_eq!(asked(&services, TodoQuery::default()).1, 2, "the open ones, as before");
}

#[test]
fn a_listed_todo_says_its_project_by_name_and_who_it_waits_on() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let id = added(&services, "Get the stems +Album");
    edited(
        &services,
        TodoEdit {
            id,
            waiting_on: Some("Sam".into()),
            ..TodoEdit::default()
        },
    );
    let Reply::Todos { todos, .. } = run(&services, open_todos()) else {
        panic!("to-dos")
    };
    assert_eq!(todos[0].project.as_deref(), Some("Album"));
    assert_eq!(todos[0].waiting_on.as_deref(), Some("Sam"));
    assert_eq!(todos[0].asked_on.as_deref(), Some("2026-12-11"));
}

#[test]
fn tomorrow_in_a_capture_is_the_day_after_it_was_captured_however_late_it_is_processed() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::Capture {
            words: "Call the venue tomorrow".into(),
        },
    ));
    let two_days_on = env_at(env().now.0 + 2 * 86_400);
    let task = Command::Process {
        id,
        decision: Decision::Task,
    };
    execute(&services, &two_days_on, task).expect("processed");
    let todos = services.todos.list();
    assert_eq!(todos.iter().next().expect("a to-do").due, Some(day("2026-12-12")));
}

#[test]
fn a_context_typed_into_quick_add_is_taken_off_and_is_there_once() {
    let services = in_memory();
    let id = added(&services, "Buy milk @town");
    let again = TodoEdit {
        id: id.clone(),
        add_contexts: vec!["town".into()],
        ..TodoEdit::default()
    };
    assert_eq!(edited(&services, again).contexts.len(), 1);
    let gone = TodoEdit {
        id,
        remove_contexts: vec!["town".into()],
        ..TodoEdit::default()
    };
    assert!(edited(&services, gone).contexts.is_empty());
}

#[test]
fn an_empty_status_opens_nothing_again() {
    let services = in_memory();
    let id = added(&services, "Ring the venue");
    run(&services, Command::Complete { id: id.clone() });
    for word in ["", "none"] {
        let edit = TodoEdit {
            id: id.clone(),
            title: Some("Ring them".into()),
            status: Some(word.into()),
            ..TodoEdit::default()
        };
        let refused = execute(&services, &env(), Command::EditTodo(Box::new(edit)));
        assert!(matches!(refused, Err(Failure::Input(_))), "{refused:?}");
    }
    assert_eq!(services.todos.get(TodoId(id)).expect("there").status, Status::Done);
}

#[test]
fn nobody_to_wait_on_is_nothing_to_stop() {
    let services = in_memory();
    let id = added(&services, "Ring the venue");
    let edit = TodoEdit {
        id,
        title: Some("Ring them".into()),
        waiting_on: Some("none".into()),
        ..TodoEdit::default()
    };
    assert_eq!(edited(&services, edit).title, "Ring them");
}
