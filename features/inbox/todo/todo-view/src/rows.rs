//! What the to-do screens draw, as owned values computed from the stores:
//! the list's sections, the board's columns and the filter sheet's facets.
//! One pure function, so the screen holds the stores outside reactive state
//! and sets one signal per thing drawn. Only the layout on screen is
//! computed, and a row knows nothing of the others, so a change to one to-do
//! redraws one row.

use std::collections::{BTreeMap, BTreeSet};

use project::ProjectId;
use time::Date;
use timer::{For, TimerLog};
use today::{Section as Day, classify, sort_bucket, sort_queue};
use todo::{Priority, Status, Todo, TodoId, TodoList};

use crate::{
    Layout,
    board::{
        COLUMNS, Column, Facet, Filters, Held, Here, View, column_of, context_name, days_late, due_pill, estimate_word, facets_of, filter,
        late_label, priority_word, title_case,
    },
    remember::Folds,
};

/// The stores as last heard.
#[derive(Debug, Clone, Default)]
pub struct Stores {
    pub list: TodoList,
    pub log: TimerLog,
    /// The projects' names.
    pub names: Vec<(ProjectId, String)>,
}

/// One to-do as a row or card reads.
#[derive(Debug, Clone, PartialEq)]
pub struct RowData {
    pub id: TodoId,
    /// How far under its parent it stands: 0 for one on its own.
    pub depth: u8,
    pub title: String,
    pub status: Status,
    pub priority: Priority,
    /// The due pill's words and classes.
    pub due: Option<(String, &'static str)>,
    pub late: Option<String>,
    /// The day it was due, once that is past: "Friday", "Sunday 20".
    pub was_due: Option<String>,
    pub project: Option<String>,
    pub tags: Vec<String>,
    /// Without the `@`.
    pub contexts: Vec<String>,
    pub moving: bool,
    pub estimate: Option<String>,
    /// "Waiting on Sam, 4d".
    pub waiting: Option<String>,
    pub repeats: bool,
    /// What it is a subtask of, when that is not the row above it.
    pub parent: Option<String>,
    /// Subtasks `(done, all)`.
    pub subtasks: Option<(usize, usize)>,
    /// Its subtasks stand right under it, so they can be folded away.
    pub nested: bool,
    /// Not sorted yet: the row offers its project.
    pub unsorted: bool,
}

/// The sections of the list, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Today,
    /// On someone else, whatever its date.
    Waiting,
    Upcoming,
    /// Open, and says neither when, where nor what for.
    Unsorted,
    Anytime,
    Done,
}

/// What a phone's row says under its title, in one line: the words, and
/// whether they are a warning.
pub fn facts(row: &RowData) -> Vec<(String, bool)> {
    let urgent = matches!(row.priority, Priority::High | Priority::Critical) && !row.status.is_terminal();
    let due = row.due.as_ref().filter(|_| row.late.is_none()).map(|(label, _)| label.clone());
    let mut out: Vec<(String, bool)> = Vec::new();
    out.extend(row.was_due.clone().map(|day| (day, true)));
    out.extend(urgent.then(|| (title_case(priority_word(row.priority)), true)));
    // Today says it already, by where the row stands.
    out.extend(due.filter(|label| label != "Today").map(|label| (label, false)));
    let quiet = [
        (row.status == Status::Cancelled).then(|| "Won't do".to_string()),
        row.waiting.clone(),
        row.subtasks.map(|(done, all)| format!("{done} of {all}")),
        row.estimate.clone(),
        row.project.clone(),
        row.parent.clone(),
        row.repeats.then(|| "repeats".to_string()),
    ];
    out.extend(quiet.into_iter().flatten().map(|word| (word, false)));
    out.extend(row.contexts.iter().map(|context| (format!("@{context}"), false)));
    out.extend(row.tags.iter().map(|tag| (format!("#{tag}"), false)));
    out
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Today,
        Kind::Waiting,
        Kind::Upcoming,
        Kind::Unsorted,
        Kind::Anytime,
        Kind::Done,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Today => "Today",
            Kind::Waiting => "Waiting",
            Kind::Upcoming => "Upcoming",
            Kind::Unsorted => "Unsorted",
            Kind::Anytime => "Anytime",
            Kind::Done => "Done",
        }
    }

    /// How many rows it draws before "Show more": the latest twenty of what
    /// is done, and no more of the rest than stays quick.
    pub fn page(self) -> usize {
        if self == Kind::Done { 20 } else { 80 }
    }
}

