//! The projects: a list that says how far each has come and what is next in
//! it, and one project in full beside it. On a phone the two are pages of
//! their own; from md up they stand side by side, and the first active
//! project is shown until one is opened.
//!
//! What is said and what a gesture sends is [`plan`], pure and tested; the
//! components draw it and send it through the services. Each half holds the
//! stores as last heard in a hook outside reactive state and follows them
//! (`use_shown`); what it draws is one signal, set only when it changed,
//! and a row is a component of its own, so a change to one to-do of a hundred
//! draws one row again.
//!
//! **Handed in:** [`ProjectServices`], which project is open, and
//! `kit::KitProvider` above it. Where a press leads is the app's to say: the
//! open project is in the address, so back and a link work.
#![forbid(unsafe_code)]

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dioxus::prelude::*;
use event::EventsRef;
use kit::{
    components::{Button, ButtonVariant},
    environment::{Environment, use_environment, use_minute},
    loaded::{Loaded, use_loaded},
    section_header::{More, SectionHeader},
    signals::{same_handle, set_if_changed, use_feed},
    states::LoadingState,
    toast::use_toasts,
};
use lucide_dioxus::{ChevronLeft, Plus};
use people::Creator;
use project::{App, ProjectId, Projects as _, ProjectsRef};
use timer::{Timers as _, TimersRef};
use todo::{TodoId, Todos as _, TodosRef};

mod one;
mod pieces;
pub mod plan;

use one::ProjectPane;
use pieces::{CARD, FoldLabel, GroupLabel, Ring, take_focus};
use plan::{Row, Shelf, Stores};

/// What the page reads and writes, handed in by the app. `me` signs the
/// to-dos added here.
#[derive(Clone)]
pub struct ProjectServices {
    pub projects: ProjectsRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub timers: TimersRef,
    pub me: Creator,
}

impl PartialEq for ProjectServices {
    fn eq(&self, other: &ProjectServices) -> bool {
        same_handle(&self.projects, &other.projects)
            && same_handle(&self.todos, &other.todos)
            && same_handle(&self.events, &other.events)
            && same_handle(&self.timers, &other.timers)
            && self.me == other.me
    }
}

/// What a part of the page draws, worked out from the stores by one pure
/// function: at first, on every change to them from here or from another
/// device, and as the minutes pass (a to-do is late at midnight).
fn use_shown<T: PartialEq + 'static>(services: &ProjectServices, work_out: impl Fn(&Stores, &Environment) -> T + 'static) -> Signal<T> {
    let environment = use_environment();
    let minute = use_minute();
    let session = use_hook(|| {
        Rc::new(RefCell::new(Stores {
            portfolio: services.projects.portfolio(),
            todos: services.todos.list(),
            log: services.timers.log(),
        }))
    });
    let work_out = use_hook(|| Rc::new(work_out));
    let mut drawn = use_signal(|| work_out(&session.borrow(), &environment));
    let redraw = {
        let session = session.clone();
        move || {
            let next = work_out(&session.borrow(), &environment);
            set_if_changed(&mut drawn, next);
        }
    };
    let (mut on_projects, mut on_todos, mut on_timers, mut on_minute) = (redraw.clone(), redraw.clone(), redraw.clone(), redraw);
    let (projects_session, todos_session, timers_session) = (session.clone(), session.clone(), session);
    let source = services.projects.clone();
    use_feed(
        move || source.changes(),
        move |portfolio| {
            projects_session.borrow_mut().portfolio = portfolio;
            on_projects();
        },
    );
    let source = services.todos.clone();
    use_feed(
        move || source.changes(),
        move |todos| {
            todos_session.borrow_mut().todos = todos;
            on_todos();
        },
    );
    let source = services.timers.clone();
    use_feed(
        move || source.changes(),
        move |log| {
            timers_session.borrow_mut().log = log;
            on_timers();
        },
    );
    use_effect(move || {
        let _ = minute();
        on_minute();
    });
    drawn
}

/// Remember how far down the list is, before a project takes its place.
const KEEP_PLACE: &str = "window.projectsAt = window.scrollY;";

/// Go back there.
const BACK_TO_PLACE: &str = "window.scrollTo(0, window.projectsAt || 0);";

/// A project starts at its top.
const TO_TOP: &str = "window.scrollTo(0, 0);";

/// On a phone the list and the project share the page's one scroll: opening
/// starts at the top, and going back is where the list was left. On a desk
/// each has its own and the page itself never scrolls.
fn use_place_kept(open: bool) {
    let was = use_hook(|| Rc::new(Cell::new(open)));
    use_effect(use_reactive((&open,), move |(open,)| {
        if was.replace(open) != open {
            let _ = document::eval(if open { TO_TOP } else { BACK_TO_PLACE });
        }
    }));
}

