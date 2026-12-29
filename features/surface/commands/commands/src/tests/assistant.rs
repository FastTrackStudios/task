//! What is different when an assistant asks, over MCP.

use architect_surface::{Class, Effect};

use super::*;

#[test]
fn an_assistants_capture_says_it_came_over_mcp_and_who_made_it() {
    let services = in_memory();
    commands(&services)
        .call("task.capture", json!({ "words": "Renew the domain" }))
        .expect("captured");
    let captures = services.captures.list();
    let capture = captures.iter().next().expect("one capture");
    assert_eq!(capture.source, Source::Mcp);
    assert_eq!(capture.creator, Creator::new("bot:mcp", "Assistant"), "not the person's own");
}

#[test]
fn an_assistant_with_a_name_makes_things_in_its_name() {
    let services = in_memory();
    let atlas = Creator::new("bot:atlas", "Atlas");
    let commands = commands(&services).made_by(atlas.clone());
    commands
        .call("task.add_todo", json!({ "words": "Pay the invoice" }))
        .expect("added");
    let todos = services.todos.list();
    assert_eq!(todos.iter().next().expect("one to-do").creator, atlas);
}

#[test]
fn a_capture_typed_at_a_terminal_is_the_persons_own() {
    let services = in_memory();
    run(
        &services,
        Command::Capture {
            words: "Renew the domain".into(),
        },
    );
    let captures = services.captures.list();
    let capture = captures.iter().next().expect("one capture");
    assert_eq!((&capture.source, &capture.creator), (&Source::Cli, &env().creator));
}

#[test]
fn an_assistant_changes_a_todo_and_a_misspelt_argument_is_refused() {
    let services = in_memory();
    let id = id_of(run(&services, Command::AddTodo { words: "Buy gifts".into() }));
    let server = Server::new("task", "0", Arc::new(commands(&services)));
    server
        .call_op("task.edit_todo", json!({ "id": id, "due": "2026-12-24", "add_tags": ["shopping"] }))
        .expect("changed");
    let todos = server.call_op("task.todos", json!({ "limit": 5 })).expect("listed");
    assert_eq!(todos["total"], 1);
    assert_eq!(todos["todos"][0]["due"], "2026-12-24");
    assert_eq!(todos["todos"][0]["tags"], json!(["shopping"]));
    let misspelt = server
        .call_op("task.edit_todo", json!({ "id": id, "deadline": "2026-12-25" }))
        .expect_err("there is no such argument");
    assert_eq!(misspelt.class, Class::BadCall);
}

#[test]
fn every_tool_says_what_it_does_what_it_takes_and_whether_it_only_reads() {
    let services = in_memory();
    let surface = commands(&services);
    let takes = |tool: &str, argument: &str| {
        let op = surface.op(tool).expect("a tool");
        assert!(
            op.input["properties"].get(argument).is_some(),
            "{tool} takes {argument}: {}",
            op.input
        );
    };
    takes("task.edit_todo", "waiting_on");
    takes("task.todos", "due_by");
    takes("task.edit_event", "scope");
    takes("task.add_event", "reference");
    takes("task.timers", "project");
    takes("task.edit_entry", "end");
    takes("task.edit_project", "target");
    assert_eq!(surface.op("task.edit_todo").expect("a tool").input["required"], json!(["id"]));
    for op in surface.ops() {
        assert!(!op.description.is_empty(), "{} says what it does", op.name);
        assert!(op.input.get("$ref").is_none(), "{} says its arguments itself", op.name);
    }
    let reading: Vec<&str> = surface
        .ops()
        .iter()
        .filter(|op| op.effect == Effect::Reads)
        .map(architect_surface::Op::short)
        .collect();
    assert_eq!(
        reading,
        [
            "inbox",
            "todos",
            "today",
            "events",
            "hidden_events",
            "find_event",
            "timers",
            "report",
            "projects"
        ]
    );
}
