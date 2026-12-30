//! The to-do screens: the grouped list, the board (kanban), the quick-add
//! line with its live preview, and one to-do in full.
//!
//! Ported from old Task's `tasks.rs`, `task_board.rs`, `kanban.rs`,
//! `task_detail.rs` and `task_sort.rs` (PARITY `ui.todo.*`). The meaning of
//! every gesture (what a drop on a column does, what a key does, what the
//! chips hold back) is a pure function in [`board`]; this file only draws
//! and sends. "In progress" is a running timer, never a status.
//!
//! **Handed in:** [`TodoServices`], and `kit::KitProvider` above it.
//! **The session lives outside reactive state** (the lists, in a hook); the
//! signals are the things drawn: what the list shows, the open to-do, the
//! chips.

pub mod board;
pub mod detail;
pub mod rows;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    environment::{Environment, use_environment},
    signals::{same_handle, set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::{Check, ChevronLeft, ChevronRight, Circle, Plus, Timer as TimerIcon};
use people::Creator;
use project::{ProjectId, ProjectsRef};
use timer::{EntryId, For, TimerAction, TimerLog, TimersRef};
use todo::{Todo, TodoAction, TodoId, TodoList, TodosRef};

use board::{Column, Filters, Here, Keyed, Move, Press, apply_key, drop_on, key_for, priority_pill, toast_for};
pub use detail::TodoDetail;
use rows::{RowData, Shown, shown};

/// What the to-do screens read and write, handed in by the app.
#[derive(Clone)]
pub struct TodoServices {
    pub todos: TodosRef,
    pub timers: TimersRef,
    pub projects: ProjectsRef,
    /// Who I am: what a quick-added to-do is "created by".
    pub me: Creator,
}

impl PartialEq for TodoServices {
    fn eq(&self, other: &TodoServices) -> bool {
        same_handle(&self.todos, &other.todos)
            && same_handle(&self.timers, &other.timers)
            && same_handle(&self.projects, &other.projects)
            && self.me == other.me
    }
}

/// How the to-dos are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    List,
    Board,
}

/// The stores as last heard, held outside reactive state.
#[derive(Default)]
struct Session {
    list: TodoList,
    log: TimerLog,
    names: Vec<(ProjectId, String)>,
}

impl Session {
    fn shown(&self, filters: &Filters, environment: &Environment) -> Shown {
        let zoned = environment.zoned_now();
        let here = Here {
            location: filters.location.clone(),
            device: "computer".into(),
            minute: u16::try_from(zoned.local().time.seconds_since_midnight() / 60).unwrap_or(0),
        };
        shown(&self.list, &self.log, &self.names, filters, zoned.date(), &here)
    }
}

/// Send an action, and say what it did with an Undo where undoing is honest.
fn send(services: &TodoServices, toasts: &mut kit::toast::Toasts, action: TodoAction) {
    use todo::Todos as _;
    let before = match &action {
        TodoAction::Complete { id, .. } | TodoAction::Cancel { id } | TodoAction::Delete { id } => services.todos.get(id.clone()),
        _ => None,
    };
    let undo = services.todos.list().undo_of(&action);
    match services.todos.execute(action.clone()) {
        Ok(()) => {
            if let Some((undo, title)) = undo.zip(before.and_then(|before| toast_for(&action, &before))) {
                let back = services.clone();
                // The page can be gone by the time it is tapped.
                let undo = Callback::leak(move |()| {
                    let _ = back.todos.execute(back.todos.list().undo_over(&undo));
                });
                toasts.show(&title, None, Some(undo));
            }
        }
        Err(why) => toasts.show("Could not do that", Some(&why.to_string()), None),
    }
}

/// Start or stop the clock on a to-do: switching from whatever ran.
fn track(services: &TodoServices, environment: &Environment, id: &TodoId, title: &str, moving: bool) {
    use timer::Timers as _;
    let at = environment.now();
    let action = if moving {
        TimerAction::Stop {
            at,
            id: None,
            on: Some(For::Todo(id.0.clone())),
        }
    } else {
        TimerAction::Switch {
            id: EntryId(environment.new_id()),
            at,
            description: title.to_string(),
            on: For::Todo(id.0.clone()),
        }
    };
    let _ = services.timers.execute(action);
}

