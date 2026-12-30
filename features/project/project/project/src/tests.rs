use alloc::{string::ToString, vec};

use super::*;

fn id(text: &str) -> ProjectId {
    ProjectId(text.to_string())
}

fn create(portfolio: &Portfolio, project: &str, name: &str, kind: &str) -> Portfolio {
    portfolio
        .apply(
            App::Drive,
            &ProjectAction::Create {
                id: id(project),
                name: name.into(),
                kind: kind.into(),
                created: 1_000,
            },
        )
        .expect("a project is made")
}

fn do_it(portfolio: &Portfolio, by: App, action: ProjectAction) -> Portfolio {
    portfolio.apply(by, &action).expect("it's allowed")
}

// ── state (old Task's four tests, onto State) ───────────────────────────

#[test]
fn stale_is_neither_closed_nor_current() {
    assert!(!State::Stale.is_closed());
    assert!(!State::Stale.is_current());
}

#[test]
fn on_hold_is_current_because_pausing_was_a_decision() {
    assert!(State::OnHold.is_current());
    assert!(!State::OnHold.is_closed());
}

#[test]
fn a_planned_project_is_listed_and_still_takes_work() {
    assert!(State::Planned.is_current());
    assert!(!State::Planned.is_closed());
    for word in ["planned", "Planned", "backlog", "someday", State::Planned.as_str()] {
        assert_eq!(State::parse(word), Some(State::Planned), "{word}");
    }
    assert_eq!(State::default(), State::Active, "a project nobody said more about is still active");
}

#[test]
fn every_state_reads_back_from_its_own_word() {
    for state in [
        State::Active,
        State::Planned,
        State::OnHold,
        State::Done,
        State::Cancelled,
        State::Stale,
    ] {
        assert_eq!(State::parse(state.as_str()), Some(state));
        let action: ProjectAction = serde_json::from_value(serde_json::json!({
            "action": "set_state", "id": "p1", "state": state.as_str()
        }))
        .expect("the action says it by the same word");
        assert_eq!(action, ProjectAction::SetState { id: id("p1"), state });
    }
}

#[test]
fn new_work_goes_to_the_active_project_of_two_with_one_name_and_never_to_a_finished_one() {
    let mut portfolio = Portfolio::new();
    // In the order the ids sort, the cancelled one would come first.
    for (project, name, state) in [
        ("a1", "Album", State::Cancelled),
        ("a2", "Album", State::Planned),
        ("a3", "Album", State::Active),
        ("g1", "Garden", State::Stale),
        ("b1", "Band", State::Done),
    ] {
        portfolio = create(&portfolio, project, name, "");
        portfolio = do_it(&portfolio, App::Task, ProjectAction::SetState { id: id(project), state });
    }
    let open: vec::Vec<&str> = portfolio.open().iter().map(|project| project.core.id.0.as_str()).collect();
    assert_eq!(open, ["a3", "a2", "g1"]);
}

#[test]
fn dates_that_met_the_wrong_way_round_start_on_the_day_they_are_due() {
    let work = |start: Option<Date>, target: Option<Date>| Work {
        state: State::Active,
        start,
        target,
    };
    let (early, late) = (Date::new(2027, 1, 10), Date::new(2027, 2, 1));
    assert_eq!(work(late, early).settled(), work(early, early));
    assert_eq!(work(early, late).settled(), work(early, late), "dates that agree are left alone");
    assert_eq!(work(late, None).settled(), work(late, None));
    assert_eq!(work(None, early).settled(), work(None, early));
}

#[test]
fn outcomes_are_closed_and_not_current() {
    for state in [State::Done, State::Cancelled] {
        assert!(state.is_closed());
        assert!(!state.is_current());
    }
}

