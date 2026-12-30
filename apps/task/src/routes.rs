//! The addresses, and what sits at each: the frame, then a screen handed the
//! services of the connection.

use app_items::AppItems as _;
use calendar_view::{CalendarServices, CalendarView};
use capture::{CaptureList, Captures as _};
use dioxus::prelude::*;
use event::{Calendar, Events as _};
use inbox_view::InboxView;
use kit::{
    environment::{Environment, use_environment, use_minute},
    format::date_short,
    signals::{set_if_changed, use_feed},
    toast::use_toasts,
};
use project::ProjectId;
use project_view::{ProjectServices, ProjectsView};
use reminder::{ReminderAction, ReminderList, Reminders as _};
use shell::{Account, EarlierChanges, NotKept, Place, Running, SettingsView, Shell, nudges::Nudges};
use time::Zones as _;
use timer::{For, TimerAction, TimerLog, Timers as _};
use timer_view::{Mode, TimerServices, TimerView, plan};
use today_view::{TodayServices, TodayView};
use todo::{TodoId, TodoList, Todos as _};
use todo_view::{TodoDetail, TodoServices, TodoView};

use crate::{
    items, nudges, platform,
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
        #[route("/projects/:..id")]
        ProjectsPage { id: Vec<String> },
        #[route("/calendar")]
        CalendarPage {},
        #[route("/timer")]
        TimerPage {},
        #[route("/timer/now")]
        TimerNowPage {},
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
        Place::Projects => Route::ProjectsPage { id: Vec::new() },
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
        Route::ProjectsPage { .. } => Place::Projects,
        Route::CalendarPage {} => Place::Calendar,
        Route::TimerPage {} | Route::TimerNowPage {} => Place::Timer,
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
    // In a list, because a key counts only there: on a lone component it is
    // ignored, and the screens would stay on the old connection's services.
    rsx! {
        for connected in [connected()] {
            FrameFor { key: "{connected.generation}", connected }
        }
    }
}

