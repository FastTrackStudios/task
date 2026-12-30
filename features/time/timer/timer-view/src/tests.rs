//! The timer rendered against the fakes.

use std::sync::Arc;

use kit::{Device, KitProvider};
use project::{App, ProjectAction, ProjectId};
use project_fake::MemoryProjects;
use time::Instant;
use timer::{For, TimerAction};
use timer_fake::MemoryTimers;
use todo::{Todo, TodoAction};
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-11T17:07:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

/// One project, "Album", and one open to-do in it, "Mix the bridge".
fn services(timers: &Arc<MemoryTimers>) -> TimerServices {
    let (todos, projects) = (MemoryTodos::new(), MemoryProjects::new());
    let album = ProjectId("p1".into());
    projects
        .execute(
            App::Task,
            ProjectAction::Create {
                id: album.clone(),
                name: "Album".into(),
                kind: String::new(),
                created: 0,
            },
        )
        .expect("created");
    let mut todo = Todo::new("t1", "Mix the bridge", Instant(0));
    todo.project = Some(album);
    todos.execute(TodoAction::Add { todo }).expect("added");
    TimerServices {
        timers: timers.clone(),
        todos: Arc::new(todos),
        projects: Arc::new(projects),
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TimerServices,
    mode: Mode,
    device: Device,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: props.device.clone(),
            TimerView { services: props.services.clone(), mode: props.mode }
        }
    }
}

fn render_on(device: Device, timers: &Arc<MemoryTimers>, mode: Mode) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: services(timers),
            mode,
            device,
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn render(timers: &Arc<MemoryTimers>, mode: Mode) -> String {
    render_on(Device::in_memory(), timers, mode)
}

fn log(timers: &MemoryTimers, id: &str, start: &str, end: &str, what: &str, on: For) {
    timers
        .execute(TimerAction::Log {
            id: EntryId(id.into()),
            start: at(start),
            end: at(end),
            description: what.into(),
            on,
        })
        .expect("logged");
}

fn run(timers: &MemoryTimers, what: &str) {
    timers
        .execute(TimerAction::Start {
            id: EntryId("r".into()),
            at: at("2026-12-11T16:00:00Z"),
            description: what.into(),
            on: For::None,
        })
        .expect("started");
}

fn holds(html: &str, all: &[&str]) {
    for words in all {
        assert!(html.contains(words), "{words}: {html}");
    }
}

#[test]
fn entries_show_by_day_with_the_report() {
    let timers = Arc::new(MemoryTimers::new());
    let bridge = For::Todo("t1".into());
    log(&timers, "a", "2026-12-11T09:00:00Z", "2026-12-11T10:30:00Z", "Drums", bridge);
    log(&timers, "b", "2026-12-10T09:00:00Z", "2026-12-10T09:45:00Z", "Emails", For::None);
    let html = render(&timers, Mode::Timer);
    holds(&html, &["Today", "Drums", "9 AM to 10:30 AM", "1h 30m", "Continue Drums"]);
    holds(&html, &["Yesterday", "Emails", "45m", "Continue Emails"]);
    // Both this week: by day, and by project with its real name.
    holds(&html, &["This week", "2h 15m", "1:30", "0:45", "Album", "No project"]);
    assert!(!html.contains("p1") && !html.contains("Delete"), "{html}");
}

#[test]
fn an_empty_log_says_so() {
    let html = render(&Arc::new(MemoryTimers::new()), Mode::Timer);
    holds(&html, &["No time logged yet", "What are you working on?", "Log past time"]);
    assert!(!html.contains("This week"), "{html}");
}

#[test]
fn a_running_timer_shows_its_clock_and_stop() {
    let timers = Arc::new(MemoryTimers::new());
    run(&timers, "Edit vocals");
    let html = render(&timers, Mode::Timer);
    holds(&html, &["Edit vocals", "1:07:00", "Pause", "Stop", "Switch", "No project"]);
    let focus = render(&timers, Mode::Focus);
    holds(&focus, &["Running since 4 PM", "Edit vocals", "1:07:00", "Pause", "Done"]);
}

#[test]
fn focus_with_nothing_running_offers_one_start() {
    let html = render(&Arc::new(MemoryTimers::new()), Mode::Focus);
    holds(&html, &["No timer running", "Start a timer"]);
}

#[test]
fn a_pause_is_there_after_leaving_the_screen() {
    let timers = Arc::new(MemoryTimers::new());
    log(&timers, "a", "2026-12-11T16:00:00Z", "2026-12-11T16:30:00Z", "Drums", For::None);
    let device = Device::in_memory();
    device.set("timer.paused", "a");
    let html = render_on(device.clone(), &timers, Mode::Timer);
    holds(&html, &["Paused", "0:30:00", "Resume", "Discard"]);
    holds(&render_on(device, &timers, Mode::Focus), &["Paused", "Drums", "Resume", "Done"]);
}

// ── the sheet ──

#[derive(Props, Clone, PartialEq)]
struct SheetHarness {
    services: TimerServices,
    sheet: Sheet,
}

fn sheet_harness(props: SheetHarness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            Beneath { services: props.services.clone(), sheet: props.sheet.clone() }
        }
    }
}

/// What the timer screen holds for its sheets, without the screen.
#[component]
fn Beneath(services: TimerServices, sheet: Sheet) -> Element {
    use_context_provider(|| {
        Held(Rc::new(RefCell::new(Stores {
            log: services.timers.log(),
            todos: services.todos.list(),
            portfolio: services.projects.portfolio(),
        })))
    });
    let paused = use_signal(|| None::<EntryId>);
    use_context_provider(|| PausedEntry(paused));
    rsx! {
        TimerSheet { services, sheet, on_close: |()| {} }
    }
}

fn render_sheet(timers: &Arc<MemoryTimers>, sheet: Sheet) -> String {
    let services = services(timers);
    let mut dom = VirtualDom::new_with_props(sheet_harness, SheetHarness { services, sheet });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn an_entry_opens_with_its_fields() {
    let timers = Arc::new(MemoryTimers::new());
    let bridge = For::Todo("t1".into());
    log(&timers, "a", "2026-12-10T22:00:00Z", "2026-12-11T00:30:00Z", "Drums", bridge);
    log(&timers, "b", "2026-12-11T00:00:00Z", "2026-12-11T01:00:00Z", "Emails", For::None);
    let entry = timers.get(EntryId("a".into())).expect("there");
    let html = render_sheet(&timers, Sheet::Edit(entry));
    holds(
        &html,
        &["Drums", "Mix the bridge", "2026-12-10", "22:00", "00:30", "Dec 11", "2h 30m"],
    );
    holds(&html, &["Overlaps Emails", "Trim", "Delete entry", "Done"]);
}

#[test]
fn past_time_starts_from_what_is_free() {
    let timers = Arc::new(MemoryTimers::new());
    log(&timers, "a", "2026-12-11T09:00:00Z", "2026-12-11T15:00:00Z", "Drums", For::None);
    let today = Environment::fixed(at(NOW)).today();
    let html = render_sheet(&timers, Sheet::Log(today));
    holds(&html, &["2026-12-11", "15:00", "17:07", "2h 7m", "No project"]);
    assert!(!html.contains("Delete") && !html.contains("Overlaps"), "{html}");
}

#[test]
fn an_entry_is_filed_from_a_list_of_names() {
    let timers = Arc::new(MemoryTimers::new());
    run(&timers, "Edit vocals");
    let entry = timers.get(EntryId("r".into())).expect("running");
    let html = render_sheet(&timers, Sheet::File(entry));
    holds(&html, &["No project", "Album", "Mix the bridge"]);
}
