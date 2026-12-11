use std::sync::Arc;

use architect_mcp::{Server, Session};
use architect_surface::Surface;
use serde_json::json;
use time::Zone;

use crate::{
    mcp::Commands,
    parse::{Invocation, parse},
    render::render,
    *,
};

fn env_at(now: i64) -> Env {
    Env {
        now: Instant(now),
        zone: Zone::utc(),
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

#[test]
fn a_capture_is_listed_in_the_inbox_and_processed_into_a_todo() {
    let services = task_assembly::in_memory();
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
    let Reply::Todos { todos } = run(&services, Command::Todos { all: false }) else {
        panic!("to-dos")
    };
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].title, "Call Sam");
    assert_eq!(todos[0].priority, "high");
    assert_eq!(todos[0].due.as_deref(), Some("2026-12-12"), "tomorrow, read from today's date");
}

#[test]
fn a_todo_is_added_listed_and_completed() {
    let services = task_assembly::in_memory();
    let id = id_of(run(
        &services,
        Command::AddTodo {
            words: "Pay the bill #money".into(),
        },
    ));
    run(&services, Command::Complete { id: id.clone() });
    let Reply::Todos { todos } = run(&services, Command::Todos { all: false }) else {
        panic!("to-dos")
    };
    assert!(todos.is_empty(), "a done to-do is not open");
    let Reply::Todos { todos } = run(&services, Command::Todos { all: true }) else {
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
    let services = task_assembly::in_memory();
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
    let services = task_assembly::in_memory();
    run(
        &services,
        Command::AddEvent {
            title: "Band practice".into(),
            start: "2026-12-14T19:00:00Z".into(),
            end: "2026-12-14T21:00:00Z".into(),
        },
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
    let services = task_assembly::in_memory();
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
    let Reply::Timers { running, .. } = execute(&services, &later, Command::Timers { limit: None }).expect("listed") else {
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

#[test]
fn arguments_become_the_same_commands() {
    let env = env();
    let read = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse(&args, &env)
    };
    assert_eq!(
        read(&["capture", "buy", "milk"]),
        Ok(Invocation::Run {
            command: Command::Capture { words: "buy milk".into() },
            json: false
        })
    );
    assert_eq!(
        read(&["--json", "todos", "--all"]),
        Ok(Invocation::Run {
            command: Command::Todos { all: true },
            json: true
        })
    );
    assert_eq!(
        read(&["timer", "start", "write", "docs", "--todo", "t1"]),
        Ok(Invocation::Run {
            command: Command::StartTimer {
                description: "write docs".into(),
                todo: Some("t1".into())
            },
            json: false
        })
    );
    assert_eq!(
        read(&["report"]),
        Ok(Invocation::Run {
            command: Command::Report {
                from: day("2026-12-05"),
                to: day("2026-12-11")
            },
            json: false
        }),
        "a report looks back a week"
    );
    assert_eq!(
        read(&["events", "2026-12-14"]),
        Ok(Invocation::Run {
            command: Command::Events {
                from: day("2026-12-14"),
                to: day("2026-12-14")
            },
            json: false
        })
    );
    assert_eq!(read(&["mcp"]), Ok(Invocation::Mcp));
    assert!(read(&["process", "c1", "later"]).is_err(), "a decision it does not know");
    assert!(read(&["frobnicate"]).is_err());
}

#[test]
fn a_reply_is_rendered_in_words() {
    let services = task_assembly::in_memory();
    run(&services, Command::Capture { words: "buy milk".into() });
    let text = render(&run(&services, Command::Inbox));
    assert!(text.starts_with("1 in the inbox"), "{text}");
    assert!(text.contains("buy milk"));
}

fn commands(services: &Services) -> Commands {
    Commands::new(services.clone(), Arc::new(env))
}

#[test]
fn every_command_is_a_tool_with_its_own_arguments() {
    let services = task_assembly::in_memory();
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
        "task.start_timer",
        "task.stop_timer",
        "task.timers",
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
    let services = task_assembly::in_memory();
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
    let services = task_assembly::in_memory();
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
