//! The addresses, and what sits at each: the frame, then a screen handed the
//! services of the connection.

use app_items::AppItems as _;
use calendar_view::{CalendarServices, CalendarView};
use capture::{CaptureList, Captures as _};
use dioxus::prelude::*;
use inbox_view::InboxView;
use kit::{
    environment::{Environment, use_environment},
    format::date_short,
    signals::{set_if_changed, use_feed},
};
use shell::{Account, EarlierChanges, NotKept, Place, Running, SettingsView, Shell};
use time::Zones as _;
use timer::{TimerLog, Timers as _};
use timer_view::{TimerServices, TimerView};
use today_view::{TodayServices, TodayView};
use todo::{TodoId, Todos as _};
use todo_view::{TodoDetail, TodoServices, TodoView};

use crate::{
    items, platform,
    state::{self, Composing, Connected, Controller, org_of},
};

/// How far back and ahead the calendar is given other apps' items.
const BEHIND_DAYS: i64 = 62;
const AHEAD_DAYS: i64 = 372;

#[derive(Routable, Clone, PartialEq, Debug)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Frame)]
        #[redirect("/", || Route::TodayPage {})]
        #[route("/today")]
        TodayPage {},
        #[route("/inbox")]
        InboxPage {},
        #[route("/todos")]
        TodosPage {},
        #[route("/todos/:id")]
        TodoPage { id: String },
        #[route("/calendar")]
        CalendarPage {},
        #[route("/timer")]
        TimerPage {},
        #[route("/settings")]
        SettingsPage {},
        #[route("/auth/callback")]
        CallbackPage {},
    #[end_layout]
    #[route("/:..segments")]
    NotFound { segments: Vec<String> },
}

/// Where a place is.
pub fn route_of(place: Place) -> Route {
    match place {
        Place::Today => Route::TodayPage {},
        Place::Inbox => Route::InboxPage {},
        Place::Todos => Route::TodosPage {},
        Place::Calendar => Route::CalendarPage {},
        Place::Timer => Route::TimerPage {},
        Place::Settings => Route::SettingsPage {},
    }
}

/// The place an address is in.
pub fn place_of(route: &Route) -> Place {
    match route {
        Route::TodayPage {} | Route::CallbackPage {} | Route::NotFound { .. } => Place::Today,
        Route::InboxPage {} => Place::Inbox,
        Route::TodosPage {} | Route::TodoPage { .. } => Place::Todos,
        Route::CalendarPage {} => Place::Calendar,
        Route::TimerPage {} => Place::Timer,
        Route::SettingsPage {} => Place::Settings,
    }
}

fn connected() -> Connected {
    use_context::<Controller>().connected.read().clone()
}

/// The frame, over the connection it was made for: a new connection is a new
/// frame, so every screen starts again on the new services.
#[component]
fn Frame() -> Element {
    let connected = connected();
    rsx! {
        FrameFor { key: "{connected.generation}", connected }
    }
}

#[component]
fn FrameFor(connected: Connected) -> Element {
    let controller = use_context::<Controller>();
    let navigator = use_navigator();
    let route = use_route::<Route>();
    let environment = use_environment();
    let composing = use_signal(|| false);
    use_context_provider(|| Composing(composing));
    let mut waiting = use_signal(|| 0usize);
    let mut running = use_signal(|| None::<Running>);

    let captures = connected.services.captures.clone();
    let today_of = environment.clone();
    use_feed(
        move || captures.changes(),
        move |list: CaptureList| set_if_changed(&mut waiting, list.due_queue(today_of.today()).len()),
    );
    let timers = connected.services.timers.clone();
    use_feed(
        move || timers.changes(),
        move |log: TimerLog| {
            set_if_changed(
                &mut running,
                log.running().map(|entry| Running {
                    what: if entry.description.is_empty() {
                        "Working".to_string()
                    } else {
                        entry.description
                    },
                    started: entry.start,
                }),
            );
        },
    );

    let status = controller.status.read().clone();
    let online = status.online;
    let mut composing = composing;
    rsx! {
        Shell {
            current: place_of(&route),
            inbox_waiting: waiting(),
            running: running(),
            online,
            on_go: move |place| {
                navigator.push(route_of(place));
            },
            on_capture: move |()| composing.set(true),
            if let Some(why) = connected.live.as_ref().and_then(|live| live.not_kept()) {
                NotKept { why }
            }
            if let Some(earlier) = status.earlier {
                EarlierChanges {
                    items: earlier.items,
                    last: earlier.last.map(|at| day_words(at, &environment)),
                    busy: status.adding,
                    problem: status.not_added,
                    on_add: move |()| {
                        spawn(controller.add_earlier());
                    },
                    on_aside: move |()| controller.leave_earlier_aside(),
                }
            }
            Outlet::<Route> {}
        }
        if composing() {
            shell::Composer { services: connected.inbox(), on_close: move |()| composing.set(false) }
        }
    }
}