/// The projects page. `open` is the project whose address this is, none for
/// the list; `on_open` goes to another (or back to the list), `on_open_todo`
/// opens a to-do, and `on_open_todos` goes to the to-do list, the other half
/// of the switch at the top of a phone.
#[component]
pub fn ProjectsView(
    services: ProjectServices,
    open: Option<ProjectId>,
    on_open: EventHandler<Option<ProjectId>>,
    on_open_todo: EventHandler<TodoId>,
    #[props(default)] on_open_todos: EventHandler<()>,
) -> Element {
    let environment = use_environment();
    let loaded = use_loaded();
    let mut toasts = use_toasts();
    let mut making = use_signal(|| false);
    let kept = use_hook(|| Rc::new(RefCell::new(None::<ProjectId>)));
    let drawn = use_shown(&services, |stores: &Stores, environment: &Environment| {
        plan::listed(stores, environment.today())
    });
    use_place_kept(open.is_some());

    let on_row = use_callback(move |id: ProjectId| {
        let _ = document::eval(KEEP_PLACE);
        on_open.call(Some(id));
    });
    let on_make = use_callback({
        let services = services.clone();
        move |typed: String| {
            let id = ProjectId(environment.new_id());
            let Some(action) = plan::created(&id, &typed, environment.now()) else {
                making.set(false);
                return;
            };
            match services.projects.execute(App::Task, action) {
                Ok(()) => {
                    making.set(false);
                    on_row.call(id);
                }
                Err(why) => toasts.show("Could not make that project", Some(&why.to_string()), None),
            }
        }
    });

    let listed = drawn();
    let standing = plan::stand_in(kept.borrow().as_ref(), &listed);
    // Projects arrive one by one, so the first to come is not the one to keep.
    if loaded != Loaded::Loading {
        kept.borrow_mut().clone_from(&standing);
    }
    let beside = open.clone().or(standing);
    let nothing = listed.shelves.is_empty() && !making();
    let list_shown = if open.is_some() { "hidden md:flex" } else { "flex" };
    let list_width = if beside.is_some() {
        "md:w-80 md:shrink-0 md:border-r md:border-border/60 lg:w-96"
    } else {
        "md:mx-auto md:max-w-3xl"
    };
    let selected = beside.clone();
    let is_open = open.is_some();
    rsx! {
        div { class: "md:flex md:h-full",
            section {
                class: "{list_shown} w-full min-w-0 flex-col px-5 pb-8 md:min-h-0 md:px-4 md:overflow-y-auto md:pt-4 {list_width}",
                aria_label: "Projects",
                div { class: "-mx-5 md:-mx-4",
                    SectionHeader {
                        title: "Projects",
                        lead: rsx! {
                            Lead { on_open_todos }
                        },
                        action: rsx! {
                            Plus { size: 20 }
                        },
                        action_label: "New project",
                        on_action: move |()| making.set(true),
                        more: More::Settings,
                    }
                }
                if making() {
                    NewProject { on_make, on_leave: move |()| making.set(false) }
                }
                if nothing && loaded == Loaded::Loading {
                    div { class: "pt-3", LoadingState {} }
                } else if nothing {
                    div { class: "flex flex-col items-center gap-4 py-24",
                        p { class: "text-[15px] text-muted-foreground", "No projects yet" }
                        Button { variant: ButtonVariant::Secondary, on_click: move |_| making.set(true), "New project" }
                    }
                }
                for (shelf, rows) in listed.shelves {
                    ShelfRows { key: "{shelf.label()}", shelf, rows, selected: selected.clone(), on_open: on_row }
                }
            }
            for id in beside {
                ProjectPane {
                    key: "{id}",
                    services: services.clone(),
                    id,
                    open: is_open,
                    on_back: move |()| on_open.call(None),
                    on_open_todo,
                }
            }
        }
    }
}

/// What the page starts with: its name, and on a phone, where it has no tab,
/// the way back to the to-dos.
#[component]
fn Lead(on_open_todos: EventHandler<()>) -> Element {
    rsx! {
        div { class: "-ml-3 flex items-center md:hidden",
            button {
                r#type: "button",
                class: "flex size-11 shrink-0 items-center justify-center text-foreground/70 active:opacity-60",
                aria_label: "Back to the to-dos",
                onclick: move |_| on_open_todos.call(()),
                ChevronLeft { size: 26 }
            }
            h1 { class: "truncate text-[30px] font-bold leading-9 tracking-tight text-foreground", "Projects" }
        }
        h1 { class: "hidden truncate text-2xl font-bold leading-8 tracking-[-0.02em] text-foreground md:block", "Projects" }
    }
}

