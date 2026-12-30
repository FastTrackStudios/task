//! The timer: start (on a to-do, or on nothing in particular), stop, log
//! past time, the entries by day, and where the time went; plus the focus
//! view, one big clock for a phone.
//!
//! Ported from old Task's `timer.rs` and `timer_focus.rs` (PARITY
//! `ui.timer.*`). Old Task kept a "paused" card next to a running one; here
//! a timer is running or it is not (`timer`'s contract), so Pause is Stop.
//! What each button sends and how a typed range reads is [`plan`].
//!
//! **Handed in:** [`TimerServices`], and `kit::KitProvider` above it.

pub mod plan;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    environment::{Environment, use_environment, use_second_tick},
    format::{clock12, fmt_hms},
    signals::{same_handle, set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::{Check, Pause, Play, Square};
use project::{ProjectId, ProjectsRef};
use time::{Date, Instant};
use timer::{Entry, EntryId, For, TimerAction, TimerLog, TimersRef};
use todo::{TodoList, TodosRef};

use plan::{Span, by_day, elapsed, hours, log_past, past_range, start, window_of};

/// What the timer reads and writes, handed in by the app.
#[derive(Clone)]
pub struct TimerServices {
    pub timers: TimersRef,
    /// To name what an entry was for, and to find its project for the report.
    pub todos: TodosRef,
    pub projects: ProjectsRef,
}

impl PartialEq for TimerServices {
    fn eq(&self, other: &TimerServices) -> bool {
        same_handle(&self.timers, &other.timers) && same_handle(&self.todos, &other.todos) && same_handle(&self.projects, &other.projects)
    }
}

/// One entry as a row reads.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryRow {
    pub id: String,
    pub what: String,
    pub from: String,
    pub to: Option<String>,
    pub length: String,
}

/// One day of entries.
#[derive(Debug, Clone, PartialEq)]
pub struct DayRows {
    pub day: Date,
    pub total: String,
    pub rows: Vec<EntryRow>,
}

/// The report's lines: label and time.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReportRows {
    pub total: String,
    pub by_project: Vec<(String, String)>,
    pub by_person: Vec<(String, String)>,
}

/// What the timer screen draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub running: Option<(String, Instant)>,
    pub today_seconds: i64,
    pub days: Vec<DayRows>,
    pub report: ReportRows,
}

#[derive(Default)]
struct Session {
    log: TimerLog,
    todos: TodoList,
    names: Vec<(ProjectId, String)>,
    people: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
}

fn minute_of(at: Instant, environment: &Environment) -> u16 {
    use time::Zones as _;
    environment.zoned(&environment.zone(), at).map_or(0, |zoned| {
        u16::try_from(zoned.local().time.seconds_since_midnight() / 60).unwrap_or(0)
    })
}

/// Compute what to draw.
pub fn shown(
    log: &TimerLog,
    todos: &TodoList,
    names: &[(ProjectId, String)],
    people: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    span: Span,
    environment: &Environment,
) -> Shown {
    let (zone, today, now) = (environment.zone(), environment.today(), environment.now());
    let window = window_of(span, today, &zone, environment);
    let what = |entry: &Entry| {
        if !entry.description.is_empty() {
            return entry.description.clone();
        }
        match &entry.on {
            For::Todo(id) => todos
                .get(&todo::TodoId(id.clone()))
                .map_or_else(|| "A to-do".to_string(), |todo| todo.title.clone()),
            For::Event(_) => "An event".to_string(),
            For::Project(id) => names
                .iter()
                .find(|(known, _)| known.0 == *id)
                .map_or_else(|| "A project".to_string(), |(_, name)| name.clone()),
            For::None => "No description".to_string(),
        }
    };
    let days = by_day(log, window, &zone, environment)
        .into_iter()
        .map(|(day, entries)| DayRows {
            day,
            total: hours(time::Duration::seconds(
                entries.iter().map(|entry| entry.length(now).as_seconds().max(0)).sum(),
            )),
            rows: entries
                .into_iter()
                .map(|entry| EntryRow {
                    id: entry.id.0.clone(),
                    what: what(entry),
                    from: clock12(minute_of(entry.start, environment)),
                    to: entry.end.map(|end| clock12(minute_of(end, environment))),
                    length: hours(entry.length(now)),
                })
                .collect(),
        })
        .collect();
    let mut directory = time_report::Directory::default();
    for todo in todos.iter() {
        if let Some(project) = &todo.project {
            directory.todo_project.insert(todo.id.0.clone(), project.0.clone());
        }
    }
    directory.project_people = people.clone();
    let report = time_report::report(log, window, now, &zone, environment, &directory);
    let name_of = |id: &str| {
        names
            .iter()
            .find(|(known, _)| known.0 == id)
            .map_or_else(|| id.to_string(), |(_, name)| name.clone())
    };
    let today_window = window_of(Span::Today, today, &zone, environment);
    let today_seconds = time_report::report(log, today_window, now, &zone, environment, &directory)
        .total
        .as_seconds();
    Shown {
        running: log.running().map(|entry| (what(&entry), entry.start)),
        today_seconds,
        days,
        report: ReportRows {
            total: hours(report.total),
            by_project: report
                .projects_ranked()
                .into_iter()
                .map(|(project, time)| (project.map_or_else(|| "No project".to_string(), name_of), hours(time)))
                .collect(),
            by_person: report
                .people_ranked()
                .into_iter()
                .map(|(person, time)| (name_of(person), hours(time)))
                .collect(),
        },
    }
}

