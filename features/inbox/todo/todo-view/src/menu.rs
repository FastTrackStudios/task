//! Everything a row can have done to it, in one menu: a long press on a
//! phone, a right click or the row's "..." on a desk. When it is due, how
//! much it matters, its project, its clock, who it waits on, and how it ends.
//! Nothing here asks "are you sure": what takes something away can be undone
//! from its toast.

use dioxus::prelude::*;
use kit::environment::use_environment;
use lucide_dioxus::{Ban, CalendarDays, CircleCheck, Folder, FolderPlus, Hourglass, Play, RotateCcw, Square, Trash, UserRound, X};
use people::Person;
use project::ProjectId;
use timer::{For, Timers as _};
use todo::{Priority, Status, TodoId, TodoList, Todos as _};

use crate::{
    TodoServices,
    board::{Act, COLUMNS, Column, column_of, next_monday, priority_word, title_case},
    detail::picked_day,
    panel::{AT_POINTER, Caption, Field, Hairline, IN_THE_MIDDLE, Line, Panel, Pick, use_typing},
};

/// Which of its pages the menu is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Main,
    Projects,
    /// Who it waits on.
    Who,
}

/// The menu that is open: whose, on which page, and where the pointer was.
/// No place means the middle of the screen: a key or a finger opened it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuAt {
    pub id: TodoId,
    pub page: Page,
    pub at: Option<(f64, f64)>,
}

impl MenuAt {
    /// Where a click was; a "click" of the Enter key has no place.
    pub fn place(x: f64, y: f64) -> Option<(f64, f64)> {
        (x > 0.0 || y > 0.0).then_some((x, y))
    }
}

/// The people already waited on, by name: the ones to offer first.
fn people_in(list: &TodoList) -> Vec<Person> {
    let mut people: Vec<Person> = Vec::new();
    for waiting in list.iter().filter_map(|todo| todo.waiting.as_ref()) {
        if !people.iter().any(|known| known.name().eq_ignore_ascii_case(waiting.person.name())) {
            people.push(waiting.person.clone());
        }
    }
    people.sort_by_key(|person| person.name().to_lowercase());
    people
}

/// Whether `name` is what was typed, or has it somewhere in it.
fn found(name: &str, typed: &str) -> bool {
    name.to_lowercase().contains(&typed.trim().to_lowercase())
}

/// The project Enter files it under: the one called just what was typed, else
/// the first that was found.
fn entered(hits: &[(ProjectId, String)], typed: &str) -> Option<ProjectId> {
    hits.iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(typed))
        .or_else(|| hits.first())
        .map(|(id, _)| id.clone())
}