/// A run of rows, under a heading of its own where a section has several.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// A project's name.
    pub heading: Option<String>,
    pub count: usize,
    pub rows: Vec<RowData>,
}

/// One section of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub kind: Kind,
    pub count: usize,
    /// Whether it is open until someone folds it.
    pub open_at_first: bool,
    pub groups: Vec<Group>,
}

/// Everything the list or the board draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    /// The list's sections, the empty ones left out; none on the board.
    pub sections: Vec<Section>,
    /// The late ones in Today, for the band that moves them all.
    pub late: Vec<TodoId>,
    /// The board's columns, all of them; none on the list.
    pub board: Vec<(Column, Vec<RowData>)>,
    pub held: Held,
    pub facets: Vec<Facet>,
    /// How many are drawn (or a "Show more" away).
    pub count: usize,
    /// How many there are, finished ones too.
    pub total: usize,
}

/// What a fold is kept under.
pub fn group_key(kind: Kind, heading: Option<&str>) -> String {
    match heading {
        Some(heading) => format!("{}/{heading}", kind.label()),
        None => kind.label().to_string(),
    }
}

/// What the fold of a to-do's subtasks is kept under.
pub fn subtasks_key(id: &TodoId) -> String {
    format!("todo/{id}")
}

/// What reading a row takes, worked out once for all of them.
struct Reader<'a> {
    stores: &'a Stores,
    /// Only what runs now: a log is long, and every row asks.
    log: TimerLog,
    /// Subtasks `(done, all)` by parent.
    subtasks: BTreeMap<&'a TodoId, (usize, usize)>,
    today: Date,
}

impl<'a> Reader<'a> {
    fn new(stores: &'a Stores, today: Date) -> Reader<'a> {
        let mut subtasks: BTreeMap<&TodoId, (usize, usize)> = BTreeMap::new();
        for todo in stores.list.iter() {
            if let Some(parent) = &todo.parent {
                let (done, all) = subtasks.entry(parent).or_default();
                *done += usize::from(!todo.is_open());
                *all += 1;
            }
        }
        Reader {
            stores,
            log: TimerLog::from_entries(stores.log.running()),
            subtasks,
            today,
        }
    }

    fn moving(&self, todo: &Todo) -> bool {
        self.log.in_progress(&For::Todo(todo.id.0.clone()))
    }

    /// The name of a to-do's project, when there is one by that id.
    fn project(&self, todo: &Todo) -> Option<&'a str> {
        let id = todo.project.as_ref()?;
        self.stores
            .names
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, name)| name.as_str())
    }

    fn row(&self, todo: &Todo, depth: u8) -> RowData {
        let parent = todo.parent.as_ref().filter(|_| depth == 0);
        RowData {
            id: todo.id.clone(),
            depth,
            title: todo.title.clone(),
            status: todo.status,
            priority: todo.priority,
            due: todo.due.map(|due| due_pill(due, self.today, !todo.is_open())),
            late: days_late(todo, self.today).map(late_label),
            was_due: days_late(todo, self.today)
                .and(todo.due)
                .map(|due| kit::format::was_due(due, self.today)),
            project: self.project(todo).map(str::to_string),
            tags: todo.tags.iter().cloned().collect(),
            contexts: todo.contexts.iter().map(|context| context_name(context)).collect(),
            moving: self.moving(todo),
            estimate: todo.estimate.map(estimate_word),
            waiting: todo
                .waiting
                .as_ref()
                .map(|waiting| format!("Waiting on {}, {}d", waiting.person.name(), waiting.days(self.today))),
            repeats: todo.repeat.is_some(),
            parent: parent.and_then(|id| self.stores.list.get(id)).map(|parent| parent.title.clone()),
            subtasks: self.subtasks.get(&todo.id).copied(),
            nested: false,
            unsorted: false,
        }
    }
}

