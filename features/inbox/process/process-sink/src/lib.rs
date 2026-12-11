//! Where a processed capture's writes go: the five services.
//!
//! `process` plans what a decision does as data (a list of [`Write`]s, each
//! for one store) and stops at the first write a store refuses. [`Stores`] is
//! the [`Sink`] those writes go to: it sends each to the service it is for,
//! through that service's one `execute`, so a decision made in the inbox
//! deck, the CLI or over MCP is written the same way a to-do added by hand
//! is. Only an assembly depends on it.

use capture::{Captures, CapturesRef};
use event::{Events, EventsRef};
use process::{Sink, Write, WriteError};
use project::{Projects, ProjectsRef};
use timer::{Timers, TimersRef};
use todo::{Todos, TodosRef};

/// The five services a decision writes to.
#[derive(Clone)]
pub struct Stores {
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub projects: ProjectsRef,
    pub timers: TimersRef,
}

impl Sink for Stores {
    fn write(&mut self, write: &Write) -> Result<(), WriteError> {
        match write {
            Write::Capture { action } => self.captures.execute(action.clone())?,
            Write::Todo { action } => self.todos.execute(action.clone())?,
            Write::Event { action } => self.events.execute(action.clone())?,
            Write::Project { by, action } => self.projects.execute(*by, action.clone())?,
            Write::Timer { action } => self.timers.execute(action.clone())?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