/// The menu of one to-do.
#[component]
pub(crate) fn RowMenu(
    services: TodoServices,
    at: MenuAt,
    /// On the board, it can also be put in a column.
    on_board: bool,
    names: Vec<(ProjectId, String)>,
    on_act: EventHandler<(TodoId, Act)>,
    /// Makes a project, and says its id if it could.
    on_new_project: Callback<String, Option<ProjectId>>,
    on_close: EventHandler<()>,
) -> Element {
    let environment = use_environment();
    let mut page = use_signal(|| at.page);
    let todo = use_hook(|| services.todos.get(at.id.clone()));
    let moving = use_hook(|| services.timers.log().in_progress(&For::Todo(at.id.0.clone())));
    let people = use_hook(|| people_in(&services.todos.list()));
    let mut due = use_signal(|| todo.as_ref().and_then(|todo| todo.due));
    let act = use_callback({
        let id = at.id.clone();
        move |act: Act| on_act.call((id.clone(), act))
    });
    let pick = use_callback(move |picked: Act| {
        // Closed first: some of these open a menu of their own.
        on_close.call(());
        act.call(picked);
    });

    let Some(todo) = todo else {
        return rsx! {};
    };
    let today = environment.today();
    let (place, style) = match at.at {
        Some((x, y)) => (
            AT_POINTER,
            format!("--menu-x: min({x:.0}px, calc(100vw - 19rem)); --menu-y: max(0.5rem, min({y:.0}px, calc(100vh - 31rem)));"),
        ),
        None => (IN_THE_MIDDLE, String::new()),
    };
    let title = match page() {
        Page::Main => todo.title.clone(),
        Page::Projects => "Project".to_string(),
        Page::Who => "Waiting on whom?".to_string(),
    };
    let open = todo.is_open();
    let project = todo
        .project
        .as_ref()
        .and_then(|id| names.iter().find(|(known, _)| known == id))
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    let waits_on = todo
        .waiting
        .as_ref()
        .map(|waiting| waiting.person.name().to_string())
        .unwrap_or_default();
    let days = [
        ("Today", Some(today)),
        ("Tomorrow", today.plus_days(1)),
        ("Next week", next_monday(today)),
    ];
    let clock = if moving {
        rsx! { Square { size: 16 } }
    } else {
        rsx! { Play { size: 17 } }
    };
    let ending = if open {
        rsx! { CircleCheck { size: 17 } }
    } else {
        rsx! { RotateCcw { size: 17 } }
    };
    let due_value = due().map(|day| day.to_string()).unwrap_or_default();
    rsx! {
        Panel { title, place, style, typing: page() != Page::Main, on_close,
            match page() {
                Page::Projects => rsx! {
                    Projects {
                        names: names.clone(),
                        current: todo.project.clone(),
                        on_pick: move |project| pick.call(Act::Project(project)),
                        on_new: move |name: String| {
                            if let Some(id) = on_new_project.call(name) {
                                pick.call(Act::Project(Some(id)));
                            }
                        },
                    }
                },
                Page::Who => rsx! {
                    Who { people: people.clone(), on_pick: move |person| pick.call(Act::WaitOn(person)) }
                },
                Page::Main => rsx! {
                    if open {
                        Caption { label: "Due" }
                        div { class: "flex flex-wrap items-center gap-2 px-1",
                            for (word, day) in days {
                                Pick { key: "{word}", label: word, on: due() == day, on_pick: move |()| pick.call(Act::Due(day)) }
                            }
                            label { class: "inline-flex min-h-11 items-center gap-2 rounded-full border border-border px-3.5 text-muted-foreground md:min-h-8 md:px-3",
                                CalendarDays { size: 15 }
                                // The menu stays: a date is typed or rolled
                                // a part at a time, and each part says so.
                                input {
                                    r#type: "date",
                                    class: "min-w-0 bg-transparent text-[15px] text-foreground outline-none md:text-[13px]",
                                    aria_label: "Due on",
                                    value: "{due_value}",
                                    onchange: move |event| {
                                        if let Some(day) = picked_day(&event.value()) {
                                            due.set(day);
                                            act.call(Act::Due(day));
                                        }
                                    },
                                }
                            }
                            if due().is_some() {
                                Pick { label: "No date", on: false, on_pick: move |()| pick.call(Act::Due(None)) }
                            }
                        }
                        Caption { label: "Priority" }
                        div { class: "flex flex-wrap items-center gap-2 px-1",
                            for priority in [Priority::Critical, Priority::High, Priority::Normal, Priority::Low] {
                                Pick {
                                    key: "{priority_word(priority)}",
                                    label: title_case(priority_word(priority)),
                                    on: todo.priority == priority,
                                    on_pick: move |()| pick.call(Act::Priority(priority)),
                                }
                            }
                        }
                    }
                    if on_board {
                        Caption { label: "Move to" }
                        div { class: "flex flex-wrap items-center gap-2 px-1",
                            for column in COLUMNS {
                                Pick {
                                    key: "{column.label()}",
                                    label: column.label(),
                                    on: column_of(&todo, moving) == column,
                                    on_pick: move |()| pick.call(Act::To(column)),
                                }
                            }
                        }
                    }
                    if open || on_board {
                        Hairline {}
                    }
                    Line {
                        label: "Project",
                        icon: rsx! { Folder { size: 17 } },
                        note: project,
                        on_pick: move |()| page.set(Page::Projects),
                    }
                    if open {
                        Line {
                            label: if moving { "Stop the clock" } else { "Start the clock" },
                            icon: clock,
                            on_pick: move |()| pick.call(Act::Track),
                        }
                        Line {
                            label: "Waiting on",
                            icon: rsx! { UserRound { size: 17 } },
                            note: waits_on,
                            on_pick: move |()| page.set(Page::Who),
                        }
                        if todo.status == Status::Waiting {
                            Line {
                                label: "Stop waiting",
                                icon: rsx! { Hourglass { size: 17 } },
                                on_pick: move |()| pick.call(Act::To(Column::Open)),
                            }
                        }
                    }
                    Hairline {}
                    Line {
                        label: if open { "Complete" } else { "Reopen" },
                        icon: ending,
                        on_pick: move |()| pick.call(Act::Toggle),
                    }
                    if open {
                        Line {
                            label: "Won't do",
                            icon: rsx! { Ban { size: 17 } },
                            on_pick: move |()| pick.call(Act::Cancel),
                        }
                    }
                    Line {
                        label: "Delete",
                        icon: rsx! { Trash { size: 17 } },
                        loud: true,
                        on_pick: move |()| pick.call(Act::Delete),
                    }
                },
            }
        }
    }
}

