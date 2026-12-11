//! What is due, as a pure function: the captures, the events about to start,
//! the timer, and the time go in; the reminders that should exist come out.
//! It does not look at what was raised before: raising is idempotent
//! (`ReminderAction::Raise`), so the clock may ask as often as it likes.

use alloc::{format, string::String, vec::Vec};

use capture::CaptureList;
use event::Shown;
use time::{Date, Duration, Instant, When};
use timer::TimerLog;

use crate::{About, Reminder, ReminderId};

/// How soon, and how long after, things are reminded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// An event is raised this long before it starts.
    pub event_lead: Duration,
    /// An event whose start is up to this long gone is still raised, for a
    /// peer that was down when it began. Older ones are not: a reminder for
    /// last week's meeting is noise.
    pub event_grace: Duration,
    /// A timer running this long is raised, and again at every multiple.
    pub timer_limit: Duration,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            event_lead: Duration::minutes(10),
            event_grace: Duration::minutes(15),
            timer_limit: Duration::hours(8),
        }
    }
}

/// What the clock looks at.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub now: Instant,
    /// The day it is for the owner, and when it began.
    pub today: Date,
    pub today_start: Instant,
    pub captures: &'a CaptureList,
    /// The calendar laid out over [`window`]; what is outside it is ignored.
    pub upcoming: &'a [Shown],
    pub timers: &'a TimerLog,
}

/// The stretch of the calendar [`due`] looks at: ask the events for this. It
/// ends a second after the last start that is due, because a range holds the
/// events that begin before its end.
pub fn window(now: Instant, rules: &Rules) -> (Instant, Instant) {
    (now.plus(Duration(-rules.event_grace.0)), now.plus(Duration(rules.event_lead.0 + 1)))
}

/// How much of a capture's words a reminder shows.
const WORDS: usize = 140;

fn first_line(words: &str) -> String {
    words.lines().next().unwrap_or_default().chars().take(WORDS).collect()
}

/// The reminders that should exist now.
pub fn due(inputs: &Inputs<'_>, rules: &Rules) -> Vec<Reminder> {
    let mut due = Vec::new();
    for capture in inputs.captures.iter() {
        let Some(day) = capture.resurface_on.filter(|day| *day <= inputs.today) else {
            continue;
        };
        if !capture.in_review_queue(inputs.today) {
            continue;
        }
        due.push(Reminder {
            id: ReminderId(format!("capture:{}:{day}", capture.id)),
            about: About::Capture {
                capture: capture.id.0.clone(),
            },
            title: first_line(&capture.words),
            due: inputs.today_start,
            raised: inputs.now,
            seen: None,
        });
    }

    let from = inputs.now.plus(Duration(-rules.event_grace.0));
    let to = inputs.now.plus(rules.event_lead);
    for shown in inputs.upcoming {
        let When::Timed { start, .. } = &shown.event.when else {
            continue;
        };
        let starts = start.instant;
        if shown.event.tombstone.is_some() || starts < from || starts > to {
            continue;
        }
        due.push(Reminder {
            id: ReminderId(format!("event:{}:{}", shown.id, starts.0)),
            about: About::Event {
                event: shown.id.0.clone(),
                starts,
            },
            title: shown.event.title.clone(),
            due: starts,
            raised: inputs.now,
            seen: None,
        });
    }

    if let Some(running) = inputs.timers.running()
        && rules.timer_limit.as_seconds() > 0
    {
        let times = running.length(inputs.now).as_seconds() / rules.timer_limit.as_seconds();
        if times >= 1 {
            let title = if running.description.trim().is_empty() {
                String::from("A timer is still running")
            } else {
                running.description.clone()
            };
            due.push(Reminder {
                id: ReminderId(format!("timer:{}:{times}", running.id.0)),
                about: About::Timer {
                    entry: running.id.0.clone(),
                },
                title,
                due: running.start.plus(Duration(rules.timer_limit.as_seconds() * times)),
                raised: inputs.now,
                seen: None,
            });
        }
    }
    due
}
