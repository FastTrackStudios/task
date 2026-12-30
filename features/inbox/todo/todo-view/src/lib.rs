//! The to-do screens: the list by section, the board (kanban), the add line
//! with its live preview, and one to-do in full.
//!
//! Ported from old Task's `tasks.rs`, `tasks_app.rs`, `list.rs`, `row.rs`,
//! `kanban.rs`, `quick_add.rs` and `task_detail.rs` (PARITY `ui.todo.*`). The
//! meaning of every gesture (what a drop on a column does, what a key does,
//! what the chips hold back, what an Undo puts back) is a pure function in
//! [`board`], and what is drawn is one in [`rows`]; the rest only draws and
//! sends. "In progress" is a running timer, never a status.
//!
//! - **The screen** ([`TodoView`], here) holds the stores as last heard
//!   outside reactive state, and the signals: what is drawn, the filters, the
//!   layout, the folds, the menu that is open.
//! - **Every change to a to-do goes one way**: a row, a card, a key or the
//!   menu asks for an [`board::Act`], [`board::moves`] says what that is, and
//!   the screen sends it, with an Undo where something was taken away.
//! - **What a device remembers** of all this is [`remember`]'s.
//!
//! **Handed in:** [`TodoServices`], and `kit::KitProvider` above it.

mod add;
pub mod board;
pub mod detail;
mod header;
mod kanban;
mod keys;
mod list;
mod menu;
mod panel;
pub mod remember;
pub mod rows;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    device::use_device,
    environment::{Environment, use_environment, use_minute},
    loaded::{Loaded, use_loaded},
    signals::{same_handle, set_if_changed, use_feed},
    states::{EmptyState, LoadingState},
    toast::{Toasts, Undo, use_toasts},
};
use people::Creator;
use project::{App, ProjectAction, ProjectId, Projects as _, ProjectsRef};
use time::Date;
use timer::{EntryId, For, TimerAction, Timers as _, TimersRef};
use todo::{TodoAction, TodoId, Todos as _, TodosRef};

pub use add::preview_chips;
use add::{QuickAdd, todo_of, unknown_project};
use board::{Act, Filters, Here, Move, View, key_for, landing, left_running, moves, toast_for};
pub use detail::TodoDetail;
use header::{ActiveFilters, DisplayPanel, FilterPanel, Header, HeaderPanel};
use kanban::Board;
use keys::{Listen, Pressed, Shortcuts};
use list::{Hands, HeldBack, Nothing, SectionView};
use menu::{MenuAt, Page, RowMenu};
use rows::{Kind, Shown, Stores, shown};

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

/// Send an action, and say what it did with an Undo where something was
/// taken away.
fn send(services: &TodoServices, environment: &Environment, toasts: &mut Toasts, action: TodoAction) {
    let before = match &action {
        TodoAction::Complete { id, .. } | TodoAction::Cancel { id } | TodoAction::Delete { id } => {
            let list = services.todos.list();
            list.get(id).cloned().map(|todo| (todo, list))
        }
        _ => None,
    };
    if let Err(why) = services.todos.execute(action.clone()) {
        toasts.show("Could not do that", Some(&why.to_string()), None);
        return;
    }
    let Some((todo, list)) = before else {
        return;
    };
    if left_running(&list, &services.todos.list(), &services.timers.log()) {
        let _ = services.timers.execute(TimerAction::Stop {
            at: environment.now(),
            id: None,
            on: None,
        });
    }
    let Some(title) = toast_for(&action, &todo) else {
        return;
    };
    // Finished and still open: it repeats, so say when it comes round.
    let next = services
        .todos
        .get(todo.id.clone())
        .filter(|now| now.is_open())
        .and_then(|now| now.occurrence_date())
        .map(|day| format!("Next one {}", kit::format::date_short(day)));
    let back = list.undo_of(&action);
    let todos = services.todos.clone();
    let undo = Undo::new(move || {
        if let Some(back) = &back {
            let _ = todos.execute(todos.list().undo_over(back));
        }
    });
    toasts.show(&title, next.as_deref(), Some(undo));
}