/// The to-do list screen: header with the layout and chips, the quick-add
/// line, then the list or the board; a to-do opens in full over it.
#[component]
pub fn TodoView(services: TodoServices, #[props(default)] layout: Layout) -> Element {
    use project::Projects as _;
    use timer::Timers as _;
    use todo::Todos as _;
    let environment = use_environment();
    let device = kit::device::use_device();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let filters = use_signal(|| Filters {
        active: device.flag("todo.filter.active", true),
        relevant: device.flag("todo.filter.relevant", true),
        location: device.get("todo.location").unwrap_or_default(),
        ..Filters::default()
    });
    let first = use_hook(|| {
        let mut session = session.borrow_mut();
        session.list = services.todos.list();
        session.log = services.timers.log();
        session.names = names_of(&services.projects.portfolio());
        session.shown(&filters.peek(), &environment)
    });
    let mut drawn = use_signal(|| first.clone());
    let mut open = use_signal(|| None::<String>);
    let mut detail = use_signal(|| None::<Todo>);
    let mut layout = use_signal(|| layout);

    let redraw = {
        let session = session.clone();
        let environment = environment.clone();
        move || {
            let next = session.borrow().shown(&filters.peek(), &environment);
            set_if_changed(&mut drawn, next);
            let id = open.peek().clone();
            let todo = id.and_then(|id| session.borrow().list.get(&TodoId(id)).cloned());
            set_if_changed(&mut detail, todo);
        }
    };
    let (mut on_todos, mut on_timers, mut on_projects) = (redraw.clone(), redraw.clone(), redraw.clone());
    let (todos_session, timers_session, projects_session) = (session.clone(), session.clone(), session.clone());
    let (a, b, c) = (services.clone(), services.clone(), services.clone());
    use_feed(
        move || a.todos.changes(),
        move |list| {
            todos_session.borrow_mut().list = list;
            on_todos();
        },
    );
    use_feed(
        move || b.timers.changes(),
        move |log| {
            timers_session.borrow_mut().log = log;
            on_timers();
        },
    );
    use_feed(
        move || c.projects.changes(),
        move |portfolio| {
            projects_session.borrow_mut().names = names_of(&portfolio);
            on_projects();
        },
    );
    let mut refilter = redraw.clone();
    let set_filters = {
        let device = device.clone();
        let mut filters = filters;
        move |next: Filters| {
            device.set_flag("todo.filter.active", next.active);
            device.set_flag("todo.filter.relevant", next.relevant);
            device.set("todo.location", &next.location);
            filters.set(next);
            refilter();
        }
    };

    if let Some(todo) = detail() {
        return rsx! {
            TodoDetail {
                services: services.clone(),
                todo,
                on_close: move |()| {
                    open.set(None);
                    detail.set(None);
                },
            }
        };
    }

    let current = filters();
    let held_note = drawn.read().held.note();
    rsx! {
        div { class: "mx-auto flex w-full max-w-5xl flex-col gap-3 px-4 pt-5 pb-6 sm:px-8",
            div { class: "flex flex-wrap items-center gap-2",
                h1 { class: "text-xl font-semibold", "To-dos" }
                span { class: "flex-1" }
                {
                    let mut flip = set_filters.clone();
                    let now = current.clone();
                    rsx! {
                        Chip { label: "Active", on: current.active, on_toggle: move |on| flip(Filters { active: on, ..now.clone() }) }
                    }
                }
                {
                    let mut flip = set_filters.clone();
                    let now = current.clone();
                    rsx! {
                        Chip { label: "Relevant", on: current.relevant, on_toggle: move |on| flip(Filters { relevant: on, ..now.clone() }) }
                    }
                }
                Chip { label: "List", on: layout() == Layout::List, on_toggle: move |_| layout.set(Layout::List) }
                Chip { label: "Board", on: layout() == Layout::Board, on_toggle: move |_| layout.set(Layout::Board) }
            }
            if let Some(note) = held_note {
                p { class: "text-xs text-muted-foreground", "{note}" }
            }
            QuickAdd { services: services.clone(), names: session.borrow().names.clone() }
            if !drawn.read().triage.is_empty() {
                div { class: "rounded-xl border border-border bg-card p-2",
                    p { class: "px-2 pb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground", "Unsorted" }
                    for row in drawn.read().triage.iter().cloned() {
                        TodoRow { key: "{row.id}", services: services.clone(), row, on_open: move |id| open.set(Some(id)) }
                    }
                }
            }
            if layout() == Layout::List {
                if drawn.read().total == 0 {
                    p { class: "py-24 text-center text-[15px] text-muted-foreground", "No to-dos yet. Add one above." }
                }
                for group in drawn.read().groups.iter().cloned() {
                    section { key: "{group.label}", class: "flex flex-col",
                        h2 { class: "px-2 pt-3 pb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground", "{group.label}" }
                        for row in group.rows {
                            TodoRow { key: "{row.id}", services: services.clone(), row, on_open: move |id| open.set(Some(id)) }
                        }
                    }
                }
                if let Some(phrase) = drawn.read().held.phrase() {
                    p { class: "px-2 pt-3 text-xs text-muted-foreground", "{phrase}" }
                }
            } else {
                Kanban { services: services.clone(), columns: drawn.read().board.clone(), on_open: move |id| open.set(Some(id)) }
            }
        }
    }
}

