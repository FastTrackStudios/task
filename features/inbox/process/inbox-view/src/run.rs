//! Carrying a plan out: the writes of an outcome, in order, to the five
//! stores. The plan is `process`'s; this is the one place the screen turns a
//! `Write` into a service call, so it is the same for the deck, the card
//! and process-now.

use capture::{Capture, CaptureAction, CaptureError, CapturesRef};
use event::EventsRef;
use people::Creator;
use process::{Failed, Follow, ProcessError, Sink, Write, WriteError, carry_out};
use project::ProjectsRef;
use timer::{For, TimerAction, TimersRef};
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

/// What to say when the capture was decided somewhere else since the card
/// came up (another device, an assistant): the contract's own words name its
/// id, which says nothing to a person.
const ALREADY: &str = "This one was already dealt with.";

fn already(why: &CaptureError) -> bool {
    matches!(
        why,
        CaptureError::NoSuchCapture { .. } | CaptureError::NotWaiting { .. } | CaptureError::NotSuggested { .. }
    )
}

/// An error as the words a person reads: the contract's own message, except
/// for a capture that is no longer waiting.
pub fn words_for(failed: &Failed) -> String {
    match &failed.why {
        WriteError::Capture(why) if already(why) => ALREADY.to_string(),
        why => why.to_string(),
    }
}

/// Carry out one outcome on a card: plan it (the capture's own change last),
/// write it, and say what was decided. The capture stays in the inbox, open,
/// when any write is refused, and the error is in words.
pub fn decide(
    services: &InboxServices,
    card: &process::Card,
    outcome: &process::Outcome,
    today: time::Date,
) -> Result<crate::deck::Decided, String> {
    let plan = process::plan(card, outcome, today).map_err(|why| match &why {
        ProcessError::Capture(refused) if already(refused) => ALREADY.to_string(),
        _ => why.to_string(),
    })?;
    services.run(&plan.writes).map_err(|failed| words_for(&failed))?;
    Ok(crate::deck::decided(outcome, &plan, &card.capture, today))
}

/// Stop the clock of a to-do done now, and complete it or leave it open.
/// The clock is only stopped when it is still this to-do's: stopped or
/// switched on another device meanwhile, there is nothing here to stop, and
/// the to-do is completed all the same.
pub fn follow(services: &InboxServices, how: &Follow) -> Result<(), String> {
    use timer::Timers as _;
    let (Follow::Pause { todo, .. } | Follow::Done { todo, .. }) = how;
    let clock_is_its_own = services
        .timers
        .log()
        .running()
        .is_some_and(|entry| entry.on == For::Todo(todo.0.clone()));
    let writes: Vec<Write> = process::follow(how)
        .writes
        .into_iter()
        .filter(|write| {
            clock_is_its_own
                || !matches!(
                    write,
                    Write::Timer {
                        action: TimerAction::Stop { .. }
                    }
                )
        })
        .collect();
    services.run(&writes).map_err(|failed| words_for(&failed))
}

/// Take a decision back: write the capture as it was.
pub fn undo(services: &InboxServices, writes: &[Write]) -> Result<(), String> {
    services.run(writes).map_err(|failed| words_for(&failed))
}

/// The writes that take back a decision on words that were never in the
/// inbox (process now): they are filed there, open, as they were typed, so
/// however the decision went nothing is lost.
pub fn file_open(capture: &Capture) -> Vec<Write> {
    vec![Write::Capture {
        action: CaptureAction::Put { capture: capture.clone() },
    }]
}

/// Close a card with nothing decided: an unstored capture is filed, open.
pub fn close_undecided(services: &InboxServices, card: &process::Card) -> Result<(), String> {
    services
        .run(&process::close_undecided(card).writes)
        .map_err(|failed| words_for(&failed))
}
