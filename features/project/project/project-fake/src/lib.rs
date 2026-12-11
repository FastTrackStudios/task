//! A project store in memory, for tests, kept by the contract's rule
//! ([`Portfolio::apply`]), so it keeps the same promises as the documents
//! (`project-conformance`).

use project::{App, Portfolio, Project, ProjectAction, ProjectError, ProjectId, Projects};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

/// Projects held in memory; a watch channel tells subscribers.
pub struct MemoryProjects {
    portfolio: watch::Sender<Portfolio>,
}

impl Default for MemoryProjects {
    fn default() -> Self {
        MemoryProjects {
            portfolio: watch::Sender::new(Portfolio::new()),
        }
    }
}

impl MemoryProjects {
    pub fn new() -> MemoryProjects {
        MemoryProjects::default()
    }
}

impl Projects for MemoryProjects {
    fn execute(&self, by: App, action: ProjectAction) -> Result<(), ProjectError> {
        // Check and replace under one lock, so two callers can't both win.
        let mut outcome = Ok(());
        self.portfolio.send_if_modified(|portfolio| match portfolio.apply(by, &action) {
            Ok(next) => {
                *portfolio = next;
                true
            }
            Err(why) => {
                outcome = Err(why);
                false
            }
        });
        outcome
    }

    fn get(&self, id: ProjectId) -> Option<Project> {
        self.portfolio.borrow().get(&id).cloned()
    }

    fn portfolio(&self) -> Portfolio {
        self.portfolio.borrow().clone()
    }

    fn changes(&self) -> architect::Subscription<Portfolio> {
        Box::pin(WatchStream::new(self.portfolio.subscribe()))
    }
}
