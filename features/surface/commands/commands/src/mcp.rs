//! The same commands as MCP tools.
//!
//! One tool per [`Command`] variant, named `task.<action>`, its arguments the
//! variant's own fields (the JSON Schema comes from the enum, so a new
//! command is a new tool with nothing written here). A call builds the same
//! `Command` the terminal does and sends it to [`execute_from`], so a tool and
//! a terminal command cannot disagree.
//!
//! What an assistant makes is told apart from what a person makes: a capture
//! says it came through MCP, and a capture or a to-do says the assistant made
//! it ([`Commands::made_by`]), not the person the server runs for.

use std::sync::Arc;

use architect_surface::{Class, Effect, Fault, Op, Surface, Value};
use capture::Source;
use people::Creator;
use schemars::schema_for;
use serde_json::{Map, json};

use crate::{Command, Env, Failure, Services, execute_from};

/// What the clock and the person are, for each call: so the server reads the
/// time at the call and not when it started.
pub type Environment = Arc<dyn Fn() -> Env + Send + Sync>;

/// The commands as a surface over `services`.
pub struct Commands {
    services: Services,
    env: Environment,
    assistant: Creator,
    ops: Vec<Op>,
}

impl Commands {
    /// The commands for an assistant with no name of its own.
    pub fn new(services: Services, env: Environment) -> Commands {
        Commands {
            services,
            env,
            assistant: Creator::new("bot:mcp", "Assistant"),
            ops: ops(),
        }
    }

    /// The commands for an assistant that has a name: who made what it makes.
    #[must_use]
    pub fn made_by(mut self, assistant: Creator) -> Commands {
        self.assistant = assistant;
        self
    }
}

/// The tools that change nothing, as [`Command::reads`] says it of a command.
const READS: [&str; 9] = [
    "inbox",
    "todos",
    "today",
    "events",
    "hidden_events",
    "find_event",
    "timers",
    "report",
    "projects",
];

/// One op per command, from the enum's schema.
fn ops() -> Vec<Op> {
    let schema = serde_json::to_value(schema_for!(Command)).expect("a schema is JSON");
    let defs = schema.get("$defs").cloned();
    let variants = schema.get("oneOf").and_then(Value::as_array).cloned().unwrap_or_default();
    variants
        .into_iter()
        .filter_map(|variant| {
            let name = variant["properties"]["action"]["const"].as_str()?.to_string();
            let description = variant.get("description").and_then(Value::as_str).unwrap_or_default().to_string();
            let mut input = variant;
            // The action is the tool's name, not an argument.
            if let Some(properties) = input.get_mut("properties").and_then(Value::as_object_mut) {
                properties.remove("action");
            }
            if let Some(required) = input.get_mut("required").and_then(Value::as_array_mut) {
                required.retain(|field| field != "action");
            }
            if let Some(object) = input.as_object_mut() {
                object.remove("description");
                object.insert("type".into(), json!("object"));
                object.entry("properties").or_insert_with(|| json!({}));
                if let Some(defs) = &defs {
                    object.insert("$defs".into(), defs.clone());
                }
            }
            let effect = if READS.contains(&name.as_str()) {
                Effect::Reads
            } else {
                Effect::Changes
            };
            Some(Op::new(format!("task.{name}"), effect, description, input))
        })
        .collect()
}

impl Surface for Commands {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let op = self.op(op)?;
        let mut arguments = match args {
            Value::Null => Map::new(),
            Value::Object(arguments) => arguments,
            other => return Err(Fault::bad_arguments(&op.name, format!("arguments are an object, not {other}"))),
        };
        arguments.insert("action".into(), Value::String(op.short().to_string()));
        let command: Command = serde_json::from_value(Value::Object(arguments)).map_err(|why| Fault::bad_arguments(&op.name, why))?;
        let env = Env {
            creator: self.assistant.clone(),
            ..(self.env)()
        };
        match execute_from(&self.services, &env, Source::Mcp, command) {
            Ok(reply) => Ok(serde_json::to_value(reply).expect("a reply is JSON")),
            Err(Failure::Input(why)) => Err(Fault::new(Class::BadCall, why)),
            Err(failure @ Failure::NotFound { .. }) => Err(Fault::new(Class::NotFound, failure.to_string())),
            Err(failure) => Err(Fault::refused(&failure)),
        }
    }
}
