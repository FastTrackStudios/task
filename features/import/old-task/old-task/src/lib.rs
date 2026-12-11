//! Old Task's org data, turned into the new contracts' actions.
//!
//! Pure code: [`plan`] takes an [`OldOrg`] (what the files said, as values)
//! and answers with a [`Plan`]; [`replay`] sends a plan to the stores (or
//! rehearses it) and answers with a [`Report`]. Reading the folder from disk
//! is `old-task-folder`'s job.

mod captures;
mod clock;
mod common;
mod events;
mod front;
mod org;
mod plan;
mod projects;
mod replay;
mod report;
mod timers;
mod todos;

pub use org::{Area, Missing, OldOrg, Page, Session, Unreadable};
pub use plan::{Item, Options, Plan, plan};
pub use replay::{Sinks, replay};
pub use report::{Caveat, Counts, Kind, Loss, Note, Reason, Report, Skipped};

#[cfg(test)]
mod tests;
