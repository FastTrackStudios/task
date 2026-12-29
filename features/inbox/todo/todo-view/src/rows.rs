//! What the to-do screens draw, as owned values computed from the stores:
//! the grouped list, the triage strip, the board's columns and the filter
//! sheet's facets. One pure function, so the screen holds the session
//! outside reactive state and sets one signal per thing drawn.

use project::ProjectId;
use time::Date;
use timer::{For, TimerLog};
use todo::{Priority, Status, Todo, TodoList, arrange_families};

use crate::board::{Column, Facet, Filters, Held, Here, columns, days_late, due_pill, estimate_word, facets_of, filter, late_label};

/// One to-do as a row or card reads.
#[derive(Debug, Clone, PartialEq)]
pub struct RowData {
    pub id: String,
    pub depth: u8,
    pub title: String,
    pub status: Status,
    pub priority: Priority,
    /// The due pill's words and classes.
    pub due: Option<(String, &'static str)>,
    pub late: Option<String>,
    pub project: Option<String>,
    pub contexts: Vec<String>,
    pub moving: bool,
    pub estimate: Option<String>,
    /// "Waiting on Sam, 4d".
    pub waiting: Option<String>,
    /// Subtasks `(done, all)`.
    pub subtasks: Option<(usize, usize)>,
}

/// A titled run of rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub label: String,
    pub rows: Vec<RowData>,
}

/// Everything the list and the board draw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub groups: Vec<Group>,
    pub triage: Vec<RowData>,
    pub board: Vec<(Column, Vec<RowData>)>,
    pub held: Held,
    pub facets: Vec<Facet>,
    pub total: usize,
}

fn row_of(todo: &Todo, depth: u8, all: &TodoList, log: &TimerLog, names: &[(ProjectId, String)], today: Date) -> RowData {
    let kids = all.children(&todo.id);
    RowData {
        id: todo.id.0.clone(),
        depth,
        title: todo.title.clone(),
        status: todo.status,
        priority: todo.priority,
        due: todo.due.map(|due| due_pill(due, today, !todo.is_open())),
        late: days_late(todo, today).map(late_label),
        project: todo
            .project
            .as_ref()
            .and_then(|id| names.iter().find(|(known, _)| known == id).map(|(_, name)| name.clone())),
        contexts: todo.contexts.iter().cloned().collect(),
        moving: log.in_progress(&For::Todo(todo.id.0.clone())),
        estimate: todo.estimate.map(estimate_word),
        waiting: todo
            .waiting
            .as_ref()
            .map(|waiting| format!("Waiting on {}, {}d", waiting.person.name(), waiting.days(today))),
        subtasks: (!kids.is_empty()).then(|| (kids.iter().filter(|kid| !kid.is_open()).count(), kids.len())),
    }
}

/// Compute what to draw.
pub fn shown(list: &TodoList, log: &TimerLog, names: &[(ProjectId, String)], filters: &Filters, today: Date, here: &Here) -> Shown {
    let everything: Vec<&Todo> = list.iter().collect();
    let facets = facets_of(&everything, names);
    let visible = filter(list, log, filters, today, here);
    let row = |todo: &Todo, depth: u8| row_of(todo, depth, list, log, names, today);

    let kept = TodoList::from_todos(visible.shown.iter().map(|todo| (*todo).clone()));
    let mut sections = today::sections(&kept, log, today, names);
    // The whole list says which project is being worked on, also when a
    // filter hides the to-do its clock runs on.
    today::sort_queue(&mut sections.today, list, log);
    let family = |todos: &[&Todo]| -> Vec<RowData> {
        arrange_families(todos.to_vec(), |todo| todo.id.clone(), |todo| todo.parent.clone())
            .into_iter()
            .map(|(depth, todo)| row(todo, depth))
            .collect()
    };
    let mut groups = Vec::new();
    let mut push = |label: String, todos: &[&Todo]| {
        if !todos.is_empty() {
            groups.push(Group {
                label,
                rows: family(todos),
            });
        }
    };
    push("Today".into(), &sections.today);
    push("Waiting".into(), &sections.waiting);
    push("Upcoming".into(), &sections.upcoming);
    for (project, todos) in &sections.anytime {
        push(project.clone().unwrap_or_else(|| "Anytime".into()), todos);
    }
    push("Done".into(), &sections.done);

    let all_visible: Vec<&Todo> = visible.shown.iter().chain(visible.triage.iter()).copied().collect();
    let board = columns(&all_visible, log)
        .into_iter()
        .map(|(column, cards)| (column, cards.into_iter().map(|todo| row(todo, 0)).collect()))
        .collect();
    Shown {
        groups,
        triage: visible.triage.iter().map(|todo| row(todo, 0)).collect(),
        board,
        held: visible.held,
        facets,
        total: list.len(),
    }
}

#[cfg(test)]
mod tests {
    use time::Instant;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    #[test]
    fn the_page_and_today_agree_when_a_filter_hides_the_todo_being_timed() {
        let mix = Some(ProjectId("mix".into()));
        let mut timed = Todo::new("timed", "Comp vocals", Instant(0));
        timed.project = mix.clone();
        timed.status = Status::Done;
        let mut same = Todo::new("same", "Bounce stems", Instant(0));
        same.project = mix;
        same.due = Some(day("2026-12-11"));
        let mut older = Todo::new("older", "Master review", Instant(0));
        older.due = Some(day("2026-12-01"));
        let list = TodoList::from_todos([timed, same, older]);
        let log = TimerLog::new()
            .apply(&timer::TimerAction::Start {
                id: timer::EntryId("e".into()),
                at: Instant(0),
                description: String::new(),
                on: For::Todo("timed".into()),
            })
            .expect("started");
        let out = shown(&list, &log, &[], &Filters::default(), day("2026-12-11"), &Here::default());
        let page: Vec<&str> = out.groups[0].rows.iter().map(|row| row.id.as_str()).collect();
        let queue = today::queue(&list, &log, day("2026-12-11"));
        assert_eq!(page, queue.iter().map(|todo| todo.id.0.as_str()).collect::<Vec<_>>());
        assert_eq!(page, ["same", "older"]);
    }

    #[test]
    fn overdue_leads_and_subtasks_follow_their_parent() {
        let mut late = Todo::new("late", "Send invoice", Instant(0));
        late.due = Some(day("2026-12-08"));
        let mut parent = Todo::new("p", "Plan release", Instant(0));
        parent.due = Some(day("2026-12-20"));
        let mut child = Todo::new("c", "Write notes", Instant(0));
        child.due = Some(day("2026-12-21"));
        child.parent = Some(parent.id.clone());
        let list = TodoList::from_todos([parent, child, late]);
        let out = shown(
            &list,
            &TimerLog::new(),
            &[],
            &Filters::default(),
            day("2026-12-11"),
            &Here::default(),
        );
        assert_eq!(out.groups[0].label, "Today");
        assert_eq!(out.groups[0].rows[0].late.as_deref(), Some("3d late"));
        let upcoming = &out.groups[1].rows;
        assert_eq!(
            (upcoming[0].id.as_str(), upcoming[0].depth, upcoming[0].subtasks),
            ("p", 0, Some((0, 1)))
        );
        assert_eq!((upcoming[1].id.as_str(), upcoming[1].depth), ("c", 1));
        assert_eq!(out.board.len(), 5);
    }
}
