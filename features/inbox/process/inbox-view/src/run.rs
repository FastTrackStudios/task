//! Carrying a plan out: the writes of an outcome, in order, to the five
//! stores. The plan is `process`'s; this is the one place the screen turns a
//! `Write` into a service call, so it is the same for the deck, the card
//! and process-now.

use capture::{Capture, CaptureAction, CaptureError, CapturesRef};
use event::EventsRef;
use people::Creator;
use process::{Card, Failed, Follow, Outcome, ProcessError, Sink, Write, WriteError, carry_out};
use project::ProjectsRef;
use timer::{Entry, For, TimerAction, TimersRef};
use todo::{TodoAction, TodosRef};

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
    matches!(why, CaptureError::NoSuchCapture { .. } | CaptureError::NotWaiting { .. })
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
///
/// It is planned on the capture **as the store has it now**, not as it was
/// when the card came up: one dealt with meanwhile (a second press, another
/// device) is refused before anything is made of it, and an Undo puts back
/// what was there a moment ago.
pub fn decide(services: &InboxServices, card: &Card, outcome: &Outcome, today: time::Date) -> Result<crate::deck::Decided, String> {
    let card = as_it_is_now(services, card)?;
    let outcome = after_the_running(services, outcome);
    let plan = process::plan(&card, &outcome, today).map_err(|why| match &why {
        ProcessError::Capture(refused) if already(refused) => ALREADY.to_string(),
        _ => why.to_string(),
    })?;
    services.run(&plan.writes).map_err(|failed| words_for(&failed))?;
    Ok(crate::deck::decided(&outcome, &plan, &card.capture, today))
}

/// The card with what the store has of its capture. One the store had and
/// has no more was deleted somewhere else.
fn as_it_is_now(services: &InboxServices, card: &Card) -> Result<Card, String> {
    use capture::Captures as _;
    match services.captures.get(card.capture.id.clone()) {
        Some(capture) => Ok(Card { capture, stored: true }),
        None if card.stored => Err(ALREADY.to_string()),
        None => Ok(card.clone()),
    }
}

/// `outcome`, with a clock it starts starting no earlier than the one it
/// takes over from: another device's clock may be ahead of this one's, and
/// the switch would be refused after the to-do was made.
fn after_the_running(services: &InboxServices, outcome: &Outcome) -> Outcome {
    use timer::Timers as _;
    let mut outcome = outcome.clone();
    if let Outcome::DoNow { at, .. } = &mut outcome
        && let Some(running) = services.timers.log().running()
    {
        *at = (*at).max(running.start);
    }
    outcome
}

/// Stop the clock of a to-do done now, and complete it or leave it open.
/// Only what is still to do is written: a clock stopped or switched on
/// another device meanwhile is left as it is, and so is a to-do finished
/// there, so the card can always be finished with.
pub fn follow(services: &InboxServices, how: &Follow) -> Result<(), String> {
    use timer::Timers as _;
    use todo::Todos as _;
    let (Follow::Pause { todo, .. } | Follow::Done { todo, .. }) = how;
    let clock = services
        .timers
        .log()
        .running()
        .filter(|entry| entry.on == For::Todo(todo.0.clone()));
    let is_open = services.todos.get(todo.clone()).is_some_and(|todo| todo.is_open());
    let writes: Vec<Write> = process::follow(how)
        .writes
        .into_iter()
        .filter_map(|write| still_needed(write, clock.as_ref(), is_open))
        .collect();
    services.run(&writes).map_err(|failed| words_for(&failed))
}

/// `write`, when there is still something for it to do: `clock` is the
/// to-do's own running entry, `is_open` whether the to-do is unfinished. A
/// clock never stops before it started, however far apart two devices'
/// clocks are.
fn still_needed(mut write: Write, clock: Option<&Entry>, is_open: bool) -> Option<Write> {
    match &mut write {
        Write::Timer {
            action: TimerAction::Stop { at, .. },
        } => *at = (*at).max(clock?.start),
        Write::Todo {
            action: TodoAction::Complete { .. },
        } if !is_open => return None,
        _ => {}
    }
    Some(write)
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

/// The writes that take back a decision on words that were never in the
/// inbox (process now): they are filed there, open, as they were typed, so
/// however the decision went nothing is lost.
pub fn file_open(capture: &Capture) -> Vec<Write> {
    vec![Write::Capture {
        action: CaptureAction::Put { capture: capture.clone() },
    }]
}

/// Close a card with nothing decided: an unstored capture is filed, open.
pub fn close_undecided(services: &InboxServices, card: &Card) -> Result<(), String> {
    services
        .run(&process::close_undecided(card).writes)
        .map_err(|failed| words_for(&failed))
}
