use std::sync::Arc;

use architect_mcp::{Server, Session};
use architect_surface::Surface;
use serde_json::json;
use time::{FixedZones, Offset, Rules, When, Zone, ZoneTable, Zoned};

use capture_fake::MemoryCaptures;
use event_fake::MemoryEvents;
use project::{App, ProjectAction, ProjectId};
use project_fake::MemoryProjects;
use timer_fake::MemoryTimers;
use todo_fake::MemoryTodos;

use crate::{mcp::Commands, *};

mod assistant;
mod events;
mod projects;
mod timers;
mod todos;
mod words;

/// The five services, each in memory.
fn in_memory() -> Services {
    Services {
        captures: Arc::new(MemoryCaptures::new()),
        todos: Arc::new(MemoryTodos::new()),
        events: Arc::new(MemoryEvents::new()),
        projects: Arc::new(MemoryProjects::new()),
        timers: Arc::new(MemoryTimers::new()),
    }
}

fn env_at(now: i64) -> Env {
    Env {
        now: Instant(now),
        zone: Zone::utc(),
        zones: Arc::new(FixedZones),
        creator: Creator::new("user:ana", "Ana"),
    }
}

fn env() -> Env {
    // 2026-12-11T12:00:00Z
    env_at(Instant::parse_rfc3339("2026-12-11T12:00:00Z").expect("a time").0)
}

fn run(services: &Services, command: Command) -> Reply {
    execute(services, &env(), command).expect("the command works")
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn id_of(reply: Reply) -> String {
    match reply {
        Reply::Done { id: Some(id) } => id,
        other => panic!("expected an id, got {other:?}"),
    }
}

/// A project called `name`, for tests about what is filed under one.
fn project(services: &Services, id: &str, name: &str) {
    let create = ProjectAction::Create {
        id: ProjectId(id.into()),
        name: name.into(),
        kind: String::new(),
        created: 0,
    };
    services.projects.execute(App::Task, create).expect("a project");
}

fn open_todos() -> Command {
    Command::Todos(TodoQuery::default())
}

fn every_todo() -> Command {
    Command::Todos(TodoQuery {
        all: true,
        ..TodoQuery::default()
    })
}

#[test]
fn a_capture_is_listed_in_the_inbox_and_processed_into_a_todo() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::Capture {
            words: "Call Sam tomorrow !high".into(),
        },
    ));
    let Reply::Inbox { captures } = run(&services, Command::Inbox) else {
        panic!("an inbox")
    };
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].words, "Call Sam tomorrow !high", "the words are kept as typed");

    run(
        &services,
        Command::Process {
            id: id.clone(),
            decision: Decision::Task,
        },
    );
    let Reply::Inbox { captures } = run(&services, Command::Inbox) else {
        panic!("an inbox")
    };
    assert!(captures.is_empty(), "a processed capture leaves the inbox");
    let Reply::Todos { todos, .. } = run(&services, open_todos()) else {
        panic!("to-dos")
    };
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].title, "Call Sam");
    assert_eq!(todos[0].priority, "high");
    assert_eq!(todos[0].due.as_deref(), Some("2026-12-12"), "tomorrow, read from today's date");
}

#[test]
fn a_todo_is_added_listed_and_completed() {
    let services = in_memory();
    let id = id_of(run(
        &services,
        Command::AddTodo {
            words: "Pay the bill #money".into(),
        },
    ));
    run(&services, Command::Complete { id: id.clone() });
    let Reply::Todos { todos, .. } = run(&services, open_todos()) else {
        panic!("to-dos")
    };
    assert!(todos.is_empty(), "a done to-do is not open");
    let Reply::Todos { todos, .. } = run(&services, every_todo()) else {
        panic!("to-dos")
    };
    assert_eq!(todos[0].status, "done");
    let refused = execute(&services, &env(), Command::Complete { id: "nope".into() });
    assert_eq!(
        refused,
        Err(Failure::NotFound {
            what: "to-do",
            id: "nope".into()
        })
    );
}

#[test]
fn today_shows_what_is_due_and_what_is_running() {
    let services = in_memory();
    run(
        &services,
        Command::AddTodo {
            words: "File taxes today".into(),
        },
    );
    run(&services, Command::Capture { words: "an idea".into() });
    run(
        &services,
        Command::StartTimer {
            description: "Taxes".into(),
            todo: None,
        },
    );
    let Reply::Today { inbox, todos, running, .. } = run(&services, Command::Today) else {
        panic!("today")
    };
    assert_eq!(inbox, 1);
    assert_eq!(todos.len(), 1);
    assert_eq!(running.expect("the timer is running").description, "Taxes");
}

