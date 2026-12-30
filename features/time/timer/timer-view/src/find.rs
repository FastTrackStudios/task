//! Finding what to work on: the to-dos and projects that match what was
//! typed, and the work done lately, each ready to start a timer on. The
//! matcher is old Task's `fuzzy.rs`, with its tests.

use std::collections::BTreeSet;

use project::Project;
use timer::{EntryId, For};

use crate::rows::Stores;

/// A match this good holds the words as typed, not only their letters in order.
const WHOLE: i64 = 1_000;

/// Something a timer can be started on, or an entry filed under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Tells it from the others in a list.
    pub key: String,
    /// How it reads.
    pub name: String,
    /// The project a to-do is in.
    pub under: Option<String>,
    pub on: For,
    /// What the entry says it was: a to-do's title; nothing for a project,
    /// which is a place to file it and not what was done.
    pub what: String,
}

/// Score `needle` against `haystack`, case ignored: `None` when its letters
/// are not all there in order. A whole match beats scattered letters, an
/// earlier or tighter one a later or looser one.
pub fn fuzzy_match(needle: &str, haystack: &str) -> Option<i64> {
    let needle: Vec<char> = needle.trim().to_lowercase().chars().collect();
    let haystack: Vec<char> = haystack.to_lowercase().chars().collect();
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    if let Some(at) = haystack.windows(needle.len()).position(|part| part == needle.as_slice()) {
        return Some(2 * WHOLE - (count(at) * 4 + count(haystack.len() - needle.len())).min(WHOLE));
    }
    let mut score = 0;
    let mut from = 0;
    for (nth, letter) in needle.iter().enumerate() {
        let gap = haystack.iter().skip(from).position(|other| other == letter)?;
        score += if nth > 0 && gap == 0 { 12 } else { 4 };
        score -= count(gap).min(6);
        from += gap + 1;
    }
    Some(score)
}

fn project_choice(project: &Project) -> Choice {
    Choice {
        key: format!("project:{}", project.core.id.0),
        name: project.core.name.clone(),
        under: None,
        on: For::Project(project.core.id.0.clone()),
        what: String::new(),
    }
}

/// The open to-dos and the projects that match `query`, best first, `most` of
/// them. With nothing typed: the current projects, then the to-dos, soonest
/// due first. Scattered letters count only while nothing matches whole.
pub fn choices(query: &str, stores: &Stores, most: usize) -> Vec<Choice> {
    let mut todos: Vec<&todo::Todo> = stores.todos.iter().filter(|todo| todo.is_open()).collect();
    todos.sort_by_key(|todo| (todo.due.is_none(), todo.due, todo.title.to_lowercase()));
    let todos = todos.into_iter().map(|todo| Choice {
        key: format!("todo:{}", todo.id.0),
        name: todo.title.clone(),
        under: todo
            .project
            .as_ref()
            .and_then(|project| stores.project_name(&project.0))
            .map(str::to_string),
        on: For::Todo(todo.id.0.clone()),
        what: todo.title.clone(),
    });
    if query.trim().is_empty() {
        let projects = stores.portfolio.current().into_iter().map(project_choice);
        return projects.chain(todos).take(most).collect();
    }
    let projects = stores
        .portfolio
        .list()
        .into_iter()
        .filter(|project| !project.work.state.is_closed())
        .map(project_choice);
    let mut found: Vec<(i64, Choice)> = projects
        .chain(todos)
        .filter_map(|choice| fuzzy_match(query, &choice.name).map(|score| (score, choice)))
        .collect();
    if found.iter().any(|(score, _)| *score >= WHOLE) {
        found.retain(|(score, _)| *score >= WHOLE);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.into_iter().take(most).map(|(_, choice)| choice).collect()
}

/// The work done lately, each once, newest first, `most` of it: what to
/// switch back to. The entry `but` (the running one) and its work are left out.
pub fn lately(stores: &Stores, but: Option<&EntryId>, most: usize) -> Vec<Choice> {
    let mut seen: BTreeSet<(String, For)> = BTreeSet::new();
    if let Some(running) = but.and_then(|id| stores.log.get(id)) {
        seen.insert((running.description.clone(), running.on.clone()));
    }
    let mut entries: Vec<&timer::Entry> = stores.log.iter().collect();
    entries.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| a.id.cmp(&b.id)));
    let mut out = Vec::new();
    for entry in entries {
        if out.len() >= most {
            break;
        }
        // Work with no name and no place is nothing to go back to.
        let Some(name) = stores.what(entry) else { continue };
        if !seen.insert((entry.description.clone(), entry.on.clone())) {
            continue;
        }
        out.push(Choice {
            key: format!("entry:{}", entry.id.0),
            under: stores.under(&entry.on).filter(|under| *under != name),
            name,
            on: entry.on.clone(),
            what: entry.description.clone(),
        });
    }
    out
}

