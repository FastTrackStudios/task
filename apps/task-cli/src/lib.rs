//! The `task` command line: arguments in, one [`commands::Command`] out, and
//! the reply in words.
//!
//! What a command does is `commands::execute`, the same for the terminal, MCP
//! over stdio (`task mcp`) and MCP over HTTP (the always-on peer). This crate
//! only reads arguments ([`parse`]), which day it is where the person is
//! ([`place`]), and writes replies ([`render`]), and `task import old-task` (what it asks for is [`parse::Invocation::ImportOldTask`];
//! the work is `task-assembly`'s).

pub mod offline;
pub mod parse;
pub mod place;
pub mod render;

#[cfg(test)]
mod tests;