/// Which screen of the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Timer,
    Focus,
}

/// The timer screen, or its focus view.
#[component]
pub fn TimerView(services: TimerServices, #[props(default)] mode: Mode) -> Element {
    use project::Projects as _;
    use timer::Timers as _;
    use todo::Todos as _;
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let span = use_signal(Span::default);
    let mut mode = use_signal(|| mode);
    let first = use_hook(|| {
        let mut held = session.borrow_mut();
        held.log = services.timers.log();
        held.todos = services.todos.list();
        held.names = services
            .projects
            .portfolio()
            .list()
            .into_iter()
            .map(|project| (project.core.id.clone(), project.core.name.clone()))
            .collect();
        shown(&held.log, &held.todos, &held.names, &held.people, Span::Today, &environment)
    });
    let mut drawn = use_signal(|| first.clone());
    let redraw = {
        let (session, environment) = (session.clone(), environment.clone());
        move || {
            let held = session.borrow();
            set_if_changed(
                &mut drawn,
                shown(&held.log, &held.todos, &held.names, &held.people, *span.peek(), &environment),
            );
        }
    };
    let (mut on_log, mut on_todos, mut on_span) = (redraw.clone(), redraw.clone(), redraw);
    let (log_session, todos_session) = (session.clone(), session.clone());
    let (a, b) = (services.clone(), services.clone());
    use_feed(
        move || a.timers.changes(),
        move |log| {
            log_session.borrow_mut().log = log;
            on_log();
        },
    );
    use_feed(
        move || b.todos.changes(),
        move |list| {
            todos_session.borrow_mut().todos = list;
            on_todos();
        },
    );
    let mut pick = span;
    let choose = use_callback(move |next: Span| {
        pick.set(next);
        on_span();
    });

    let now = drawn.read().clone();
    if mode() == Mode::Focus {
        return rsx! { Focus { services: services.clone(), shown: now, on_close: move |()| mode.set(Mode::Timer) } };
    }
    rsx! {
        div { class: "mx-auto flex w-full max-w-3xl flex-col gap-4 px-4 pt-5 pb-8 sm:px-8",
            div { class: "flex items-center gap-2",
                h1 { class: "text-xl font-semibold", "Timer" }
                span { class: "flex-1" }
                button { class: "text-sm text-muted-foreground", onclick: move |_| mode.set(Mode::Focus), "Focus" }
            }
            StartCard { services: services.clone(), running: now.running.clone() }
            LogPast { services: services.clone() }
            div { class: "flex gap-2",
                for option in Span::ALL {
                    button {
                        key: "{option.label()}",
                        class: if span() == option { "rounded-full border border-primary/40 bg-primary/15 px-3 py-1 text-xs text-primary" } else { "rounded-full border border-border px-3 py-1 text-xs text-muted-foreground" },
                        onclick: move |_| choose.call(option),
                        "{option.label()}"
                    }
                }
            }
            section { class: "rounded-xl border border-border bg-card p-3",
                p { class: "text-sm", "Total {now.report.total}" }
                for (label , time) in now.report.by_project.clone() {
                    div { key: "{label}", class: "flex justify-between text-sm text-muted-foreground",
                        span { "{label}" }
                        span { "{time}" }
                    }
                }
                if !now.report.by_person.is_empty() {
                    p { class: "pt-2 text-xs uppercase tracking-wide text-muted-foreground", "For" }
                    for (label , time) in now.report.by_person.clone() {
                        div { key: "{label}", class: "flex justify-between text-sm text-muted-foreground",
                            span { "{label}" }
                            span { "{time}" }
                        }
                    }
                }
            }
            if now.days.is_empty() {
                p { class: "py-10 text-center text-[15px] text-muted-foreground", "No time logged yet." }
            }
            for day in now.days.clone() {
                section { key: "{day.day}", class: "flex flex-col",
                    h2 { class: "flex justify-between px-2 pt-3 pb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground",
                        span { "{kit::format::date_short(day.day)}" }
                        span { "{day.total}" }
                    }
                    for row in day.rows {
                        EntryLine { key: "{row.id}", services: services.clone(), row }
                    }
                }
            }
        }
    }
}

