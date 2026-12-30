//! A clock the peer's loops are given, and the reminder clock.
//!
//! [`tick`] is what the reminder clock does each time it looks: read the
//! captures, the to-dos, the calendar about to start and the timer, ask
//! `reminder::upkeep` what has to change in the reminders, and do it. What is
//! due is raised; what is done, or long past, is taken back. It is safe to
//! run as often as you like and on two peers at once: a reminder is raised
//! once (its id is made from what it is about) and one a person dismissed is
//! not raised again. Nothing is sent outside Task.
//!
//! The first look waits for Drive ([`ready`]): a peer that was down knows only
//! what was so when it stopped.

use std::time::{Duration as StdDuration, SystemTime, UNIX_EPOCH};

use capture::Captures;
use event::{Events, Window};
use reminder::{Inputs, ReminderAction, Reminders, Rules};
use time::{Instant, Zone, Zones};
use timer::Timers;
use todo::Todos;

/// What time it is. The peer's loops take one, so a test says.
pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The computer's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        Instant(i64::try_from(seconds).unwrap_or(i64::MAX))
    }
}

/// What a tick did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tick {
    /// Reminders written that weren't there.
    pub raised: usize,
    /// Reminders nobody had seen, taken back: their capture was processed or
    /// put off, their timer stopped, or their meeting is long past.
    pub withdrawn: usize,
    /// Dismissed reminders forgotten.
    pub pruned: usize,
    /// Writes a store refused, in words.
    pub refused: Vec<String>,
}

/// The services the clock reads and writes.
pub struct Watched<'a, C, D, E, T, R> {
    pub captures: &'a C,
    pub todos: &'a D,
    pub events: &'a E,
    pub timers: &'a T,
    pub reminders: &'a R,
}

/// Look at everything once, at `now`, for an owner in `zone`.
pub fn tick<C, D, E, T, R>(watched: &Watched<'_, C, D, E, T, R>, now: Instant, zone: &Zone, zones: &impl Zones, rules: &Rules) -> Tick
where
    C: Captures,
    D: Todos,
    E: Events,
    T: Timers,
    R: Reminders,
{
    let mut done = Tick::default();
    let Some((today, today_start)) = reminder::day_of(now, zone, zones) else {
        done.refused.push(format!("the zone {zone} isn't one the database knows"));
        return done;
    };
    let written = watched.reminders.list();
    let (from, to) = reminder::window(now, rules, &written);
    let upcoming = watched.events.range(Window::new(from, to, zone.clone()));
    let captures = watched.captures.list();
    let todos = watched.todos.list();
    let timers = watched.timers.log();
    let inputs = Inputs {
        now,
        today,
        today_start,
        captures: &captures,
        todos: &todos,
        upcoming: &upcoming,
        timers: &timers,
    };
    for action in reminder::upkeep(&written, &inputs, rules) {
        carry_out(watched.reminders, action, &mut done);
    }
    done
}

/// Do one of the clock's actions, and count what came of it.
fn carry_out(reminders: &impl Reminders, action: ReminderAction, done: &mut Tick) {
    let before = matches!(action, ReminderAction::Prune { .. }).then(|| reminders.list().len());
    if let Err(why) = reminders.execute(action.clone()) {
        done.refused.push(why.to_string());
        return;
    }
    match action {
        ReminderAction::Raise { .. } => done.raised += 1,
        ReminderAction::Withdraw { .. } => done.withdrawn += 1,
        ReminderAction::Prune { .. } => done.pruned += before.unwrap_or(0).saturating_sub(reminders.list().len()),
        // A person's, never the clock's.
        ReminderAction::Dismiss { .. } | ReminderAction::DismissShown { .. } => {}
    }
}

/// Resolves once `is_ready` says so, asking every `every`: what a loop waits
/// for before its first look (Drive's node having answered for every
/// document), however long that takes.
pub async fn ready(every: StdDuration, is_ready: impl Fn() -> bool + Send) {
    while !is_ready() {
        tokio::time::sleep(every).await;
    }
}

/// Run `look` every `every`, for as long as the program runs. The first look
/// is at once: [`ready`] comes before it when it has to wait.
pub async fn every(every: StdDuration, mut look: impl FnMut() + Send) {
    let mut interval = tokio::time::interval(every);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        look();
    }
}

/// A clock a test sets.
#[cfg(test)]
pub struct ManualClock(pub std::sync::atomic::AtomicI64);

#[cfg(test)]
impl ManualClock {
    pub fn at(seconds: i64) -> ManualClock {
        ManualClock(std::sync::atomic::AtomicI64::new(seconds))
    }

    pub fn set(&self, seconds: i64) {
        self.0.store(seconds, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Clock for ManualClock {
    fn now(&self) -> Instant {
        Instant(self.0.load(std::sync::atomic::Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests;