#[test]
fn events_are_added_and_listed_in_a_range() {
    let services = in_memory();
    run(
        &services,
        Command::AddEvent(NewEvent {
            title: "Band practice".into(),
            start: "2026-12-14T19:00:00Z".into(),
            end: "2026-12-14T21:00:00Z".into(),
            ..NewEvent::default()
        }),
    );
    let Reply::Events { events } = run(
        &services,
        Command::Events {
            from: day("2026-12-14"),
            to: day("2026-12-14"),
        },
    ) else {
        panic!("events")
    };
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Band practice");
    let Reply::Events { events } = run(
        &services,
        Command::Events {
            from: day("2026-12-15"),
            to: day("2026-12-20"),
        },
    ) else {
        panic!("events")
    };
    assert!(events.is_empty(), "outside the range");
    let backwards = execute(
        &services,
        &env(),
        Command::Events {
            from: day("2026-12-20"),
            to: day("2026-12-15"),
        },
    );
    assert!(matches!(backwards, Err(Failure::Input(_))));
}

#[test]
fn the_timer_starts_stops_lists_and_reports() {
    let services = in_memory();
    let start = env();
    execute(
        &services,
        &start,
        Command::StartTimer {
            description: "Mixing".into(),
            todo: None,
        },
    )
    .expect("started");
    let later = env_at(start.now.0 + 5400);
    let Reply::Timers { running, .. } = execute(&services, &later, Command::Timers(TimerQuery::default())).expect("listed") else {
        panic!("timers")
    };
    assert_eq!(running.expect("running").seconds, 5400);
    execute(&services, &later, Command::StopTimer).expect("stopped");
    assert_eq!(
        execute(&services, &later, Command::StopTimer),
        Err(Failure::Timer(TimerError::NotRunning)),
        "nothing is left to stop"
    );
    let Reply::Report { total_seconds, by_day, .. } = execute(
        &services,
        &later,
        Command::Report {
            from: day("2026-12-11"),
            to: day("2026-12-11"),
        },
    )
    .expect("a report") else {
        panic!("a report")
    };
    assert_eq!(total_seconds, 5400);
    assert_eq!(by_day, vec![("2026-12-11".to_string(), 5400)]);
}

// ── in a zone whose clocks change ────────────────────────────────────────

fn new_york() -> ZoneTable {
    let at = |text: &str| Instant::parse_rfc3339(text).expect("a time");
    let rules = Rules {
        initial: Offset::hours_minutes(-5, 0),
        changes: vec![
            (at("2026-03-08T07:00:00Z"), Offset::hours_minutes(-4, 0)),
            (at("2026-11-01T06:00:00Z"), Offset::hours_minutes(-5, 0)),
        ],
    };
    ZoneTable::new().with("America/New_York", rules)
}

/// Someone in New York at `now`.
fn in_new_york(now: &str) -> Env {
    Env {
        zone: Zone::new("America/New_York"),
        zones: Arc::new(new_york()),
        ..env_at(Instant::parse_rfc3339(now).expect("a time").0)
    }
}

#[test]
fn tomorrow_said_in_the_evening_is_the_next_day_where_the_person_is() {
    let services = in_memory();
    // 20:30 on Friday the 11th, already the 12th in UTC.
    let evening = in_new_york("2026-12-12T01:30:00Z");
    assert_eq!(evening.today(), day("2026-12-11"));
    let words = "Call Sam tomorrow".to_string();
    execute(&services, &evening, Command::AddTodo { words }).expect("added");
    let Reply::Todos { todos, .. } = run(&services, Command::Todos(TodoQuery::default())) else {
        panic!("to-dos")
    };
    assert_eq!(todos[0].due.as_deref(), Some("2026-12-12"));
}

#[test]
fn a_report_across_the_change_of_clocks_cuts_each_day_at_its_own_midnight() {
    let services = in_memory();
    // 00:10 to 00:50 on 31 October, summer time still.
    let start = Command::StartTimer {
        description: "Mixing".into(),
        todo: None,
    };
    execute(&services, &in_new_york("2026-10-31T04:10:00Z"), start).expect("started");
    execute(&services, &in_new_york("2026-10-31T04:50:00Z"), Command::StopTimer).expect("stopped");
    // Asked on 2 November, when the clocks have gone back.
    let week = Command::Report {
        from: day("2026-10-27"),
        to: day("2026-11-02"),
    };
    let Reply::Report { by_day, .. } = execute(&services, &in_new_york("2026-11-02T15:00:00Z"), week).expect("a report") else {
        panic!("a report")
    };
    assert_eq!(by_day, vec![("2026-10-31".to_string(), 40 * 60)]);
}

#[test]
fn today_and_events_show_a_meeting_since_october_at_its_own_hour_in_december() {
    let services = Services {
        events: Arc::new(MemoryEvents::with_zones(new_york())),
        ..in_memory()
    };
    // Wednesdays at 19:00 in New York, from 7 October.
    let first = Instant::parse_rfc3339("2026-10-07T23:00:00Z").expect("a time");
    let start = Zoned::new(first, Zone::new("America/New_York"), Offset::hours_minutes(-4, 0));
    let when = When::Timed {
        end: start.plus(Duration::hours(1)),
        start,
    };
    let mut meeting = Event::new("choir", "Choir", when);
    meeting.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    services.events.execute(event::EventAction::Add { event: meeting }).expect("added");

    let env = in_new_york("2026-12-16T15:00:00Z");
    let Reply::Today { events: today, .. } = execute(&services, &env, Command::Today).expect("today") else {
        panic!("today")
    };
    let wednesday = Command::Events {
        from: day("2026-12-16"),
        to: day("2026-12-16"),
    };
    let Reply::Events { events } = execute(&services, &env, wednesday).expect("events") else {
        panic!("events")
    };
    assert_eq!(today.len(), 1);
    assert_eq!(today[0].start, "2026-12-17T00:00:00Z", "19:00 in New York, in winter too");
    assert_eq!(today, events, "the two say the same");
}