/// The day of a moment, where the person is: "Dec 3".
fn day_words(at: i64, environment: &Environment) -> String {
    let zone = environment.zone();
    environment
        .zoned(&zone, time::Instant(at))
        .map(|moment| date_short(moment.date()))
        .unwrap_or_default()
}

#[component]
fn TodayPage() -> Element {
    let navigator = use_navigator();
    let s = connected().services;
    rsx! {
        TodayView {
            services: TodayServices { todos: s.todos, timers: s.timers, captures: s.captures, events: s.events },
            on_open_inbox: move |()| {
                navigator.push(Route::InboxPage {});
            },
            on_open: move |id: String| {
                navigator.push(Route::TodoPage { id });
            },
        }
    }
}

#[component]
fn InboxPage() -> Element {
    let navigator = use_navigator();
    let Composing(mut composing) = use_context::<Composing>();
    rsx! {
        InboxView {
            services: connected().inbox(),
            on_capture: move |()| composing.set(true),
            on_open_todos: move |()| {
                navigator.push(Route::TodosPage {});
            },
        }
    }
}

fn todo_services(connected: &Connected) -> TodoServices {
    let s = &connected.services;
    TodoServices {
        todos: s.todos.clone(),
        timers: s.timers.clone(),
        projects: s.projects.clone(),
        me: connected.me.clone(),
    }
}

#[component]
fn TodosPage() -> Element {
    rsx! {
        TodoView { services: todo_services(&connected()) }
    }
}

#[component]
fn TodoPage(id: String) -> Element {
    let navigator = use_navigator();
    let connected = connected();
    match connected.services.todos.get(TodoId(id)) {
        Some(todo) => rsx! {
            TodoDetail {
                services: todo_services(&connected),
                todo,
                on_close: move |()| {
                    navigator.push(Route::TodosPage {});
                },
            }
        },
        None => rsx! {
            div { class: "mx-auto flex max-w-2xl flex-col gap-3 px-4 pt-5",
                p { class: "text-muted-foreground", "That to-do is gone." }
                Link { to: Route::TodosPage {}, "Back to the to-dos" }
            }
        },
    }
}

#[component]
fn CalendarPage() -> Element {
    let environment = use_environment();
    let s = connected().services;
    let window = {
        let today = environment.today();
        (
            today.plus_days(-BEHIND_DAYS).unwrap_or(today),
            today.plus_days(AHEAD_DAYS).unwrap_or(today),
        )
    };
    let read = {
        let (app_items, environment) = (s.app_items.clone(), environment.clone());
        move || items::for_calendar(&app_items.between(window.0, window.1), &environment.zone(), &environment)
    };
    let mut app_items = use_signal(&read);
    let changes = s.app_items.clone();
    use_feed(move || changes.changes(), move |()| set_if_changed(&mut app_items, read()));
    rsx! {
        CalendarView {
            services: CalendarServices { events: s.events, todos: s.todos },
            app_items: app_items(),
            on_open_app: move |item: calendar_view::AppItem| platform::open_url(&item.link),
        }
    }
}

#[component]
fn TimerPage() -> Element {
    let s = connected().services;
    rsx! {
        TimerView { services: TimerServices { timers: s.timers, todos: s.todos, projects: s.projects } }
    }
}

#[component]
fn SettingsPage() -> Element {
    let controller = use_context::<Controller>();
    let (session, status) = (controller.session.read().clone(), controller.status.read().clone());
    let account = Account {
        node: state::node_of(&session),
        node_editable: !platform::NODE_IS_THE_PAGES,
        signed_in: session.is_signed_in(),
        who: session.who.clone(),
        ended: session.account.is_some() && !session.is_signed_in(),
        aside: controller.has_aside(),
        org: org_of(&session),
        orgs: status.orgs,
        online: status.online,
        busy: status.busy,
        message: status.message,
    };
    rsx! {
        SettingsView {
            account,
            on_sign_in: move |node: String| {
                spawn(controller.sign_in(node));
            },
            on_sign_out: move |()| controller.sign_out(),
            on_pick_org: move |org: String| controller.pick_org(org),
            on_show_aside: move |()| controller.show_aside(),
        }
    }
}

/// Where the issuer sends a page back to. It finishes the sign-in it began,
/// then goes to Settings if that went badly and to Today if not.
#[component]
fn CallbackPage() -> Element {
    let controller = use_context::<Controller>();
    let navigator = use_navigator();
    use_future(move || async move {
        #[cfg(target_arch = "wasm32")]
        controller.resume().await;
        let failed = controller.status.peek().message.is_some();
        let _ = &controller;
        if failed {
            navigator.replace(Route::SettingsPage {});
        } else {
            navigator.replace(Route::TodayPage {});
        }
    });
    rsx! {
        div { class: "p-6 text-muted-foreground", "Signing in..." }
    }
}

#[component]
fn NotFound(segments: Vec<String>) -> Element {
    let _ = segments;
    let navigator = use_navigator();
    use_effect(move || {
        navigator.replace(Route::TodayPage {});
    });
    rsx! {
        div { class: "p-6",
            Link { to: Route::TodayPage {}, "Back to Today" }
        }
    }
}
