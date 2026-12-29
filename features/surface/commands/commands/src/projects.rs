//! Projects by the name a person calls them: which there are, where their
//! work stands, and changing that.

use project::{App, Portfolio, Project, ProjectAction, ProjectId, Projects, State};
use time::Date;

use crate::{Env, Failure, ProjectEdit, ProjectRow, Reply, Services, words};

/// The project `name` names: its id, or its name in any case. Of two with one
/// name, the one in hand is meant before the one finished long ago.
///
/// # Errors
///
/// [`Failure::NotFound`] when there is none; [`Failure::Input`] when two are
/// as near at hand as each other.
pub(crate) fn find(services: &Services, name: &str) -> Result<Project, Failure> {
    let name = name.trim();
    let portfolio = services.projects.portfolio();
    if let Some(project) = portfolio.get(&ProjectId(name.to_string())) {
        return Ok(project.clone());
    }
    let mut found: Vec<&Project> = portfolio
        .list()
        .into_iter()
        .filter(|project| project.core.name.to_lowercase() == name.to_lowercase())
        .collect();
    found.sort_by_key(|project| nearness(project.work.state));
    if let [first, second, ..] = found.as_slice()
        && nearness(first.work.state) == nearness(second.work.state)
    {
        return Err(Failure::Input(format!(
            "two projects are called {name}: say which by its id, {} or {}",
            first.core.id, second.core.id
        )));
    }
    found.first().map(|project| (*project).clone()).ok_or_else(|| Failure::NotFound {
        what: "project",
        id: name.to_string(),
    })
}

/// How far from hand a project is: in hand, dormant, finished.
fn nearness(state: State) -> u8 {
    if state.is_current() {
        0
    } else if state.is_closed() {
        2
    } else {
        1
    }
}

/// What the project `id` is called, finished or not; the id itself when no
/// project has it.
pub(crate) fn name_of(portfolio: &Portfolio, id: &str) -> String {
    portfolio
        .get(&ProjectId(id.to_string()))
        .map_or_else(|| id.to_string(), |project| project.core.name.clone())
}

/// The projects a to-do's words can file it under: every one not finished,
/// those in hand first, so `+Garden` finds a dormant Garden too.
pub(crate) fn open_names(services: &Services) -> Vec<(ProjectId, String)> {
    let portfolio = services.projects.portfolio();
    let mut open = portfolio.list();
    open.retain(|project| !project.work.state.is_closed());
    open.sort_by_key(|project| nearness(project.work.state));
    open.into_iter()
        .map(|project| (project.core.id.clone(), project.core.name.clone()))
        .collect()
}

/// The projects in hand, or every one with `all`.
pub(crate) fn list(services: &Services, all: bool) -> Reply {
    let portfolio = services.projects.portfolio();
    let shown = if all { portfolio.list() } else { portfolio.current() };
    Reply::Projects {
        projects: shown.into_iter().map(row).collect(),
    }
}

fn row(project: &Project) -> ProjectRow {
    ProjectRow {
        id: project.core.id.0.clone(),
        name: project.core.name.clone(),
        state: project.work.state.as_str().to_string(),
        start: project.work.start.map(|day| day.to_string()),
        target: project.work.target.map(|day| day.to_string()),
    }
}

/// Rename a project, say where its work stands, or date it: all of it, or
/// (when one part is refused) none.
pub(crate) fn edit(services: &Services, env: &Env, edit: &ProjectEdit) -> Result<Reply, Failure> {
    let project = find(services, &edit.project)?;
    let actions = changes(&project, edit, env.today())?;
    if actions.is_empty() {
        return Err(Failure::Input(
            "say what to change about the project: its name, state, start or target".into(),
        ));
    }
    let mut after = services.projects.portfolio();
    for action in &actions {
        after = after.apply(App::Task, action)?;
    }
    for action in actions {
        services.projects.execute(App::Task, action)?;
    }
    Ok(Reply::Done {
        id: Some(project.core.id.0),
    })
}

/// The actions `edit` comes to.
fn changes(project: &Project, edit: &ProjectEdit, today: Date) -> Result<Vec<ProjectAction>, Failure> {
    let id = &project.core.id;
    let mut actions = Vec::new();
    if let Some(name) = &edit.name {
        actions.push(ProjectAction::Rename {
            id: id.clone(),
            name: name.clone(),
        });
    }
    if let Some(word) = &edit.state {
        actions.push(ProjectAction::SetState {
            id: id.clone(),
            state: state(word)?,
        });
    }
    if edit.start.is_some() || edit.target.is_some() {
        // The action sets both dates: the one nobody mentioned stays.
        actions.push(ProjectAction::SetDates {
            id: id.clone(),
            start: dated(edit.start.as_deref(), project.work.start, today)?,
            target: dated(edit.target.as_deref(), project.work.target, today)?,
        });
    }
    Ok(actions)
}

/// The date an argument leaves: `have` when nothing was said.
fn dated(said: Option<&str>, have: Option<Date>, today: Date) -> Result<Option<Date>, Failure> {
    match said {
        Some(text) => words::or_none(text, |text| words::day(text, today)),
        None => Ok(have),
    }
}

/// The state a word names, `hold` and `cancel` too.
fn state(word: &str) -> Result<State, Failure> {
    let said = word.trim().to_ascii_lowercase().replace(' ', "_");
    let state = match said.as_str() {
        "hold" => Some(State::OnHold),
        "cancel" => Some(State::Cancelled),
        said => State::parse(said),
    };
    state.ok_or_else(|| Failure::Input(format!("{word:?} is not a state: active, on_hold, done, cancelled or stale")))
}