/// Start or stop the clock on a to-do: switching from whatever ran.
fn track(services: &TodoServices, environment: &Environment, id: &TodoId, title: &str, moving: bool) {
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

/// Make a project called `name`, and say its id if it could be made.
fn new_project(services: &TodoServices, environment: &Environment, toasts: &mut Toasts, name: &str) -> Option<ProjectId> {
    let id = ProjectId(environment.new_id());
    let action = ProjectAction::Create {
        id: id.clone(),
        name: name.trim().to_string(),
        kind: String::new(),
        created: environment.now().0.saturating_mul(1000),
    };
    match services.projects.execute(App::Task, action) {
        Ok(()) => Some(id),
        Err(why) => {
            toasts.show("Could not make that project", Some(&why.to_string()), None);
            None
        }
    }
}

/// Add the to-do these words describe, with its project if there is none by
/// that name yet, and say where it went. False when it was refused, so the
/// words stay.
fn add_words(services: &TodoServices, environment: &Environment, toasts: &mut Toasts, look: &Look, words: &str) -> bool {
    let now = environment.zoned_now();
    let today = now.date();
    let draft = capture_parser::parse_at(words, now.local());
    let mut known = look.names.clone();
    if let Some(name) = unknown_project(&draft, &known) {
        let Some(id) = new_project(services, environment, toasts, &name) else {
            return false;
        };
        known.push((id, name));
    }
    let todo = todo_of(&draft, &environment.new_id(), &now, services.me.clone(), &known, environment);
    let id = todo.id.clone();
    let said = format!("Added: {}", todo.title);
    let went = landing(&todo, &known, &look.filters, today, &here(&look.filters, look.phone, environment));
    if let Err(why) = services.todos.execute(TodoAction::Add { todo }) {
        toasts.show("Could not add that", Some(&why.to_string()), None);
        return false;
    }
    let todos = services.todos.clone();
    let undo = Undo::new(move || {
        let _ = todos.execute(TodoAction::Delete { id: id.clone() });
    });
    toasts.show(&said, Some(&went), Some(undo));
    true
}

/// Give all of `ids` this day, with one Undo for the lot.
fn all_due(services: &TodoServices, toasts: &mut Toasts, ids: Vec<TodoId>, day: Option<Date>) {
    let before: Vec<(TodoId, Option<Date>)> = ids
        .into_iter()
        .filter_map(|id| services.todos.get(id).map(|todo| (todo.id, todo.due)))
        .collect();
    let mut moved = Vec::new();
    for (id, due) in before {
        match services.todos.execute(TodoAction::SetDue { id: id.clone(), due: day }) {
            Ok(()) => moved.push((id, due)),
            Err(why) => {
                toasts.show("Could not move them all", Some(&why.to_string()), None);
                break;
            }
        }
    }
    if moved.is_empty() {
        return;
    }
    let to = day.map_or_else(|| "no date".to_string(), kit::format::date_short);
    let said = match moved.len() {
        1 => format!("1 to-do moved to {to}"),
        many => format!("{many} to-dos moved to {to}"),
    };
    let todos = services.todos.clone();
    let undo = Undo::new(move || {
        for (id, due) in &moved {
            let _ = todos.execute(TodoAction::SetDue { id: id.clone(), due: *due });
        }
    });
    toasts.show(&said, None, Some(undo));
}

fn names_of(portfolio: &project::Portfolio) -> Vec<(ProjectId, String)> {
    portfolio
        .list()
        .into_iter()
        .map(|project| (project.core.id.clone(), project.core.name.clone()))
        .collect()
}

/// Where and when I am, on this device.
fn here(filters: &Filters, phone: bool, environment: &Environment) -> Here {
    let seconds = environment.zoned_now().local().time.seconds_since_midnight();
    Here {
        location: filters.location.clone(),
        device: if phone { "phone" } else { "computer" }.to_string(),
        minute: u16::try_from(seconds / 60).unwrap_or(0),
    }
}

/// The filters as this device can show them: the words that change the view
/// are a phone's, so a desk is never left in one it has no way out of.
fn in_reach(filters: &Filters, phone: bool) -> Filters {
    Filters {
        view: if phone { filters.view } else { View::Active },
        ..filters.clone()
    }
}

/// What the screen is looking through: enough to say where a new to-do goes.
struct Look {
    names: Vec<(ProjectId, String)>,
    filters: Filters,
    phone: bool,
}

/// The line under the title on a desk: how many, and what is hidden.
fn note_of(shown: &Shown, narrowed: bool) -> String {
    let count = match shown.count {
        _ if narrowed => String::new(),
        0 => String::new(),
        1 => "1 to-do".to_string(),
        many => format!("{many} to-dos"),
    };
    let held = shown.held.note().unwrap_or_default();
    [count, held]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The to-dos: the header with its filters, the add line, then the list or
/// the board.
#[component]
pub fn TodoView(
    services: TodoServices,
    /// List or board. Without it, as it was left on this device.
    #[props(default)]
    layout: Option<Layout>,
    /// Opens a to-do in full. Without it, it opens here, over the list.
    #[props(default)]
    on_open: Option<EventHandler<TodoId>>,
    /// Leads to the projects, which have no tab on a phone.
    #[props(default)]
    on_open_projects: Option<EventHandler<()>>,
) -> Element {
    let environment = use_environment();
    let device = use_device();
    let loaded = use_loaded();
    let mut toasts = use_toasts();
    let stores = use_hook(|| {
        Rc::new(RefCell::new(Stores {
            list: services.todos.list(),
            log: services.timers.log(),
            names: names_of(&services.projects.portfolio()),
        }))
    });
    let mut filters = use_signal(|| remember::filters(&device));
    let mut layout = use_signal(|| layout.unwrap_or_else(|| remember::layout(&device)));
    let mut folds = use_signal(|| remember::folds(&device));
    let mut phone = use_signal(|| false);
    let mut names = use_signal(|| stores.borrow().names.clone());
    let mut drawn = use_signal(|| {
        let filters = in_reach(&filters.peek(), false);
        shown(
            &stores.borrow(),
            &filters,
            *layout.peek(),
            environment.today(),
            &here(&filters, false, &environment),
        )
    });
    let mut menu = use_signal(|| None::<MenuAt>);
    let mut panel = use_signal(|| None::<HeaderPanel>);
    let mut open = use_signal(|| None::<TodoId>);
    let mut help = use_signal(|| false);

    let redraw = use_callback({
        let (stores, environment) = (stores.clone(), environment.clone());
        move |()| {
            let next = {
                let filters = in_reach(&filters.peek(), *phone.peek());
                shown(
                    &stores.borrow(),
                    &filters,
                    *layout.peek(),
                    environment.today(),
                    &here(&filters, *phone.peek(), &environment),
                )
            };
            set_if_changed(&mut drawn, next);
        }
    });
    let (todos, timers, projects) = (services.todos.clone(), services.timers.clone(), services.projects.clone());
    use_feed(move || todos.changes(), {
        let stores = stores.clone();
        move |list| {
            stores.borrow_mut().list = list;
            redraw.call(());
        }
    });
    use_feed(move || timers.changes(), {
        let stores = stores.clone();
        move |log| {
            stores.borrow_mut().log = log;
            redraw.call(());
        }
    });
    use_feed(move || projects.changes(), {
        let stores = stores.clone();
        move |portfolio: project::Portfolio| {
            let known = names_of(&portfolio);
            stores.borrow_mut().names.clone_from(&known);
            set_if_changed(&mut names, known);
            redraw.call(());
        }
    });
    // What is late, what is today and what fits now go by the clock.
    let minute = use_minute();
    use_effect(move || {
        let _ = minute();
        redraw.call(());
    });

    let refilter = use_callback({
        let device = device.clone();
        move |next: Filters| {
            remember::keep_filters(&device, &next);
            filters.set(next);
            redraw.call(());
        }
    });
    let relayout = use_callback({
        let device = device.clone();
        move |next: Layout| {
            remember::keep_layout(&device, next);
            layout.set(next);
            redraw.call(());
        }
    });
    let refold = use_callback(move |(key, at_first): (String, bool)| {
        let next = folds.peek().toggled(&key, at_first);
        remember::keep_folds(&device, &next);
        folds.set(next);
    });
    let act = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |(id, act): (TodoId, Act)| {
            if act == Act::Open {
                match on_open {
                    Some(on_open) => on_open.call(id),
                    None => open.set(Some(id)),
                }
                return;
            }
            let Some(todo) = services.todos.get(id) else {
                return;
            };
            let moving = services.timers.log().in_progress(&For::Todo(todo.id.0.clone()));
            for step in moves(&act, &todo, moving, environment.today()) {
                match step {
                    Move::Todo(action) => send(&services, &environment, &mut toasts, action),
                    Move::Start(id) => track(&services, &environment, &id, &todo.title, false),
                    Move::Stop => track(&services, &environment, &todo.id, &todo.title, true),
                    Move::NeedsPerson => menu.set(Some(MenuAt {
                        id: todo.id.clone(),
                        page: Page::Who,
                        at: None,
                    })),
                    Move::Stay => {}
                }
            }
        }
    });
    let move_all = use_callback({
        let services = services.clone();
        move |(ids, day): (Vec<TodoId>, Option<Date>)| all_due(&services, &mut toasts, ids, day)
    });
    let add = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |words: String| -> bool {
            let look = Look {
                names: names.peek().clone(),
                filters: filters.peek().clone(),
                phone: *phone.peek(),
            };
            add_words(&services, &environment, &mut toasts, &look, &words)
        }
    });
    let make_project = use_callback({
        let (services, environment) = (services.clone(), environment.clone());
        move |name: String| -> Option<ProjectId> { new_project(&services, &environment, &mut toasts, &name) }
    });
    let press = use_callback(move |(key, shift, id): Pressed| {
        if key == "?" {
            help.toggle();
        } else if let Some(asked) = key_for(&key, shift, environment.today()) {
            act.call((TodoId(id), asked));
        }
    });
    let narrow = use_callback(move |now: bool| {
        set_if_changed(&mut phone, now);
        redraw.call(());
    });
    use_context_provider(|| Hands {
        act,
        menu,
        folds,
        fold: refold,
        all_due: move_all,
    });

    if let Some(id) = open() {
        return rsx! {
            // In a list for its key: a subtask opened from here is another
            // screen, with nothing left of its parent's fields.
            for id in [id] {
                TodoDetail {
                    key: "{id}",
                    services: services.clone(),
                    id,
                    on_close: move |()| open.set(None),
                    on_open: move |id| open.set(Some(id)),
                }
            }
        };
    }

    let current = filters();
    let laid_out = layout();
    let drawn = drawn.read();
    let narrowed = current.on() > 0;
    let width = if laid_out == Layout::Board { "max-w-none" } else { "max-w-5xl" };
    let held = drawn.held.phrase();
    let relevant = current.clone();
    let nothing = if narrowed {
        "Nothing matches"
    } else {
        in_reach(&current, phone()).view.nothing()
    };
    rsx! {
        div {
            class: "relative mx-auto flex w-full flex-col pb-6 md:gap-3 md:px-8 md:pt-5 {width}",
            "data-todos": "true",
            Listen { on_key: press, on_phone: narrow }
            Header {
                filters: current.clone(),
                layout: laid_out,
                note: note_of(&drawn, narrowed),
                on_change: refilter,
                on_layout: relayout,
                on_panel: move |which| panel.set(Some(which)),
                on_help: move |()| help.toggle(),
                on_projects: on_open_projects,
            }
            QuickAdd { names: names(), on_add: add }
            if narrowed {
                ActiveFilters { filters: current.clone(), names: names(), count: drawn.count, on_change: refilter }
            }
            if drawn.total == 0 && loaded == Loaded::Loading {
                LoadingState { rows: 6 }
            } else if drawn.total == 0 {
                EmptyState { title: "No to-dos yet" }
            } else if laid_out == Layout::Board {
                Board { columns: drawn.board.clone() }
            } else if drawn.sections.is_empty() {
                Nothing { words: nothing }
            } else {
                for section in drawn.sections.iter().cloned() {
                    SectionView {
                        key: "{section.kind.label()}",
                        late: if section.kind == Kind::Today { drawn.late.clone() } else { Vec::new() },
                        section,
                    }
                }
            }
            if let Some(words) = held {
                HeldBack {
                    words,
                    on_show: move |()| {
                        refilter
                            .call(Filters {
                                relevant: false,
                                ..relevant.clone()
                            });
                    },
                }
            }
            if panel() == Some(HeaderPanel::Filter) {
                FilterPanel {
                    filters: current.clone(),
                    facets: drawn.facets.clone(),
                    on_change: refilter,
                    on_close: move |()| panel.set(None),
                }
            }
            if panel() == Some(HeaderPanel::Display) {
                DisplayPanel {
                    filters: current.clone(),
                    layout: laid_out,
                    on_change: refilter,
                    on_close: move |()| panel.set(None),
                }
            }
            // Keyed, so a menu that asks for another starts that one afresh.
            for at in menu() {
                RowMenu {
                    key: "{at.id} {at.page:?}",
                    services: services.clone(),
                    at,
                    on_board: laid_out == Layout::Board,
                    names: names(),
                    on_act: act,
                    on_new_project: make_project,
                    on_close: move |()| menu.set(None),
                }
            }
            if help() {
                Shortcuts { on_close: move |()| help.set(false) }
            }
        }
    }
}

#[cfg(test)]
mod tests;