/// The running card, or the start line.
#[component]
fn StartCard(services: TimerServices, running: Option<(String, Instant)>) -> Element {
    use timer::Timers as _;
    let environment = use_environment();
    let mut toasts = use_toasts();
    let mut text = use_signal(String::new);
    let send = move |action: TimerAction| {
        if let Err(why) = services.timers.execute(action) {
            toasts.show("Could not do that", Some(&why.to_string()), None);
        }
    };
    if let Some((what, started)) = running {
        let mut stop = send;
        let seconds = elapsed(started, environment.now());
        return rsx! {
            div { class: "flex items-center gap-3 rounded-xl border border-sky-500/40 bg-sky-500/10 px-3 py-3",
                span { class: "size-2 animate-pulse rounded-full bg-rose-400" }
                span { class: "min-w-0 flex-1 truncate text-[15px]", "{what}" }
                span { class: "font-mono text-lg tabular-nums", "{fmt_hms(seconds)}" }
                button {
                    class: "rounded-lg bg-primary p-2 text-primary-foreground",
                    "aria-label": "Stop",
                    onclick: move |_| stop(TimerAction::Stop { at: environment.now(), id: None, on: None }),
                    Square { size: 16 }
                }
            }
        };
    }
    let mut go = send;
    rsx! {
        div { class: "flex items-center gap-2 rounded-xl border border-border bg-card px-3 py-2",
            input {
                class: "flex-1 bg-transparent text-[15px] outline-none",
                placeholder: "What are you working on?",
                value: "{text}",
                oninput: move |event| text.set(event.value()),
            }
            button {
                class: "rounded-lg bg-primary p-2 text-primary-foreground",
                "aria-label": "Start",
                onclick: move |_| {
                    go(start(environment.new_id(), environment.now(), &text.peek(), For::None));
                    text.set(String::new());
                },
                Play { size: 16 }
            }
        }
    }
}

/// Log past time by typing two clocks.
#[component]
fn LogPast(services: TimerServices) -> Element {
    use timer::Timers as _;
    let environment = use_environment();
    let mut toasts = use_toasts();
    let (mut from, mut to, mut what) = (use_signal(String::new), use_signal(String::new), use_signal(String::new));
    rsx! {
        div { class: "flex flex-wrap items-center gap-2 text-sm",
            span { class: "text-muted-foreground", "Log time" }
            input { class: "w-20 rounded-md border border-border bg-background px-2 py-1", placeholder: "9:00", value: "{from}", oninput: move |event| from.set(event.value()) }
            span { "to" }
            input { class: "w-20 rounded-md border border-border bg-background px-2 py-1", placeholder: "10:30", value: "{to}", oninput: move |event| to.set(event.value()) }
            input { class: "min-w-0 flex-1 rounded-md border border-border bg-background px-2 py-1", placeholder: "What for", value: "{what}", oninput: move |event| what.set(event.value()) }
            button {
                class: "rounded-lg border border-border px-3 py-1",
                onclick: move |_| {
                    let (start, end, words) = (from.peek().clone(), to.peek().clone(), what.peek().clone());
                    match past_range(environment.today(), &start, &end, &environment.zone(), &environment) {
                    Ok(range) => match services.timers.execute(log_past(environment.new_id(), range, &words, For::None)) {
                        Ok(()) => {
                            from.set(String::new());
                            to.set(String::new());
                            what.set(String::new());
                        }
                        Err(why) => toasts.show("Could not log that", Some(&why.to_string()), None),
                    },
                    Err(refused) => toasts.show("Could not log that", Some(refused.words()), None),
                    }
                },
                "Log"
            }
        }
    }
}