#[test]
fn an_event_added_here_is_stored_in_the_persons_zone_by_name() {
    let services = in_memory();
    let command = Command::AddEvent(NewEvent {
        title: "Band practice".into(),
        start: "2026-12-14T19:00:00-05:00".into(),
        end: "2026-12-14T21:00:00-05:00".into(),
        ..NewEvent::default()
    });
    let id = id_of(execute(&services, &in_new_york("2026-12-11T15:00:00Z"), command).expect("added"));
    let event = services.events.get(event::EventId(id)).expect("it is there");
    let When::Timed { start, .. } = &event.when else {
        panic!("it has an hour")
    };
    assert_eq!(
        (start.zone.name(), start.local().to_string().as_str()),
        ("America/New_York", "2026-12-14T19:00")
    );
}

fn commands(services: &Services) -> Commands {
    Commands::new(services.clone(), Arc::new(env))
}

#[test]
fn every_command_is_a_tool_with_its_own_arguments() {
    let services = in_memory();
    let surface = commands(&services);
    let names: Vec<&str> = surface.ops().iter().map(|op| op.name.as_str()).collect();
    for want in [
        "task.capture",
        "task.inbox",
        "task.process",
        "task.todos",
        "task.add_todo",
        "task.complete",
        "task.today",
        "task.add_event",
        "task.events",
        "task.edit_todo",
        "task.edit_event",
        "task.skip_event",
        "task.restore_event",
        "task.hidden_events",
        "task.find_event",
        "task.start_timer",
        "task.stop_timer",
        "task.timers",
        "task.edit_entry",
        "task.projects",
        "task.edit_project",
        "task.report",
    ] {
        assert!(names.contains(&want), "{want} is missing from {names:?}");
    }
    for op in surface.ops() {
        assert_eq!(op.input["type"], "object", "{} takes an object", op.name);
        assert!(
            op.input["properties"].get("action").is_none(),
            "{}: the action is the tool, not an argument",
            op.name
        );
    }
    let capture = surface.op("task.capture").expect("a tool");
    assert_eq!(capture.input["required"], json!(["words"]));
}

#[test]
fn a_tool_call_does_what_the_terminal_command_does() {
    let services = in_memory();
    let surface = commands(&services);
    let made = surface
        .call("task.capture", json!({ "words": "from an assistant" }))
        .expect("it works");
    assert_eq!(made["reply"], "done");
    let inbox = surface.call("task.inbox", json!(null)).expect("it works");
    assert_eq!(inbox["captures"][0]["words"], "from an assistant");

    // The terminal sees what the tool wrote: the same services, the same action.
    let Reply::Inbox { captures } = run(&services, Command::Inbox) else {
        panic!("an inbox")
    };
    assert_eq!(captures.len(), 1);

    let bad = surface.call("task.capture", json!({ "nope": 1 })).expect_err("words are required");
    assert_eq!(bad.class, architect_surface::Class::BadCall);
    let missing = surface
        .call("task.complete", json!({ "id": "x" }))
        .expect_err("there is no such to-do");
    assert_eq!(missing.class, architect_surface::Class::NotFound);
}

#[test]
fn the_mcp_server_lists_and_calls_the_tools_over_json_rpc() {
    let services = in_memory();
    let server = Server::new("task", "0", Arc::new(commands(&services)));
    let mut session = Session::default();
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } } });
    server.handle(&mut session, init);
    let listed = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let tools = listed[0]["result"]["tools"].as_array().expect("tools");
    assert!(tools.iter().any(|tool| tool["name"] == "task_capture"), "{tools:?}");
    let called = server.handle(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "task_capture", "arguments": { "words": "over MCP" } } }),
    );
    assert_eq!(called[0]["result"]["isError"], json!(false), "{called:?}");
    assert_eq!(services.captures.list().len(), 1);
}

#[test]
fn the_lines_after_the_first_of_a_capture_are_the_notes_of_its_todo() {
    let services = in_memory();
    let words = "Dentist\n14 High St\nbring the x-rays".to_string();
    let id = id_of(run(&services, Command::Capture { words }));
    let decision = Decision::Task;
    run(&services, Command::Process { id, decision });
    let todo = services.todos.list().iter().next().cloned().expect("a to-do");
    assert_eq!(
        (todo.title.as_str(), todo.notes.as_str()),
        ("Dentist", "14 High St\nbring the x-rays")
    );
}