/// The line the arrow keys mark next, of `count`: nothing is marked until an
/// arrow is pressed, so Enter starts the words as typed.
pub fn mark(at: Option<usize>, down: bool, count: usize) -> Option<usize> {
    match (at, down) {
        _ if count == 0 => None,
        (None, true) => Some(0),
        (Some(at), true) => Some((at + 1).min(count - 1)),
        (Some(at), false) => at.checked_sub(1),
        (None, false) => None,
    }
}

#[cfg(test)]
mod tests {
    use project::{App, Portfolio, ProjectAction, ProjectId};
    use time::Instant;
    use timer::{Entry, TimerLog};
    use todo::{Todo, TodoList};

    use super::*;

    fn stores() -> Stores {
        let mut mix = Todo::new("t1", "Mix the bridge", Instant(0));
        mix.project = Some(ProjectId("p1".into()));
        let mut done = Todo::new("t2", "Mix the intro", Instant(0));
        done.status = todo::Status::Done;
        let log = Todo::new("t3", "Login page", Instant(0));
        let old = Todo::new("t4", "Large old gate", Instant(0));
        let create = ProjectAction::Create {
            id: ProjectId("p1".into()),
            name: "Album mixes".into(),
            kind: String::new(),
            created: 0,
        };
        Stores {
            log: TimerLog::new(),
            todos: TodoList::from_todos([mix, done, log, old]),
            portfolio: Portfolio::new().apply(App::Task, &create).expect("created"),
        }
    }

    fn names(found: &[Choice]) -> Vec<&str> {
        found.iter().map(|choice| choice.name.as_str()).collect()
    }

    #[test]
    fn nothing_typed_and_letters_missing_match_nothing() {
        assert_eq!(fuzzy_match("", "anything"), None);
        assert_eq!(fuzzy_match("   ", "anything"), None);
        assert_eq!(fuzzy_match("xyz", "fix the login bug"), None);
        assert_eq!(fuzzy_match("bug fix", "fix the bug"), None);
    }

    #[test]
    fn case_is_ignored_and_scattered_letters_still_match() {
        assert!(fuzzy_match("FIX", "fix the login bug").is_some());
        assert!(fuzzy_match("fix", "Fix The Login Bug").is_some());
        assert!(fuzzy_match("flb", "fix login bug").is_some());
    }

    #[test]
    fn whole_beats_scattered_and_early_beats_late() {
        let score = |needle: &str, haystack: &str| fuzzy_match(needle, haystack).expect("a match");
        assert!(score("log", "login page") > score("log", "large old gate"));
        assert!(score("fix", "fix the login bug") > score("fix", "hotfix for login"));
        // However late in however long a title, a whole match stays one.
        assert!(score("end", &format!("{} end", "word ".repeat(400))) >= WHOLE);
    }

    #[test]
    fn typing_finds_open_todos_and_projects() {
        let stores = stores();
        let found = choices("mix", &stores, 8);
        assert_eq!(names(&found), ["Mix the bridge", "Album mixes"]);
        assert_eq!(found[0].under.as_deref(), Some("Album mixes"));
        assert_eq!((&found[0].on, found[0].what.as_str()), (&For::Todo("t1".into()), "Mix the bridge"));
        assert_eq!((&found[1].on, found[1].what.as_str()), (&For::Project("p1".into()), ""));
        assert_eq!(names(&choices("log", &stores, 8)), ["Login page"]);
        assert_eq!(names(&choices("lgp", &stores, 8)), ["Login page"]);
    }

    #[test]
    fn nothing_typed_offers_projects_then_todos() {
        let stores = stores();
        assert_eq!(names(&choices("", &stores, 3)), ["Album mixes", "Large old gate", "Login page"]);
    }

    #[test]
    fn arrows_mark_a_line_and_leave_the_list_at_the_top() {
        assert_eq!(mark(None, true, 3), Some(0));
        assert_eq!(mark(Some(2), true, 3), Some(2));
        assert_eq!(mark(Some(1), false, 3), Some(0));
        assert_eq!(mark(Some(0), false, 3), None);
        assert_eq!(mark(None, false, 3), None);
        assert_eq!(mark(Some(1), true, 0), None);
    }

    #[test]
    fn the_work_done_lately_comes_once_and_without_the_running_one() {
        let entry = |id: &str, start: i64, what: &str, on: For| Entry {
            id: EntryId(id.into()),
            start: Instant(start),
            end: Some(Instant(start + 60)),
            description: what.into(),
            on,
            clocked: None,
            project: None,
        };
        let mut stores = stores();
        stores.log = TimerLog::from_entries([
            entry("a", 100, "Mix the bridge", For::Todo("t1".into())),
            entry("b", 200, "Emails", For::None),
            entry("c", 300, "Mix the bridge", For::Todo("t1".into())),
            entry("d", 400, "", For::None),
            entry("e", 500, "", For::Project("p1".into())),
        ]);
        assert_eq!(names(&lately(&stores, None, 5)), ["Album mixes", "Mix the bridge", "Emails"]);
        assert_eq!(names(&lately(&stores, Some(&EntryId("c".into())), 1)), ["Album mixes"]);
        assert_eq!(names(&lately(&stores, Some(&EntryId("c".into())), 5)), ["Album mixes", "Emails"]);
    }
}