#[component]
fn FrameFor(connected: Connected) -> Element {
    let controller = use_context::<Controller>();
    let navigator = use_navigator();
    let route = use_route::<Route>();
    let environment = use_environment();
    let mut composing = use_signal(|| false);
    use_context_provider(|| Composing(composing));
    let minute = use_minute();
    let mut captures = use_signal(CaptureList::default);
    let mut timers = use_signal(TimerLog::default);
    let mut reminders = use_signal(ReminderList::default);

    let source = connected.services.captures.clone();
    use_feed(move || source.changes(), move |list: CaptureList| captures.set(list));
    let source = connected.services.timers.clone();
    use_feed(move || source.changes(), move |log: TimerLog| timers.set(log));
    let source = connected.services.reminders.clone();
    use_feed(move || source.changes(), move |list: ReminderList| reminders.set(list));

    // Each is a memo, so the frame redraws when its own answer changes and
    // not for every keystroke in a capture; the minute is read because a
    // snoozed capture comes due, and a meeting begins, with no change to
    // any document.
    let clock = environment.clone();
    let waiting = use_memo(move || {
        let _ = minute();
        captures.read().due_queue(clock.today()).len()
    });
    let running = use_memo(move || {
        timers.read().running().map(|entry| Running {
            what: if entry.description.is_empty() {
                "Working".to_string()
            } else {
                entry.description
            },
            started: entry.start,
        })
    });
    // What the clock runs on, when it is finished already (on another device).
    let source = connected.services.todos.clone();
    let mut todos = use_signal(TodoList::default);
    use_feed(move || source.changes(), move |list: TodoList| todos.set(list));
    let running_done = use_memo(move || match timers.read().running().map(|entry| entry.on) {
        Some(For::Todo(id)) => todos.read().get(&TodoId(id)).is_some_and(|todo| !todo.is_open()),
        _ => false,
    });
    let clock = environment.clone();
    let logged = use_memo(move || {
        let _ = minute();
        plan::logged_on(&timers.read(), clock.today(), clock.now(), &clock.zone(), &clock)
    });
    let source = connected.services.events.clone();
    let mut calendar = use_signal(Calendar::default);
    use_feed(move || source.changes(), move |now: Calendar| calendar.set(now));
    let clock = environment.clone();
    let standing = use_memo(move || {
        let _ = minute();
        nudges::standing(
            &reminders.read(),
            &nudges::Around {
                captures: &captures.read(),
                calendar: &calendar.read(),
                todos: &todos.read(),
                timers: &timers.read(),
            },
            clock.now(),
            &clock.zone(),
            &clock,
        )
    });
    let lines = use_memo(move || nudges::lines(&standing.read()));

    let start = {
        let (services, environment) = (connected.services.clone(), environment.clone());
        let mut toasts = use_toasts();
        move |words: String| {
            let action = shell::composer::timer_for(&words, &environment.new_id(), environment.now());
            if let Err(why) = services.timers.execute(action) {
                toasts.show("Could not start a timer", Some(&why.to_string()), None);
            }
        }
    };
    let stop = {
        let (services, environment) = (connected.services.clone(), environment.clone());
        let mut toasts = use_toasts();
        move |()| {
            if let Err(why) = services.timers.execute(TimerAction::Stop {
                at: environment.now(),
                id: None,
                on: None,
            }) {
                toasts.show("Could not stop the timer", Some(&why.to_string()), None);
            }
        }
    };
    let put_away = {
        let (reminders, environment) = (connected.services.reminders.clone(), environment.clone());
        use_callback(move |id: String| {
            let put = standing.peek().iter().find(|reminder| reminder.id.0 == id).cloned();
            if let Some(reminder) = put {
                let at = environment.now();
                let _ = reminders.execute(ReminderAction::DismissShown { reminder, at });
            }
        })
    };
    let open = move |id: String| {
        let to = standing.peek().iter().find(|reminder| reminder.id.0 == id).map(nudges::opens);
        if let Some(to) = to {
            navigator.push(to);
        }
        put_away.call(id);
    };

    let status = controller.status.read().clone();
    rsx! {
        Shell {
            current: place_of(&route),
            inbox_waiting: waiting(),
            running: running(),
            running_done: running_done(),
            logged_today: logged(),
            online: status.online,
            connecting: status.connecting,
            sign_in_ended: status.sign_in_ended,
            on_go: move |place| {
                navigator.push(route_of(place));
            },
            on_capture: move |()| composing.set(true),
            on_start_timer: start,
            on_stop_timer: stop,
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
            Nudges { nudges: lines(), on_open: open, on_dismiss: move |id| put_away.call(id) }
            Outlet::<Route> {}
        }
        if composing() {
            shell::Composer {
                services: connected.inbox(),
                on_timer: move |()| {
                    navigator.push(Route::TimerNowPage {});
                },
                on_close: move |()| composing.set(false),
            }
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
            on_open_todos: move |()| {
                navigator.push(Route::TodosPage {});
            },
            on_open_calendar: move |()| {
                navigator.push(Route::CalendarPage {});
            },
            on_open_timer: move |()| {
                navigator.push(Route::TimerPage {});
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
    let navigator = use_navigator();
    rsx! {
        TodoView {
            services: todo_services(&connected()),
            on_open: move |id: TodoId| {
                navigator.push(Route::TodoPage { id: id.0 });
            },
            on_open_projects: move |()| {
                navigator.push(Route::ProjectsPage { id: Vec::new() });
            },
        }
    }
}

#[component]
fn TodoPage(id: String) -> Element {
    let navigator = use_navigator();
    rsx! {
        // In a list for its key, like the frame: another to-do is another
        // page, with nothing left of the last one's fields.
        for id in [id] {
            TodoDetail {
                key: "{id}",
                services: todo_services(&connected()),
                id: TodoId(id),
                // Back to where it was opened from: Today, a parent, the list.
                on_close: move |()| {
                    if navigator.can_go_back() {
                        navigator.go_back();
                    } else {
                        navigator.replace(Route::TodosPage {});
                    }
                },
                on_open: move |id: TodoId| {
                    navigator.push(Route::TodoPage { id: id.0 });
                },
            }
        }
    }
}

/// The projects, or the one in the address: one page for both, so nothing is
/// drawn anew between them. More after the id in the address is ignored.
#[component]
fn ProjectsPage(id: Vec<String>) -> Element {
    let navigator = use_navigator();
    let connected = connected();
    let s = connected.services;
    rsx! {
        ProjectsView {
            services: ProjectServices { projects: s.projects, todos: s.todos, events: s.events, timers: s.timers, me: connected.me },
            open: id.first().cloned().map(ProjectId),
            on_open: move |open: Option<ProjectId>| {
                navigator.push(Route::ProjectsPage { id: open.map(|id| id.0).into_iter().collect() });
            },
            on_open_todo: move |id: TodoId| {
                navigator.push(Route::TodoPage { id: id.0 });
            },
            on_open_todos: move |()| {
                navigator.push(Route::TodosPage {});
            },
        }
    }
}

#[component]
fn CalendarPage() -> Element {
    let navigator = use_navigator();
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
            timers: calendar_view::Tracked(s.timers),
            on_open_todo: move |id: String| {
                navigator.push(Route::TodoPage { id });
            },
            on_open_app: move |item: calendar_view::AppItem| platform::open_url(&item.link),
        }
    }
}

fn timer_services(connected: Connected) -> TimerServices {
    let s = connected.services;
    TimerServices {
        timers: s.timers,
        todos: s.todos,
        projects: s.projects,
    }
}

#[component]
fn TimerPage() -> Element {
    let navigator = use_navigator();
    rsx! {
        TimerView {
            services: timer_services(connected()),
            on_mode: move |mode: Mode| {
                if mode == Mode::Focus {
                    navigator.push(Route::TimerNowPage {});
                }
            },
        }
    }
}

/// The clock alone, for the work at hand.
#[component]
fn TimerNowPage() -> Element {
    let navigator = use_navigator();
    rsx! {
        TimerView {
            services: timer_services(connected()),
            mode: Mode::Focus,
            on_mode: move |mode: Mode| {
                if mode == Mode::Timer {
                    navigator.push(Route::TimerPage {});
                }
            },
        }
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
            connecting: status.connecting,
            version: env!("CARGO_PKG_VERSION"),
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