#[test]
fn stale_round_trips_and_accepts_the_words_people_actually_write() {
    assert_eq!(State::parse("stale"), Some(State::Stale));
    for alias in ["dormant", "archived", "inactive", "STALE"] {
        assert_eq!(State::parse(alias), Some(State::Stale), "{alias}");
    }
    assert_eq!(State::parse(State::Stale.as_str()), Some(State::Stale));
    assert_eq!(State::parse("shipped"), Some(State::Done));
    assert_eq!(State::parse("nonsense"), None);
}

// ── Drive's projects.rs tests, onto the contract ────────────────────────

/// Drive's `a_project_whose_parts_are_on_different_computers`.
#[test]
fn a_project_whose_parts_are_on_different_computers() {
    let mut portfolio = create(&Portfolio::new(), "p1", "Amazing Grace", "MusicRecording");
    for part in [
        Part::new("audio", "Audio", "engineer-projects", "Amazing Grace"),
        Part::new("mixes", "Client mixes", "engineer-projects", "Amazing Grace/Mixes"),
        Part::new("footage", "Footage", "editor-footage", "AG video"),
    ] {
        portfolio = do_it(&portfolio, App::Drive, ProjectAction::AddPart { id: id("p1"), part });
    }
    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::SetPartAvailable {
            id: id("p1"),
            part: PartId("mixes".into()),
            on: true,
        },
    );
    portfolio = do_it(
        &portfolio,
        App::Task,
        ProjectAction::LinkDoc {
            id: id("p1"),
            doc: "studio:song:amazing-grace".into(),
            on: true,
        },
    );

    let project = portfolio.get(&id("p1")).unwrap();
    assert_eq!(
        project.parts().iter().map(|part| part.label.as_str()).collect::<vec::Vec<_>>(),
        ["Audio", "Client mixes", "Footage"]
    );
    assert_eq!(project.core.docs.iter().collect::<vec::Vec<_>>(), ["studio:song:amazing-grace"]);

    // Only the mixes are kept on the always-on peer.
    let all = portfolio.list();
    assert!(in_available_part(
        all.iter().copied(),
        "engineer-projects",
        "Amazing Grace/Mixes/v3.wav"
    ));
    assert!(!in_available_part(
        all.iter().copied(),
        "engineer-projects",
        "Amazing Grace/Kick.wav"
    ));
    assert!(!in_available_part(
        all.iter().copied(),
        "engineer-projects",
        "Amazing Grace/Mixes2/x.wav"
    ));
    assert!(!in_available_part(all.iter().copied(), "editor-footage", "AG video/A001.mov"));

    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::RemovePart {
            id: id("p1"),
            part: PartId("audio".into()),
        },
    );
    assert_eq!(portfolio.get(&id("p1")).unwrap().files.parts.len(), 2);
}

/// Drive's `projects_shared_with_other_orgs`.
#[test]
fn projects_shared_with_other_orgs() {
    let mut portfolio = create(&Portfolio::new(), "p1", "Recital", "MusicRecording");
    for (org, on) in [("cbu", true), ("tombrooksmusic", true), ("cbu", false)] {
        portfolio = do_it(
            &portfolio,
            App::Drive,
            ProjectAction::ShareWith {
                id: id("p1"),
                org: org.into(),
                on,
            },
        );
    }
    assert_eq!(
        portfolio.get(&id("p1")).unwrap().files.shared_with.iter().collect::<vec::Vec<_>>(),
        ["tombrooksmusic"]
    );
}