fn names_of(portfolio: &project::Portfolio) -> Vec<(ProjectId, String)> {
    portfolio
        .list()
        .into_iter()
        .map(|project| (project.core.id.clone(), project.core.name.clone()))
        .collect()
}

/// A toggle chip in the header.
#[component]
fn Chip(label: String, on: bool, on_toggle: EventHandler<bool>) -> Element {
    let tone = if on {
        "bg-primary/15 text-primary border-primary/40"
    } else {
        "text-muted-foreground border-border"
    };
    rsx! {
        button {
            class: "rounded-full border px-3 py-1 text-xs {tone}",
            "aria-pressed": "{on}",
            onclick: move |_| on_toggle.call(!on),
            "{label}"
        }
    }
}

/// The quick-add line: what is typed is read live (title, tags, contexts,
/// project, priority, due, estimate) and shown as chips before Enter.
#[component]
fn QuickAdd(services: TodoServices, names: Vec<(ProjectId, String)>) -> Element {
    use todo::Todos as _;
    let environment = use_environment();
    let mut toasts = use_toasts();
    let mut text = use_signal(String::new);
    let preview = capture_parser::parse_known(&text(), environment.zoned_now().local(), &names);
    let chips = preview_chips(&preview);
    let known = names.clone();
    let submit = {
        let services = services.clone();
        let environment = environment.clone();
        move || {
            let words = text.peek().trim().to_string();
            if words.is_empty() {
                return;
            }
            let now = environment.zoned_now().local();
            let draft = capture_parser::parse_known(&words, now, &known);
            let mut todo = draft.todo(&environment.new_id(), environment.now(), services.me.clone(), &known);
            draft.place(&mut todo, &words, now.date, &environment.zone(), &environment);
            match services.todos.execute(TodoAction::Add { todo }) {
                Ok(()) => text.set(String::new()),
                Err(why) => toasts.show("Could not add that", Some(&why.to_string()), None),
            }
        }
    };
    let on_enter = submit.clone();
    let mut on_click = submit;
    rsx! {
        div { class: "flex flex-col gap-1",
            div { class: "flex items-center gap-2 rounded-xl border border-border bg-card px-3 py-2",
                Plus { size: 16 }
                input {
                    class: "flex-1 bg-transparent text-[15px] outline-none",
                    placeholder: "Add a to-do: pay rent !high ~30m tomorrow @home",
                    value: "{text}",
                    oninput: move |event| text.set(event.value()),
                    onkeydown: move |event| {
                        if event.key().to_string() == "Enter" {
                            let mut go = on_enter.clone();
                            go();
                        }
                    },
                }
                button { class: "text-xs text-primary", onclick: move |_| on_click(), "Add" }
            }
            if !chips.is_empty() {
                div { class: "flex flex-wrap gap-1.5 px-1",
                    for chip in chips {
                        span { key: "{chip}", class: "rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground", "{chip}" }
                    }
                }
            }
        }
    }
}

