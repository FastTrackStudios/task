//! A clock the peer's loops are given, and the reminder clock.
//!
//! [`tick`] is what the reminder clock does each time it looks: read the
//! captures, the calendar about to start and the timer, ask `reminder::due`
//! what is due, and write each into the reminders. It is safe to run as often
//! as you like and on two peers at once: a reminder is raised once (its id is
//! made from what it is about) and one a person dismissed is not raised again.
//! Nothing is sent outside Task.

use std::time::{Duration as StdDuration, SystemTime, UNIX_EPOCH};

use capture::Captures;
use event::{Events, Window};
use reminder::{Inputs, ReminderAction, Reminders, Rules};
use time::{Date, DateTime, Duration, Instant, TimeOfDay, Zone, Zones};
use timer::Timers;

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

/// How long a dismissed reminder is kept before the clock forgets it.
const KEPT: Duration = Duration(30 * 86_400);

/// What a tick did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tick {
    /// Reminders written that weren't there.
    pub raised: usize,
    /// Dismissed reminders forgotten.
    pub pruned: usize,
    /// Writes a store refused, in words.
    pub refused: Vec<String>,
}

/// The services the clock reads and writes.
pub struct Watched<'a, C, E, T, R> {
    pub captures: &'a C,
    pub events: &'a E,
    pub timers: &'a T,
    pub reminders: &'a R,
}

/// Midnight of `day` in `zone`, the instant the day began.
fn start_of(day: Date, zone: &Zone, zones: &impl Zones) -> Option<Instant> {
    let midnight = DateTime::new(day, TimeOfDay::new(0, 0, 0)?);
    Some(zones.at_local(zone, midnight)?.instant)
}

/// Look at everything once, at `now`, for an owner in `zone`.
pub fn tick<C, E, T, R>(watched: &Watched<'_, C, E, T, R>, now: Instant, zone: &Zone, zones: &impl Zones, rules: &Rules) -> Tick
where
    C: Captures,
    E: Events,
    T: Timers,
    R: Reminders,
{
    let mut done = Tick::default();
    let Some(today) = zones.zoned(zone, now).map(|zoned| zoned.date()) else {
        done.refused.push(format!("the zone {zone} isn't one the database knows"));
        return done;
    };
    let today_start = start_of(today, zone, zones).unwrap_or(now);
    let (from, to) = reminder::window(now, rules);
    let upcoming = watched.events.range(Window::new(from, to, zone.clone()));
    let captures = watched.captures.list();
    let timers = watched.timers.log();
    let inputs = Inputs {
        now,
        today,
        today_start,
        captures: &captures,
        upcoming: &upcoming,
        timers: &timers,
    };
    for reminder in reminder::due(&inputs, rules) {
        if watched.reminders.get(reminder.id.clone()).is_some() {
            continue;
        }
        match watched.reminders.execute(ReminderAction::Raise { reminder }) {
            Ok(()) => done.raised += 1,
            Err(why) => done.refused.push(why.to_string()),
        }
    }
    let before = watched.reminders.list().len();
    match watched.reminders.execute(ReminderAction::Prune {
        before: now.plus(Duration(-KEPT.0)),
    }) {
        Ok(()) => done.pruned = before.saturating_sub(watched.reminders.list().len()),
        Err(why) => done.refused.push(why.to_string()),
    }
    done
}

/// Run `look` every `every`, for as long as the program runs. The first look
/// is at once, so a peer that was down catches up the moment it is up.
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