/// Drive's `a_part_in_another_orgs_location_and_its_lend`.
#[test]
fn a_part_in_another_orgs_location_and_its_lend() {
    // The church's song; its stems on a member's own computer.
    let mut church = create(&Portfolio::new(), "ag", "Amazing Grace", "MusicRecording");
    let stems = Part::new("stems", "Stems", "laptop-music", "AG/Stems").in_space("cody");
    church = do_it(&church, App::Drive, ProjectAction::AddPart { id: id("ag"), part: stems });
    let project = church.get(&id("ag")).unwrap();
    let part = &project.files.parts[&PartId("stems".into())];
    assert_eq!((part.space.as_str(), part.space_in("church")), ("cody", "cody"));
    // Not the church's own location: never kept available by the church.
    assert!(!in_available_part(church.list().iter().copied(), "laptop-music", "AG/Stems/a.wav"));

    let lend = Lend::new("church", id("ag"), PartId("stems".into()), "laptop-music", "/AG/Stems/");
    assert_eq!(lend.key(), "church/ag/stems");
    assert!(lend.matches("cody", project, part));
    assert!(!lend.matches("someone-else", project, part));
    // A part moved elsewhere no longer matches its lend.
    let moved = Part {
        path: "AG".into(),
        ..part.clone()
    };
    assert!(!lend.matches("cody", project, &moved));
}

#[test]
fn a_part_holds_only_what_is_inside_it() {
    let part = Part::new("mixes", "Mixes", "disk", "/Amazing Grace/Mixes/");
    assert_eq!(part.path, "Amazing Grace/Mixes");
    assert!(part.contains("Amazing Grace/Mixes") && part.contains("Amazing Grace/Mixes/v3.wav"));
    assert!(!part.contains("Amazing Grace/Mixes2/x.wav"));
    assert!(!part.contains("Amazing Grace/Mixes/../Kick.wav"), "a way out is never inside");
    assert!(!part.contains("/Amazing Grace/Mixes/v3.wav"));
    assert_eq!(part.relative("Amazing Grace/Mixes/v3.wav"), "v3.wav");
    assert!(Part::new("t", "Uploads", TREE, "").in_tree());
}

// ── the rules ───────────────────────────────────────────────────────────

#[test]
fn a_project_is_made_with_a_name_and_a_kind() {
    let portfolio = create(&Portfolio::new(), "p1", " Recital ", "");
    let project = portfolio.get(&id("p1")).unwrap();
    assert_eq!(
        (project.core.name.as_str(), project.core.kind.as_str(), project.core.created),
        ("Recital", DEFAULT_KIND, 1_000)
    );
    assert_eq!(project.work.state, State::Active, "work starts active");
    assert!(project.files.parts.is_empty());
    assert!(matches!(
        portfolio.apply(
            App::Task,
            &ProjectAction::Create {
                id: id("p1"),
                name: "x".into(),
                kind: "".into(),
                created: 0
            }
        ),
        Err(ProjectError::Exists { .. })
    ));
    assert_eq!(
        portfolio.apply(
            App::Task,
            &ProjectAction::Create {
                id: id("p2"),
                name: "  ".into(),
                kind: "".into(),
                created: 0
            }
        ),
        Err(ProjectError::NoName)
    );
    assert_eq!(
        portfolio.apply(
            App::Task,
            &ProjectAction::Create {
                id: id(""),
                name: "x".into(),
                kind: "".into(),
                created: 0
            }
        ),
        Err(ProjectError::NoId)
    );
}

#[test]
fn a_rename_keeps_the_id() {
    let portfolio = create(&Portfolio::new(), "p1", "Recital", "");
    let renamed = do_it(
        &portfolio,
        App::Task,
        ProjectAction::Rename {
            id: id("p1"),
            name: "Spring Recital".into(),
        },
    );
    assert_eq!(renamed.get(&id("p1")).unwrap().core.name, "Spring Recital");
    assert_eq!(renamed.get(&id("p1")).unwrap().id(), &id("p1"));
    assert_eq!(
        renamed.apply(
            App::Task,
            &ProjectAction::Rename {
                id: id("p1"),
                name: " ".into()
            }
        ),
        Err(ProjectError::NoName)
    );
    assert_eq!(
        renamed.apply(
            App::Task,
            &ProjectAction::Rename {
                id: id("nope"),
                name: "x".into()
            }
        ),
        Err(ProjectError::NoSuchProject { project: id("nope") })
    );
}