/// The projects to file it under, found by typing; a name there is none by
/// is offered as a new one.
#[component]
fn Projects(
    names: Vec<(ProjectId, String)>,
    current: Option<ProjectId>,
    on_pick: EventHandler<Option<ProjectId>>,
    on_new: EventHandler<String>,
) -> Element {
    let typing = use_typing(String::new);
    let text = typing.text().trim().to_string();
    let hits: Vec<(ProjectId, String)> = names.iter().filter(|(_, name)| found(name, &text)).cloned().collect();
    let is_new = !text.is_empty() && !names.iter().any(|(_, name)| name.eq_ignore_ascii_case(&text));
    let meant = entered(&hits, &text);
    let filed = current.is_some();
    rsx! {
        Field {
            typing,
            placeholder: "Find or add a project",
            on_enter: {
                let text = text.clone();
                move |()| {
                    if text.is_empty() {
                        return;
                    }
                    match meant.clone() {
                        Some(id) => on_pick.call(Some(id)),
                        None => on_new.call(text.clone()),
                    }
                }
            },
        }
        if filed && text.is_empty() {
            Line { label: "No project", icon: rsx! { X { size: 17 } }, on_pick: move |()| on_pick.call(None) }
        }
        for (id, name) in hits {
            Line {
                key: "{id.0}",
                label: name,
                icon: rsx! { Folder { size: 17 } },
                on: current.as_ref() == Some(&id),
                on_pick: move |()| on_pick.call(Some(id.clone())),
            }
        }
        if is_new {
            Line {
                label: "New project: {text}",
                icon: rsx! { FolderPlus { size: 17 } },
                on_pick: move |()| on_new.call(text.clone()),
            }
        }
    }
}

/// Who to wait on: someone waited on before, or a name typed.
#[component]
fn Who(people: Vec<Person>, on_pick: EventHandler<Person>) -> Element {
    let typing = use_typing(String::new);
    let text = typing.text().trim().to_string();
    let hits: Vec<Person> = people.iter().filter(|person| found(person.name(), &text)).cloned().collect();
    let known = people.iter().find(|person| person.name().eq_ignore_ascii_case(&text)).cloned();
    let named = known.clone().or_else(|| Person::named(&text).ok());
    let is_new = known.is_none() && named.is_some();
    rsx! {
        Field {
            typing,
            placeholder: "Waiting on whom?",
            on_enter: {
                let named = named.clone();
                move |()| {
                    if let Some(person) = named.clone() {
                        on_pick.call(person);
                    }
                }
            },
        }
        if let Some(person) = named.filter(|_| is_new) {
            Line {
                label: person.name().to_string(),
                icon: rsx! { UserRound { size: 17 } },
                on_pick: move |()| on_pick.call(person.clone()),
            }
        }
        for person in hits {
            Line {
                key: "{person.name()}",
                label: person.name().to_string(),
                icon: rsx! { UserRound { size: 17 } },
                on_pick: move |()| on_pick.call(person.clone()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use time::Instant;
    use todo::{Todo, Waiting};

    use super::*;

    #[test]
    fn people_waited_on_are_offered_once_by_name() {
        let on = |id: &str, name: &str| {
            let mut todo = Todo::new(id, id, Instant(0));
            todo.status = Status::Waiting;
            todo.waiting = Some(Waiting {
                person: Person::named(name).expect("a name"),
                asked_on: "2026-12-11".parse().expect("a date"),
            });
            todo
        };
        let list = TodoList::from_todos([on("1", "Sam"), on("2", "ana"), on("3", "sam"), Todo::new("4", "x", Instant(0))]);
        let names: Vec<String> = people_in(&list).iter().map(|person| person.name().to_string()).collect();
        assert_eq!(names, ["ana", "Sam"]);
        assert!(found("Going Home", " home") && !found("Going Home", "gone"));
    }

    #[test]
    fn enter_files_under_the_project_called_just_that() {
        let hits = [("1", "Big House"), ("2", "House")].map(|(id, name)| (ProjectId(id.into()), name.to_string()));
        assert_eq!(entered(&hits, "house"), Some(ProjectId("2".into())));
        assert_eq!(entered(&hits, "hou"), Some(ProjectId("1".into())), "else the first found");
        assert_eq!(entered(&[], "hou"), None);
    }

    #[test]
    fn a_menu_opened_with_a_key_has_no_place() {
        assert_eq!(MenuAt::place(0.0, 0.0), None);
        assert_eq!(MenuAt::place(12.0, 40.0), Some((12.0, 40.0)));
    }
}
