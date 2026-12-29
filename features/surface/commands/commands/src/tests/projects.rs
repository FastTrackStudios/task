use super::*;
use project::State;

fn edited(services: &Services, edit: ProjectEdit) -> project::Project {
    let id = id_of(run(services, Command::EditProject(edit)));
    services.projects.get(ProjectId(id)).expect("the project is there")
}

fn stands(services: &Services, name: &str, state: &str) {
    edited(
        services,
        ProjectEdit {
            project: name.into(),
            state: Some(state.into()),
            ..ProjectEdit::default()
        },
    );
}

fn listed(services: &Services, all: bool) -> Vec<ProjectRow> {
    match run(services, Command::Projects { all }) {
        Reply::Projects { projects } => projects,
        other => panic!("projects, not {other:?}"),
    }
}

#[test]
fn a_project_is_renamed_dated_and_put_on_hold_by_its_name() {
    let services = in_memory();
    project(&services, "p1", "Albm");
    let project = edited(
        &services,
        ProjectEdit {
            project: "albm".into(),
            name: Some("Album".into()),
            state: Some("on hold".into()),
            start: Some("today".into()),
            target: Some("2027-01-31".into()),
        },
    );
    assert_eq!(project.core.name, "Album");
    assert_eq!(project.work.state, State::OnHold);
    assert_eq!(
        (project.work.start, project.work.target),
        (Some(day("2026-12-11")), Some(day("2027-01-31")))
    );
    let project = edited(
        &services,
        ProjectEdit {
            project: "Album".into(),
            target: Some("none".into()),
            ..ProjectEdit::default()
        },
    );
    assert_eq!(
        (project.work.start, project.work.target),
        (Some(day("2026-12-11")), None),
        "the date nobody mentioned stays"
    );
}

#[test]
fn a_finished_project_leaves_the_list_and_is_still_there_with_all() {
    let services = in_memory();
    project(&services, "p1", "Album");
    project(&services, "p2", "Garden");
    stands(&services, "Album", "done");
    let names = |rows: Vec<ProjectRow>| rows.into_iter().map(|row| row.name).collect::<Vec<_>>();
    assert_eq!(names(listed(&services, false)), ["Garden"]);
    let all = listed(&services, true);
    assert_eq!(all[0].state, "done");
    assert_eq!(names(all), ["Album", "Garden"]);
}

#[test]
fn a_project_nobody_has_and_a_state_nobody_knows_are_refused() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let refused = |project: &str, state: &str| {
        let edit = ProjectEdit {
            project: project.into(),
            state: Some(state.into()),
            ..ProjectEdit::default()
        };
        execute(&services, &env(), Command::EditProject(edit)).expect_err("refused")
    };
    assert!(matches!(refused("Garden", "done"), Failure::NotFound { what: "project", .. }));
    assert!(matches!(refused("Album", "sideways"), Failure::Input(_)));
}

#[test]
fn words_file_a_todo_under_a_dormant_project_and_never_under_a_finished_namesake() {
    let services = in_memory();
    project(&services, "a-old", "Garden");
    project(&services, "b-new", "Garden");
    stands(&services, "a-old", "cancelled");
    stands(&services, "b-new", "stale");
    let id = id_of(run(
        &services,
        Command::AddTodo {
            words: "Weed the beds +Garden".into(),
        },
    ));
    let todo = services.todos.get(TodoId(id)).expect("there");
    assert_eq!(todo.project, Some(ProjectId("b-new".into())));
}

#[test]
fn a_report_names_a_finished_project_and_the_people_it_was_for() {
    let services = in_memory();
    project(&services, "p1", "Album");
    let sam = ProjectAction::AddPerson {
        id: ProjectId("p1".into()),
        person: "Sam".into(),
    };
    services.projects.execute(App::Task, sam).expect("added");
    let start = env().now;
    let mixing = TimerAction::Log {
        id: EntryId("e1".into()),
        start,
        end: start.plus(Duration::hours(2)),
        description: "Mixing".into(),
        on: For::Project("p1".into()),
    };
    services.timers.execute(mixing).expect("logged");
    stands(&services, "Album", "done");
    let today = day("2026-12-11");
    let Reply::Report { by_project, by_person, .. } = run(&services, Command::Report { from: today, to: today }) else {
        panic!("a report")
    };
    assert_eq!(by_project, vec![(Some("Album".to_string()), 7200)]);
    assert_eq!(by_person, vec![("Sam".to_string(), 7200)]);
}

#[test]
fn two_projects_in_hand_with_one_name_are_told_apart_by_id() {
    let services = in_memory();
    project(&services, "p1", "Garden");
    project(&services, "p2", "Garden");
    let done = |project: &str| {
        Command::EditProject(ProjectEdit {
            project: project.into(),
            state: Some("done".into()),
            ..ProjectEdit::default()
        })
    };
    let refused = execute(&services, &env(), done("Garden"));
    assert!(matches!(refused, Err(Failure::Input(_))), "{refused:?}");
    // With one of them finished, the other is meant.
    run(&services, done("p1"));
    assert_eq!(id_of(run(&services, done("garden"))), "p2");
}