#[test]
fn each_app_writes_only_its_section() {
    let portfolio = create(&Portfolio::new(), "p1", "Recital", "");
    let state = ProjectAction::SetState {
        id: id("p1"),
        state: State::OnHold,
    };
    let part = ProjectAction::AddPart {
        id: id("p1"),
        part: Part::new("a", "Audio", "disk", ""),
    };
    let rename = ProjectAction::Rename {
        id: id("p1"),
        name: "Recital 2".into(),
    };
    assert_eq!(
        portfolio.apply(App::Drive, &state),
        Err(ProjectError::NotYourSection {
            app: App::Drive,
            section: Section::Work
        })
    );
    assert_eq!(
        portfolio.apply(App::Task, &part),
        Err(ProjectError::NotYourSection {
            app: App::Task,
            section: Section::Files
        })
    );
    assert!(
        portfolio.apply(App::Task, &rename).is_ok() && portfolio.apply(App::Drive, &rename).is_ok(),
        "core is either's"
    );
    // One app's write leaves the other's section as it was.
    let drive_wrote = do_it(&portfolio, App::Drive, part.clone());
    let task_wrote = do_it(&drive_wrote, App::Task, state);
    let (before, after) = (drive_wrote.get(&id("p1")).unwrap(), task_wrote.get(&id("p1")).unwrap());
    assert_eq!(before.files, after.files);
    assert_eq!(before.core, after.core);
    assert_ne!(before.work, after.work);
}

#[test]
fn drive_works_without_task() {
    // Drive makes a project (core and files) and never touches work.
    let mut portfolio = create(&Portfolio::new(), "p1", "Amazing Grace", "MusicRecording");
    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::AddPart {
            id: id("p1"),
            part: Part::new("a", "Audio", "disk", "AG"),
        },
    );
    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::ShareWith {
            id: id("p1"),
            org: "cbu".into(),
            on: true,
        },
    );
    assert_eq!(portfolio.get(&id("p1")).unwrap().work, Work::default());
    // Task, installed later, sees it and adds work, without disturbing the files.
    let files = portfolio.get(&id("p1")).unwrap().files.clone();
    let start = Date::new(2026, 12, 1);
    portfolio = do_it(
        &portfolio,
        App::Task,
        ProjectAction::SetDates {
            id: id("p1"),
            start,
            target: Date::new(2027, 2, 1),
        },
    );
    portfolio = do_it(
        &portfolio,
        App::Task,
        ProjectAction::SetState {
            id: id("p1"),
            state: State::OnHold,
        },
    );
    let project = portfolio.get(&id("p1")).unwrap();
    assert_eq!(
        (project.files.clone(), project.work.state, project.work.start),
        (files, State::OnHold, start)
    );
}

#[test]
fn work_holds_state_and_dates_and_nothing_else() {
    // The work section is these three fields; a change to one is the whole of what Task writes.
    let work = Work::default();
    let Work { state, start, target } = work;
    assert_eq!((state, start, target), (State::Active, None, None));
    let portfolio = create(&Portfolio::new(), "p1", "X", "");
    assert_eq!(
        portfolio.apply(
            App::Task,
            &ProjectAction::SetDates {
                id: id("p1"),
                start: Date::new(2027, 1, 2),
                target: Date::new(2027, 1, 1)
            }
        ),
        Err(ProjectError::DatesBackwards)
    );
}