/// Compute what to draw. The board always has its finished columns, so
/// hiding what is finished is the list's alone.
pub fn shown(stores: &Stores, filters: &Filters, layout: Layout, today: Date, here: &Here) -> Shown {
    let reader = Reader::new(stores, today);
    let filters = Filters {
        active: filters.active && layout == Layout::List,
        // The board has a column for each.
        view: if layout == Layout::Board { View::Active } else { filters.view },
        ..filters.clone()
    };
    let visible = filter(&stores.list, &reader.log, &stores.names, &filters, today, here);
    let open: Vec<&Todo> = stores.list.iter().filter(|todo| todo.is_open()).collect();
    let mut out = Shown {
        count: visible.shown.len() + visible.triage.len(),
        held: visible.held,
        facets: facets_of(&open, &stores.names),
        total: stores.list.len(),
        ..Shown::default()
    };
    match layout {
        Layout::List => {
            out.sections = sections(&reader, &visible.shown, &visible.triage, &filters);
            if filters.view == View::Someday {
                out.sections
                    .retain(|section| matches!(section.kind, Kind::Unsorted | Kind::Anytime));
                out.count = out.sections.iter().map(|section| section.count).sum();
            }
            out.late = out
                .sections
                .iter()
                .filter(|section| section.kind == Kind::Today)
                .flat_map(|section| section.groups.iter().flat_map(|group| &group.rows))
                .filter(|row| row.late.is_some())
                .map(|row| row.id.clone())
                .collect();
        }
        Layout::Board => {
            let all: Vec<&Todo> = visible.shown.iter().chain(&visible.triage).copied().collect();
            out.board = board(&reader, &all, &filters);
        }
    }
    out
}

/// The board's columns: what is open in the list's order, what is finished
/// with the latest first.
fn board(reader: &Reader, todos: &[&Todo], filters: &Filters) -> Vec<(Column, Vec<RowData>)> {
    COLUMNS
        .iter()
        .map(|column| {
            let mut cards: Vec<&Todo> = todos
                .iter()
                .copied()
                .filter(|todo| column_of(todo, reader.moving(todo)) == *column)
                .collect();
            arrange(&mut cards, reader, filters, matches!(column, Column::Done | Column::Cancelled));
            (*column, cards.into_iter().map(|todo| reader.row(todo, 0)).collect())
        })
        .collect()
}

/// Put one section's to-dos in order.
fn arrange(todos: &mut [&Todo], reader: &Reader, filters: &Filters, finished: bool) {
    sort_bucket(todos, &reader.log);
    if finished {
        todos.sort_by_key(|todo| std::cmp::Reverse(todo.completed_on));
    }
    filters.sort.arrange(todos);
}

/// The section each to-do says it is in, by id.
type Own<'a> = BTreeMap<&'a TodoId, (Kind, &'a Todo)>;

fn sections(reader: &Reader, shown: &[&Todo], unsorted: &[&Todo], filters: &Filters) -> Vec<Section> {
    let own: Own = shown
        .iter()
        .map(|todo| {
            let kind = match classify(todo, reader.moving(todo), reader.today) {
                Day::Today => Kind::Today,
                Day::Waiting => Kind::Waiting,
                Day::Upcoming => Kind::Upcoming,
                Day::Anytime => Kind::Anytime,
                Day::Done => Kind::Done,
            };
            (&todo.id, (kind, *todo))
        })
        .chain(unsorted.iter().map(|todo| (&todo.id, (Kind::Unsorted, *todo))))
        .collect();
    let settled: Vec<(Kind, &Todo)> = shown.iter().chain(unsorted).map(|todo| (settle(todo, &own), *todo)).collect();
    let only_unsorted = settled.iter().all(|(kind, _)| matches!(kind, Kind::Unsorted | Kind::Done));
    let narrowed = filters.on() > 0;
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let mut todos: Vec<&Todo> = settled.iter().filter(|(have, _)| *have == kind).map(|(_, todo)| *todo).collect();
            if todos.is_empty() {
                return None;
            }
            if kind == Kind::Today {
                // The whole list says which project is being worked on, also
                // when a filter hides the to-do its clock runs on.
                sort_queue(&mut todos, &reader.stores.list, &reader.log);
                filters.sort.arrange(&mut todos);
            } else {
                arrange(&mut todos, reader, filters, kind == Kind::Done);
            }
            Some(Section {
                kind,
                count: todos.len(),
                // What was searched for is never behind a fold.
                open_at_first: match kind {
                    Kind::Unsorted => only_unsorted || narrowed || filters.view != View::Active,
                    Kind::Done => narrowed || filters.view == View::Done,
                    _ => true,
                },
                groups: groups(reader, kind, todos),
            })
        })
        .collect()
}