#[component]
fn EntryLine(services: TimerServices, row: EntryRow) -> Element {
    use timer::Timers as _;
    let id = EntryId(row.id.clone());
    let span = match &row.to {
        Some(to) => format!("{} to {}", row.from, to),
        None => format!("{} to now", row.from),
    };
    rsx! {
        div { class: "group flex items-center gap-3 rounded-lg px-2 py-2 hover:bg-muted/50",
            span { class: "min-w-0 flex-1 truncate text-[15px]", "{row.what}" }
            span { class: "text-xs text-muted-foreground", "{span}" }
            span { class: "w-16 text-right text-sm tabular-nums", "{row.length}" }
            button {
                class: "text-xs text-muted-foreground opacity-0 group-hover:opacity-100",
                onclick: move |_| {
                    let _ = services.timers.execute(TimerAction::Delete { id: id.clone() });
                },
                "Delete"
            }
        }
    }
}

/// The focus view: one big clock, Pause and Done.
#[component]
fn Focus(services: TimerServices, shown: Shown, on_close: EventHandler<()>) -> Element {
    use timer::Timers as _;
    let environment = use_environment();
    let today = fmt_hms(shown.today_seconds);
    let Some((what, started)) = shown.running.clone() else {
        return rsx! {
            div { class: "mx-auto flex min-h-[70vh] max-w-md flex-col items-center justify-center gap-6 px-6 text-center",
                span { class: "text-[15px] text-muted-foreground", "No timer running · {today} today" }
                button {
                    class: "flex size-28 items-center justify-center rounded-full bg-primary text-primary-foreground",
                    "aria-label": "Start a timer",
                    onclick: move |_| {
                        let _ = services.timers.execute(start(environment.new_id(), environment.now(), "", For::None));
                    },
                    Play { size: 40 }
                }
                button { class: "text-sm text-muted-foreground", onclick: move |_| on_close.call(()), "All time entries" }
            }
        };
    };
    let seconds = elapsed(started, environment.now());
    let since = clock12(minute_of(started, &environment));
    let stopper = services.clone();
    let stop_env = environment.clone();
    rsx! {
        div { class: "mx-auto flex min-h-[78vh] w-full max-w-md flex-col px-6 pt-6",
            div { class: "flex items-center gap-2 text-sm text-muted-foreground",
                span { class: "size-2 animate-pulse rounded-full bg-rose-400" }
                "Running since {since}"
            }
            p { class: "mt-4 text-[26px] font-semibold leading-8", "{what}" }
            div { class: "flex flex-1 flex-col items-center justify-center py-10",
                span { class: "text-[72px] font-semibold tabular-nums leading-none", "{fmt_hms(seconds)}" }
                span { class: "mt-3 text-sm tabular-nums text-muted-foreground", "{today} today" }
            }
            div { class: "grid grid-cols-2 gap-3 pb-6",
                button {
                    class: "flex h-14 items-center justify-center gap-2 rounded-2xl bg-popover text-[17px] font-semibold",
                    onclick: move |_| {
                        let _ = stopper.timers.execute(TimerAction::Stop { at: stop_env.now(), id: None, on: None });
                    },
                    Pause { size: 20 }
                    "Pause"
                }
                button {
                    class: "flex h-14 items-center justify-center gap-2 rounded-2xl bg-primary text-[17px] font-semibold text-primary-foreground",
                    onclick: move |_| {
                        let _ = services.timers.execute(TimerAction::Stop { at: environment.now(), id: None, on: None });
                        on_close.call(());
                    },
                    Check { size: 20 }
                    "Done"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
