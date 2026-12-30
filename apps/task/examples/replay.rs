//! Fills a test node with made-up data: reads one action per line from
//! standard input and sends each to its service, as every surface does.
//!
//! ```sh
//! scripts/demo/data.py | TASK_NODE=ws://127.0.0.1:18321/sync \
//!     cargo run -p task --no-default-features --example replay
//! ```
//!
//! A line is `{"to": "todo", "do": {"action": "complete", ...}}`. It refuses
//! to run without `TASK_NODE`, so it never writes to this computer's own node.

use std::{io::BufRead as _, process::ExitCode, time::Duration};

use capture::Captures as _;
use event::Events as _;
use project::Projects as _;
use serde_json::Value;
use task_assembly::{Live, Options, PersonZones, Services};
use timer::Timers as _;
use todo::Todos as _;

fn main() -> ExitCode {
    match run() {
        Ok(count) => {
            println!("{count} actions");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<usize, String> {
    let node = std::env::var("TASK_NODE").map_err(|_| "TASK_NODE names the test node to fill")?;
    let copies = std::env::temp_dir().join(format!("task-replay-{}", std::process::id()));
    task_assembly::keep_copies_in(&copies);
    let options = Options {
        org: std::env::var("TASK_ORG").unwrap_or_else(|_| "personal".to_string()),
        node: Some(node.clone()),
        token: None,
    };
    let live: Live = task_assembly::live(options, PersonZones::new(None));
    if !live.wait_synced(Duration::from_secs(10)) {
        return Err(format!("no answer from {node}"));
    }
    let mut count = 0;
    for (at, line) in std::io::stdin().lock().lines().enumerate() {
        let line = line.map_err(|why| why.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        send(&live.services, &line).map_err(|why| format!("line {}: {why}: {line}", at + 1))?;
        count += 1;
    }
    if !live.flush(Duration::from_secs(60)) {
        return Err("the node did not take everything".to_string());
    }
    Ok(count)
}

/// Send one line's action to the service it names.
fn send(services: &Services, line: &str) -> Result<(), String> {
    let mut line: Value = serde_json::from_str(line).map_err(|why| why.to_string())?;
    let action = line["do"].take();
    let read = |why: serde_json::Error| why.to_string();
    match line["to"].as_str() {
        Some("capture") => services
            .captures
            .execute(serde_json::from_value(action).map_err(read)?)
            .map_err(|why| why.to_string()),
        Some("todo") => services
            .todos
            .execute(serde_json::from_value(action).map_err(read)?)
            .map_err(|why| why.to_string()),
        Some("event") => services
            .events
            .execute(serde_json::from_value(action).map_err(read)?)
            .map_err(|why| why.to_string()),
        Some("timer") => services
            .timers
            .execute(serde_json::from_value(action).map_err(read)?)
            .map_err(|why| why.to_string()),
        Some("project") => {
            let by = serde_json::from_value(line["by"].take()).map_err(read)?;
            services
                .projects
                .execute(by, serde_json::from_value(action).map_err(read)?)
                .map_err(|why| why.to_string())
        }
        other => Err(format!("no service called {other:?}")),
    }
}