/// The section a to-do is drawn in: a subtask that says nothing about when
/// is where its parent is, so a plan stays in one piece.
fn settle(todo: &Todo, own: &Own) -> Kind {
    let mut at = &todo.id;
    let mut kind = Kind::Anytime;
    // Two devices can put to-dos under each other; the count ends that walk.
    for _ in 0..=own.len() {
        let Some((mine, here)) = own.get(at) else {
            return kind;
        };
        kind = *mine;
        let Some(parent) = here.parent.as_ref().filter(|_| kind == Kind::Anytime) else {
            return kind;
        };
        if own.get(parent).is_none_or(|(above, _)| *above == Kind::Done) {
            return kind;
        }
        at = parent;
    }
    kind
}

/// A section's rows, each family together. Anytime has no dates to go by, so
/// it is by project, the ones without last; the others are one run.
fn groups(reader: &Reader, kind: Kind, todos: Vec<&Todo>) -> Vec<Group> {
    let families = families(todos);
    let mut out: Vec<Group> = Vec::new();
    let mut at = 0;
    for (index, (depth, todo)) in families.iter().enumerate() {
        let mut row = reader.row(todo, *depth);
        row.nested = families.get(index + 1).is_some_and(|(next, _)| next > depth);
        row.unsorted = kind == Kind::Unsorted && *depth == 0;
        if *depth == 0 {
            let heading = row.project.clone().filter(|_| kind == Kind::Anytime);
            at = out.iter().position(|group| group.heading == heading).unwrap_or_else(|| {
                out.push(Group {
                    heading,
                    count: 0,
                    rows: Vec::new(),
                });
                out.len() - 1
            });
        }
        let group = &mut out[at];
        group.count += 1;
        group.rows.push(row);
    }
    if out.len() == 1 {
        out[0].heading = None;
        return out;
    }
    out.sort_by_key(|group| (group.heading.is_none(), group.heading.as_ref().map(|name| name.to_lowercase())));
    for group in &mut out {
        // The heading already says it.
        for row in &mut group.rows {
            if row.project == group.heading {
                row.project = None;
            }
        }
        group.heading.get_or_insert_with(|| "No project".to_string());
    }
    out
}

/// Parents in their order, each followed by all that is under it, with how
/// deep it stands. One whose parent isn't here stands on its own.
fn families(todos: Vec<&Todo>) -> Vec<(u8, &Todo)> {
    let present: BTreeSet<&TodoId> = todos.iter().map(|todo| &todo.id).collect();
    let mut under: BTreeMap<&TodoId, Vec<&Todo>> = BTreeMap::new();
    let mut waiting: Vec<(u8, &Todo)> = Vec::new();
    for todo in todos.iter().copied() {
        match todo.parent.as_ref().filter(|parent| present.contains(parent)) {
            Some(parent) => under.entry(parent).or_default().push(todo),
            None => waiting.push((0, todo)),
        }
    }
    waiting.reverse();
    let mut out = Vec::with_capacity(todos.len());
    while let Some((depth, todo)) = waiting.pop() {
        out.push((depth, todo));
        if let Some(subtasks) = under.remove(&todo.id) {
            waiting.extend(subtasks.into_iter().rev().map(|subtask| (depth.saturating_add(1), subtask)));
        }
    }
    // Two devices can put to-dos under each other: still show them.
    out.extend(under.into_values().flatten().map(|todo| (0, todo)));
    out
}

/// The part of a section that is drawn: the first `limit` rows of what isn't
/// folded away, and how many more there are.
pub fn cut(section: &Section, folds: &Folds, limit: usize) -> (Vec<Group>, usize) {
    let mut room = limit;
    let mut left = 0;
    let mut out = Vec::new();
    for group in &section.groups {
        let key = group_key(section.kind, group.heading.as_deref());
        let open = group.heading.is_none() || folds.is_open(&key, true);
        let mut rows = Vec::new();
        let mut folded_at: Option<u8> = None;
        for row in group.rows.iter().filter(|_| open) {
            if folded_at.is_some_and(|depth| row.depth > depth) {
                continue;
            }
            folded_at = (row.nested && !folds.is_open(&subtasks_key(&row.id), true)).then_some(row.depth);
            if room == 0 {
                left += 1;
            } else {
                room -= 1;
                rows.push(row.clone());
            }
        }
        if !rows.is_empty() || !open {
            out.push(Group {
                heading: group.heading.clone(),
                count: group.count,
                rows,
            });
        }
    }
    (out, left)
}