/// What the quick-add line understood, as chips (nothing for plain words).
pub fn preview_chips(draft: &capture_parser::Draft) -> Vec<String> {
    let mut chips = Vec::new();
    chips.extend(draft.tags.iter().map(|tag| format!("#{tag}")));
    chips.extend(draft.contexts.iter().map(|context| format!("@{context}")));
    chips.extend(draft.projects.iter().map(|project| format!("+{project}")));
    if let Some(priority) = draft.priority {
        chips.push(format!("!{}", board::priority_word(priority)));
    }
    if let Some(due) = draft.due {
        chips.push(format!("due {}", kit::format::date_short(due)));
    }
    if let Some(at) = draft.at {
        chips.push(format!("at {at}"));
    }
    if let Some(length) = draft.length.filter(|length| draft.estimate != Some(*length)) {
        chips.push(format!("for {}", board::estimate_word(length)));
    }
    if let Some(estimate) = draft.estimate {
        chips.push(format!("~{}", board::estimate_word(estimate)));
    }
    if let Some(repeat) = &draft.repeat {
        chips.push(format!("repeats {}", repeat.rule));
    }
    chips
}

/// One row of the list.
#[component]
fn TodoRow(services: TodoServices, row: RowData, on_open: EventHandler<String>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let done = !matches!(row.status, todo::Status::Open | todo::Status::Waiting);
    let indent = if row.depth > 0 { "pl-8" } else { "" };
    let strike = if done { "line-through text-muted-foreground" } else { "" };
    let id = row.id.clone();
    let title = row.title.clone();
    let moving = row.moving;
    let toggle = {
        let (services, id, environment) = (services.clone(), id.clone(), environment.clone());
        move |_| {
            use todo::Todos as _;
            if let Some(todo) = services.todos.get(TodoId(id.clone())) {
                send(&services, &mut toasts, todo::click(&todo, environment.today()));
            }
        }
    };
    let keys = {
        let (services, id, environment) = (services.clone(), id.clone(), environment.clone());
        move |event: KeyboardEvent| {
            use todo::Todos as _;
            let key = event.key().to_string();
            let Some(key) = key_for(&key, event.modifiers().shift()) else {
                return;
            };
            let Some(todo) = services.todos.get(TodoId(id.clone())) else {
                return;
            };
            match apply_key(key, &todo, moving, environment.today()) {
                Keyed::Todo(action) => send(&services, &mut toasts, action),
                Keyed::Track => track(&services, &environment, &todo.id, &todo.title, moving),
                Keyed::Open => on_open.call(id.clone()),
                Keyed::Help | Keyed::Moves(_) => {}
            }
        }
    };
    rsx! {
        div {
            class: "group flex items-center gap-3 rounded-lg px-2 py-2 hover:bg-muted/50 {indent}",
            tabindex: "0",
            onkeydown: keys,
            button {
                class: "shrink-0 text-muted-foreground",
                "aria-label": if done { "Reopen" } else { "Complete" },
                onclick: toggle,
                if done { Check { size: 18 } } else { Circle { size: 18 } }
            }
            button { class: "flex min-w-0 flex-1 flex-col items-start text-left", onclick: move |_| on_open.call(id.clone()),
                span { class: "truncate text-[15px] {strike}", "{title}" }
                span { class: "flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground",
                    if let Some(late) = row.late.clone() {
                        span { class: "font-semibold text-rose-400", "{late}" }
                    }
                    if let Some((label, tone)) = row.due.clone() {
                        if row.late.is_none() {
                            span { class: "rounded-full px-1.5 {tone}", "{label}" }
                        }
                    }
                    if let Some(project) = row.project.clone() {
                        span { "{project}" }
                    }
                    for context in row.contexts.clone() {
                        span { key: "{context}", "@{context}" }
                    }
                    if let Some(estimate) = row.estimate.clone() {
                        span { "{estimate}" }
                    }
                    if let Some(waiting) = row.waiting.clone() {
                        span { class: "text-amber-400", "{waiting}" }
                    }
                    if let Some((finished, all)) = row.subtasks {
                        span { "{finished}/{all} subtasks" }
                    }
                }
            }
            if row.priority != todo::Priority::None && row.priority != todo::Priority::Normal {
                span { class: "rounded-full px-2 py-0.5 text-xs {priority_pill(row.priority)}", "{board::priority_word(row.priority)}" }
            }
            button {
                class: if moving { "text-sky-400" } else { "text-muted-foreground opacity-0 group-hover:opacity-100" },
                "aria-label": if moving { "Stop the clock" } else { "Start the clock" },
                onclick: {
                    let (services, environment, title) = (services.clone(), environment.clone(), row.title.clone());
                    let id = TodoId(row.id.clone());
                    move |_| track(&services, &environment, &id, &title, moving)
                },
                TimerIcon { size: 16 }
            }
        }
    }
}

