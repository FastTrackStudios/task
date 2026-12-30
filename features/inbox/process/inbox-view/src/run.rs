//! Carrying a plan out: the writes of an outcome, in order, to the five
//! stores. The plan is `process`'s; this is the one place the screen turns a
//! `Write` into a service call, so it is the same for the deck, the card
//! and process-now.

use capture::CapturesRef;
use event::EventsRef;
use people::Creator;
use process::{Failed, Sink, Write, WriteError, carry_out};
use project::ProjectsRef;
use timer::TimersRef;
use todo::TodosRef;

/// The services the inbox writes to and reads from, handed in by the app.
#[derive(Clone)]
pub struct InboxServices {
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub timers: TimersRef,
    pub projects: ProjectsRef,
    /// Who I am: a capture of mine says "from you".
    pub me: Creator,
}

impl PartialEq for InboxServices {
    fn eq(&self, other: &InboxServices) -> bool {
        kit::signals::same_handle(&self.captures, &other.captures)
            && kit::signals::same_handle(&self.todos, &other.todos)
            && kit::signals::same_handle(&self.events, &other.events)
            && kit::signals::same_handle(&self.timers, &other.timers)
            && kit::signals::same_handle(&self.projects, &other.projects)
            && self.me == other.me
    }
}

/// `process::Sink` over the services.
struct ServiceSink<'a>(&'a InboxServices);

impl Sink for ServiceSink<'_> {
    fn write(&mut self, write: &Write) -> Result<(), WriteError> {
        use capture::Captures as _;
        use event::Events as _;
        use project::Projects as _;
        use timer::Timers as _;
        use todo::Todos as _;
        let services = self.0;
        match write {
            Write::Capture { action } => services.captures.execute(action.clone())?,
            Write::Todo { action } => services.todos.execute(action.clone())?,
            Write::Event { action } => services.events.execute(action.clone())?,
            Write::Project { by, action } => services.projects.execute(*by, action.clone())?,
            Write::Timer { action } => services.timers.execute(action.clone())?,
        }
        Ok(())
    }
}

impl InboxServices {
    /// Send `writes`, in order, stopping at the first a store refuses.
    pub fn run(&self, writes: &[Write]) -> Result<(), Failed> {
        carry_out(writes, &mut ServiceSink(self))
    }
}

/// An error as the words a person reads: the contract's own message.
pub fn words_for(failed: &Failed) -> String {
    failed.why.to_string()
}

/// Carry out one outcome on a card: plan it (the capture's own change last),
/// write it, and say what was decided. An error is the contract's own words;
/// the capture stays in the inbox, open, when any write is refused.
pub fn decide(
    services: &InboxServices,
    card: &process::Card,
    outcome: &process::Outcome,
    today: time::Date,
) -> Result<crate::deck::Decided, String> {
    use capture::Captures as _;
    // A card in the deck can be hours old: what is decided about is the capture
    // as it is now.
    let card = &card
        .as_of_now(services.captures.get(card.capture.id.clone()))
        .map_err(|why| why.to_string())?;
    let outcome = &started_after_the_running(services, outcome);
    let plan = process::plan(card, outcome, today).map_err(|why| why.to_string())?;
    services.run(&plan.writes).map_err(|failed| words_for(&failed))?;
    Ok(crate::deck::decided(outcome, &plan, &card.capture, today))
}

/// `outcome`, with a clock that starts no earlier than the one that runs. One
/// started on a device whose clock is ahead starts after now: it ends where it
/// started, and the new one goes on from there.
fn started_after_the_running(services: &InboxServices, outcome: &process::Outcome) -> process::Outcome {
    use timer::Timers as _;
    let mut outcome = outcome.clone();
    if let process::Outcome::DoNow { at, .. } = &mut outcome
        && let Some(running) = services.timers.log().running()
    {
        *at = running.start.max(*at);
    }
    outcome
}

/// Stop the clock of a to-do done now, and complete it or leave it open.
pub fn follow(services: &InboxServices, how: &process::Follow) -> Result<(), String> {
    use timer::Timers as _;
    let timers = services.timers.log();
    services
        .run(&process::follow(how, &timers).writes)
        .map_err(|failed| words_for(&failed))
}

/// Take a decision back: write the capture as it was.
///
/// # Errors
///
/// When something has been made of it since, on another device: that stands,
/// or the words would be in the inbox and be a to-do as well.
pub fn undo(services: &InboxServices, writes: &[Write]) -> Result<(), String> {
    use capture::Captures as _;
    let is_made = |write: &Write| match write {
        Write::Capture {
            action: capture::CaptureAction::Put { capture },
        } => services.captures.get(capture.id.clone()).is_some_and(|now| now.into.is_some()),
        _ => false,
    };
    if writes.iter().any(is_made) {
        return Err("Something was made of it on another device".to_string());
    }
    services.run(writes).map_err(|failed| words_for(&failed))
}

/// Close a card with nothing decided: an unstored capture is filed, open.
pub fn close_undecided(services: &InboxServices, card: &process::Card) -> Result<(), String> {
    services
        .run(&process::close_undecided(card).writes)
        .map_err(|failed| words_for(&failed))
}