#[cfg(test)]
mod tests {
    use time::Instant;

    use super::*;

    const TODAY: &str = "2026-12-11";

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn todo(id: &str, change: impl FnOnce(&mut Todo)) -> Todo {
        let mut todo = Todo::new(id, id, Instant(0));
        change(&mut todo);
        todo
    }

    fn stores(todos: impl IntoIterator<Item = Todo>) -> Stores {
        Stores {
            list: TodoList::from_todos(todos),
            log: TimerLog::new(),
            names: ["House", "Album"]
                .map(|name| (ProjectId(name.to_lowercase()), name.to_string()))
                .to_vec(),
        }
    }

    fn list(stores: &Stores, filters: &Filters) -> Shown {
        shown(stores, filters, Layout::List, day(TODAY), &Here::default())
    }

    fn ids(section: &Section) -> Vec<(&str, u8)> {
        section
            .groups
            .iter()
            .flat_map(|group| &group.rows)
            .map(|row| (row.id.0.as_str(), row.depth))
            .collect()
    }

    fn kinds(shown: &Shown) -> Vec<Kind> {
        shown.sections.iter().map(|section| section.kind).collect()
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
        let stores = Stores {
            list: list.clone(),
            log: log.clone(),
            names: Vec::new(),
        };
        let out = shown(&stores, &Filters::default(), Layout::List, day("2026-12-11"), &Here::default());
        let page: Vec<&str> = out.sections[0].groups[0].rows.iter().map(|row| row.id.0.as_str()).collect();
        let queue = today::queue(&list, &log, day("2026-12-11"));
        assert_eq!(page, queue.iter().map(|todo| todo.id.0.as_str()).collect::<Vec<_>>());
        assert_eq!(page, ["same", "older"]);
    }

    #[test]
    fn overdue_leads_and_subtasks_follow_their_parent() {
        let out = list(
            &stores([
                todo("p", |todo| todo.due = Some(day("2026-12-20"))),
                todo("c", |todo| {
                    todo.due = Some(day("2026-12-21"));
                    todo.parent = Some(TodoId("p".into()));
                }),
                todo("late", |todo| todo.due = Some(day("2026-12-08"))),
            ]),
            &Filters::default(),
        );
        assert_eq!(kinds(&out), [Kind::Today, Kind::Upcoming]);
        assert_eq!(out.sections[0].groups[0].rows[0].late.as_deref(), Some("3d late"));
        assert_eq!(out.late, [TodoId("late".into())]);
        assert_eq!(ids(&out.sections[1]), [("p", 0), ("c", 1)]);
        let parent = &out.sections[1].groups[0].rows[0];
        assert!(parent.nested && parent.subtasks == Some((0, 1)));
        assert!(out.board.is_empty(), "only the layout on screen is worked out");
    }

    #[test]
    fn a_subtask_without_a_date_is_where_its_parent_is() {
        let under = |parent: &str| Some(TodoId(parent.to_string()));
        let out = list(
            &stores([
                todo("plan", |todo| todo.due = Some(day(TODAY))),
                todo("step", |todo| todo.parent = under("plan")),
                todo("part", |todo| todo.parent = under("step")),
                todo("later", |todo| {
                    todo.parent = under("plan");
                    todo.due = Some(day("2026-12-30"));
                }),
            ]),
            &Filters::default(),
        );
        assert_eq!(ids(&out.sections[0]), [("plan", 0), ("step", 1), ("part", 2)]);
        assert_eq!(ids(&out.sections[1]), [("later", 0)], "a date of its own puts it where that is");
        assert_eq!(out.sections[1].groups[0].rows[0].parent.as_deref(), Some("plan"));
    }