/// A new project's name, typed in place at the top of the list. Enter makes
/// it; Escape, or leaving it empty, makes nothing. The field keeps its words
/// itself and is never written to, so no letter is lost.
#[component]
fn NewProject(on_make: EventHandler<String>, on_leave: EventHandler<()>) -> Element {
    let typed = use_hook(|| Rc::new(RefCell::new(String::new())));
    let (writing, leaving) = (typed.clone(), typed.clone());
    rsx! {
        div { class: "pt-3",
            label { class: "flex min-h-[3.75rem] items-center gap-3 border-b border-foreground/7 md:min-h-[3.25rem] md:rounded-2xl md:border md:border-primary/50 md:bg-card md:px-3.5",
                Ring { tint: plan::Tint::Quiet, percent: 0 }
                input {
                    r#type: "text",
                    class: "h-11 min-w-0 flex-1 bg-transparent text-[17px] font-medium text-foreground outline-none placeholder:font-normal placeholder:text-muted-foreground md:text-[15px]",
                    placeholder: "Name",
                    aria_label: "Name of the new project",
                    autocomplete: "off",
                    enterkeyhint: "done",
                    onmounted: move |mounted: Event<MountedData>| take_focus(&mounted),
                    oninput: move |event: FormEvent| *writing.borrow_mut() = event.value(),
                    onfocusout: move |_| {
                        if plan::name_of(&leaving.borrow()).is_none() {
                            on_leave.call(());
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        let key = event.key();
                        if key == Key::Named(NamedKey::Enter) && !event.is_composing() {
                            event.prevent_default();
                            let name = typed.borrow().clone();
                            on_make.call(name);
                        } else if key == Key::Named(NamedKey::Escape) {
                            event.prevent_default();
                            on_leave.call(());
                        }
                    },
                }
            }
        }
    }
}

/// One group of the list; the finished ones are folded away.
#[component]
fn ShelfRows(shelf: Shelf, rows: Vec<Row>, selected: Option<ProjectId>, on_open: EventHandler<ProjectId>) -> Element {
    let mut folded = use_signal(|| shelf == Shelf::Finished);
    rsx! {
        section { class: "flex flex-col pt-5",
            if shelf == Shelf::Finished {
                FoldLabel { label: shelf.label(), count: rows.len(), folded: folded(), on_toggle: move |()| folded.toggle() }
            } else {
                GroupLabel { label: shelf.label() }
            }
            if !folded() {
                div { class: CARD,
                    for row in rows {
                        ProjectRow { key: "{row.id}", selected: selected.as_ref() == Some(&row.id), row, on_open }
                    }
                }
            }
        }
    }
}

/// One project: its ring, its name over its next to-do, and at the end what
/// is late, its target day and how many are open.
#[component]
fn ProjectRow(row: Row, selected: bool, on_open: EventHandler<ProjectId>) -> Element {
    let id = row.id;
    // On a phone the list is alone, so nothing in it is the one beside it.
    let facts: Vec<(String, bool)> = [
        row.late.clone().map(|late| (late, true)),
        row.target.clone(),
        row.under.clone().map(|under| (under, false)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let look = if selected { "md:bg-primary/15" } else { "md:hover:bg-accent/50" };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[3.75rem] w-full items-center gap-3 px-5 py-2 text-left transition-colors active:bg-foreground/5 md:px-3.5 focus-visible:bg-accent focus-visible:outline-none md:min-h-[3.25rem] {look}",
            "aria-current": if selected { "true" },
            onclick: move |_| on_open.call(id.clone()),
            Ring { tint: row.tint, percent: row.percent }
            span { class: "flex min-w-0 flex-1 flex-col",
                span { class: "truncate text-[17px] leading-snug text-foreground md:text-[15px] md:font-medium", "{row.name}" }
                // One line under the name on a phone; a desk has room beside it.
                span { class: "truncate text-[14px] text-foreground/45 md:hidden",
                    for (at , (words , loud)) in facts.into_iter().enumerate() {
                        if at > 0 {
                            " \u{b7} "
                        }
                        span { class: if loud { "text-rose-400" }, "{words}" }
                    }
                }
                if let Some(under) = row.under {
                    span { class: "hidden truncate text-[13px] text-muted-foreground md:block", "{under}" }
                }
            }
            span { class: "hidden shrink-0 items-center gap-2.5 text-[13px] md:flex md:flex-col-reverse md:items-end md:gap-0 lg:flex-row lg:items-center lg:gap-2.5",
                if let Some(late) = row.late {
                    span { class: "font-semibold text-rose-400", "{late}" }
                }
                if let Some((target, passed)) = row.target {
                    span { class: if passed { "text-rose-400" } else { "text-muted-foreground" }, "{target}" }
                }
            }
            span { class: "min-w-5 shrink-0 text-right text-[13px] tabular-nums text-muted-foreground/70",
                if row.open > 0 {
                    "{row.open}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