/// The board: a column per status, cards that drag between them (or step
/// with the arrows on a card). What a drop does is [`board::drop_on`].
#[component]
fn Kanban(services: TodoServices, columns: Vec<(Column, Vec<RowData>)>, on_open: EventHandler<String>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let mut press = use_signal(|| None::<Press>);
    let mut lifted = use_signal(|| false);
    let mut over = use_signal(|| None::<Column>);
    let moved = {
        let (services, environment) = (services.clone(), environment.clone());
        move |id: &str, from: Column, to: Column| {
            use todo::Todos as _;
            let Some(todo) = services.todos.get(TodoId(id.to_string())) else {
                return;
            };
            for step in drop_on(&todo, from, to, environment.today()) {
                match step {
                    Move::Todo(action) => send(&services, &mut toasts, action),
                    Move::Start(id) => track(&services, &environment, &id, &todo.title, false),
                    Move::Stop => track(&services, &environment, &todo.id, &todo.title, true),
                    Move::NeedsPerson => on_open.call(todo.id.0.clone()),
                    Move::Stay => {}
                }
            }
        }
    };
    let mut release = {
        let mut moved = moved.clone();
        move || {
            if let Some(held) = press.peek().clone()
                && let Some((from, to)) = held.released_over(*lifted.peek(), *over.peek())
            {
                moved(&held.card.0, from, to);
            }
            press.set(None);
            lifted.set(false);
            over.set(None);
        }
    };
    let mut release_up = release.clone();
    rsx! {
        div {
            class: "grid grid-cols-1 gap-3 md:grid-cols-5",
            onmousemove: move |event| {
                if let Some(held) = press.peek().clone() {
                    let at = event.client_coordinates();
                    if !*lifted.peek() && held.lifted_at(at.x, at.y) {
                        lifted.set(true);
                    }
                }
            },
            onmouseup: move |_| release_up(),
            onmouseleave: move |_| release(),
            for (column, cards) in columns {
                div {
                    key: "{column.label()}",
                    class: "flex min-h-24 flex-col gap-2 rounded-xl border border-border bg-card/50 p-2",
                    "data-column": "{column.label()}",
                    onmouseenter: move |_| over.set(Some(column)),
                    div { class: "flex items-center gap-2 px-1 text-xs font-medium text-muted-foreground",
                        span { class: "size-2 rounded-full {column.dot()}" }
                        "{column.label()}"
                        span { class: "ml-auto", "{cards.len()}" }
                    }
                    for card in cards {
                        div {
                            key: "{card.id}",
                            class: "rounded-lg border border-border bg-background p-2 text-sm",
                            onmousedown: {
                                let id = card.id.clone();
                                move |event| {
                                    let at = event.client_coordinates();
                                    press.set(Some(Press { card: TodoId(id.clone()), from: column, x: at.x, y: at.y }));
                                }
                            },
                            div { class: "flex items-center gap-1",
                                if let Some(back) = column.step(-1) {
                                    button {
                                        "aria-label": "Move to {back.label()}",
                                        onclick: {
                                            let id = card.id.clone();
                                            let mut moved = moved.clone();
                                            move |_| moved(&id, column, back)
                                        },
                                        ChevronLeft { size: 14 }
                                    }
                                }
                                button { class: "min-w-0 flex-1 truncate text-left", onclick: { let id = card.id.clone(); move |_| on_open.call(id.clone()) }, "{card.title}" }
                                if let Some(next) = column.step(1) {
                                    button {
                                        "aria-label": "Move to {next.label()}",
                                        onclick: {
                                            let id = card.id.clone();
                                            let mut moved = moved.clone();
                                            move |_| moved(&id, column, next)
                                        },
                                        ChevronRight { size: 14 }
                                    }
                                }
                            }
                            if let Some((label, tone)) = card.due.clone() {
                                span { class: "mt-1 inline-block rounded-full px-1.5 text-xs {tone}", "{label}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