#[test]
fn parts_people_documents_and_shares_are_sets_so_two_devices_merge() {
    let mut portfolio = create(&Portfolio::new(), "p1", "X", "");
    for person in ["doc:sam", "Sam", "doc:sam"] {
        portfolio = do_it(
            &portfolio,
            App::Task,
            ProjectAction::AddPerson {
                id: id("p1"),
                person: person.into(),
            },
        );
    }
    assert_eq!(
        portfolio.get(&id("p1")).unwrap().core.people.len(),
        2,
        "adding twice is adding once"
    );
    portfolio = do_it(
        &portfolio,
        App::Task,
        ProjectAction::RemovePerson {
            id: id("p1"),
            person: "Sam".into(),
        },
    );
    assert_eq!(
        portfolio.get(&id("p1")).unwrap().core.people.iter().collect::<vec::Vec<_>>(),
        ["doc:sam"]
    );
    assert_eq!(
        portfolio.apply(
            App::Task,
            &ProjectAction::AddPerson {
                id: id("p1"),
                person: " ".into()
            }
        ),
        Err(ProjectError::Empty { what: "person".into() })
    );
    let part = Part::new("a", "Audio", "disk", "");
    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::AddPart {
            id: id("p1"),
            part: part.clone(),
        },
    );
    assert_eq!(
        portfolio.apply(App::Drive, &ProjectAction::AddPart { id: id("p1"), part }),
        Err(ProjectError::PartExists {
            project: id("p1"),
            part: PartId("a".into())
        })
    );
    assert_eq!(
        portfolio.apply(
            App::Drive,
            &ProjectAction::AddPart {
                id: id("p1"),
                part: Part::new("b", "", "disk", "")
            }
        ),
        Err(ProjectError::BadPart)
    );
    assert_eq!(
        portfolio.apply(
            App::Drive,
            &ProjectAction::SetPartAvailable {
                id: id("p1"),
                part: PartId("zz".into()),
                on: true
            }
        ),
        Err(ProjectError::NoSuchPart {
            project: id("p1"),
            part: PartId("zz".into())
        })
    );
}

#[test]
fn removing_a_project_removes_it_and_the_list_is_by_name() {
    let mut portfolio = Portfolio::new();
    for (project, name) in [("b", "banana"), ("a", "Apple"), ("c", "Cherry")] {
        portfolio = create(&portfolio, project, name, "");
    }
    assert_eq!(
        portfolio
            .list()
            .iter()
            .map(|project| project.core.name.as_str())
            .collect::<vec::Vec<_>>(),
        ["Apple", "banana", "Cherry"]
    );
    portfolio = do_it(
        &portfolio,
        App::Task,
        ProjectAction::SetState {
            id: id("c"),
            state: State::Stale,
        },
    );
    assert_eq!(portfolio.current().len(), 2, "a stale one is not in the default list");
    portfolio = do_it(&portfolio, App::Drive, ProjectAction::Remove { id: id("a") });
    assert!(portfolio.get(&id("a")).is_none());
    assert_eq!(
        portfolio.apply(App::Drive, &ProjectAction::Remove { id: id("a") }),
        Err(ProjectError::NoSuchProject { project: id("a") })
    );
}

#[test]
fn a_project_round_trips_as_json_with_drives_field_names() {
    let mut portfolio = create(&Portfolio::new(), "p1", "Amazing Grace", "MusicRecording");
    portfolio = do_it(
        &portfolio,
        App::Drive,
        ProjectAction::AddPart {
            id: id("p1"),
            part: Part::new("a", "Audio", "disk", "AG").in_space("cody"),
        },
    );
    let project = portfolio.get(&id("p1")).unwrap();
    let json = serde_json::to_value(project).unwrap();
    for key in ["id", "name", "kind", "created", "docs"] {
        assert!(json["core"].get(key).is_some(), "{key}");
    }
    for key in ["id", "label", "space", "location", "path", "available"] {
        assert!(json["files"]["parts"]["a"].get(key).is_some(), "{key}");
    }
    assert!(json["files"].get("shared_with").is_some());
    assert_eq!(serde_json::from_value::<Project>(json).unwrap(), *project);
    let action = serde_json::json!({"action": "rename", "id": "p1", "name": "x"});
    assert!(serde_json::from_value::<ProjectAction>(action).is_ok());
    let _ = action_schema();
}