    #[test]
    fn unsorted_is_folded_below_what_is_dated() {
        let loose = todo("loose", |_| {});
        let dated = todo("dated", |todo| todo.due = Some(day("2026-12-20")));
        let filed = todo("filed", |todo| todo.project = Some(ProjectId("house".into())));
        let out = list(&stores([loose.clone(), dated, filed]), &Filters::default());
        assert_eq!(kinds(&out), [Kind::Upcoming, Kind::Unsorted, Kind::Anytime]);
        assert!(!out.sections[1].open_at_first && out.sections[1].groups[0].rows[0].unsorted);
        let alone = list(&stores([loose.clone()]), &Filters::default());
        assert!(alone.sections[0].open_at_first, "a page with nothing else on it shows them");
        let searched = Filters {
            search: "loose".into(),
            ..Filters::default()
        };
        assert!(list(&stores([loose]), &searched).sections[0].open_at_first);
    }

    #[test]
    fn anytime_is_by_project_with_the_loose_ones_last() {
        let on = |project: &str| Some(ProjectId(project.to_string()));
        let out = list(
            &stores([
                todo("a", |todo| todo.project = on("house")),
                todo("b", |todo| todo.project = on("album")),
                todo("c", |todo| {
                    todo.contexts.insert("@home".into());
                }),
                todo("d", |todo| todo.parent = Some(TodoId("a".into()))),
            ]),
            &Filters {
                relevant: false,
                ..Filters::default()
            },
        );
        let headings: Vec<Option<&str>> = out.sections[0].groups.iter().map(|group| group.heading.as_deref()).collect();
        assert_eq!(headings, [Some("Album"), Some("House"), Some("No project")]);
        assert_eq!(ids(&out.sections[0]), [("b", 0), ("a", 0), ("d", 1), ("c", 0)]);
        assert_eq!(out.sections[0].groups[0].rows[0].project, None, "the heading says it");
    }

    #[test]
    fn done_is_folded_with_the_latest_first() {
        let done = |id: &str, on: &str| {
            let on = day(on);
            todo(id, |todo| {
                todo.status = Status::Done;
                todo.completed_on = Some(on);
            })
        };
        let stores = stores([done("old", "2026-11-01"), done("new", "2026-12-10")]);
        assert!(list(&stores, &Filters::default()).sections.is_empty());
        let out = list(
            &stores,
            &Filters {
                active: false,
                ..Filters::default()
            },
        );
        assert_eq!(ids(&out.sections[0]), [("new", 0), ("old", 0)]);
        assert!(!out.sections[0].open_at_first);
        let board = shown(&stores, &Filters::default(), Layout::Board, day(TODAY), &Here::default());
        assert_eq!(board.board.len(), COLUMNS.len());
        assert!(
            board.board.iter().any(|(column, rows)| *column == Column::Done && rows.len() == 2),
            "the board's Done is never empty for being hidden"
        );
    }

    #[test]
    fn folded_rows_are_left_out_and_the_rest_wait_for_show_more() {
        let under = |parent: &str| Some(TodoId(parent.to_string()));
        let dated = |id: &str| todo(id, |todo| todo.due = Some(day(TODAY)));
        let out = list(
            &stores([
                dated("a"),
                todo("a1", |todo| todo.parent = under("a")),
                todo("a2", |todo| todo.parent = under("a")),
                dated("b"),
                dated("c"),
            ]),
            &Filters::default(),
        );
        let drawn = |folds: &Folds, limit: usize| {
            let (groups, left) = cut(&out.sections[0], folds, limit);
            let ids: Vec<String> = groups.iter().flat_map(|group| &group.rows).map(|row| row.id.0.clone()).collect();
            (ids, left)
        };
        assert_eq!(drawn(&Folds::default(), 80).0, ["a", "a1", "a2", "b", "c"]);
        assert_eq!(drawn(&Folds::default(), 2), (vec!["a".into(), "a1".into()], 3));
        let folded = Folds::default().toggled(&subtasks_key(&TodoId("a".into())), true);
        assert_eq!(drawn(&folded, 2), (vec!["a".into(), "b".into()], 1));
    }

    #[test]
    fn two_to_dos_under_each_other_still_show() {
        let out = list(
            &stores([
                todo("a", |todo| todo.parent = Some(TodoId("b".into()))),
                todo("b", |todo| todo.parent = Some(TodoId("a".into()))),
            ]),
            &Filters::default(),
        );
        assert_eq!(ids(&out.sections[0]).len(), 2);
    }
}
