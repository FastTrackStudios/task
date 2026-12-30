//! A reminder as the line a person reads.

use alloc::{
    format,
    string::{String, ToString},
};

use time::Instant;

use crate::{About, Reminder, due::UNNAMED_TIMER};

impl Reminder {
    /// The line to show at `now`: "Band practice starts in 10 minutes".
    pub fn words(&self, now: Instant) -> String {
        let title = self.title.trim();
        match &self.about {
            About::Capture { .. } => format!("Back in the inbox: {title}"),
            About::Event { starts, .. } => format!("{} {}", named(title, "An event"), start_words(*starts, now)),
            About::Todo { starts, .. } => format!("{} {}", named(title, "A to-do"), start_words(*starts, now)),
            About::Timer { .. } if title.is_empty() || title == UNNAMED_TIMER => UNNAMED_TIMER.to_string(),
            About::Timer { .. } => format!("{title} is still running"),
        }
    }
}

fn named<'a>(title: &'a str, otherwise: &'a str) -> &'a str {
    if title.is_empty() { otherwise } else { title }
}

/// "starts in 10 minutes", "starts now", "started 3 minutes ago". What is
/// left is rounded up, so it says 1 minute until the moment itself.
fn start_words(starts: Instant, now: Instant) -> String {
    let left = now.until(starts).as_seconds();
    match left {
        1.. => format!("starts in {}", length_words((left + 59) / 60)),
        -59..=0 => "starts now".to_string(),
        _ => format!("started {} ago", length_words(-left / 60)),
    }
}

/// "1 minute", "45 minutes"; from two hours on, "3 hours", "2 hours 30 minutes".
fn length_words(minutes: i64) -> String {
    match minutes {
        1 => "1 minute".to_string(),
        ..120 => format!("{minutes} minutes"),
        _ if minutes % 60 == 0 => format!("{} hours", minutes / 60),
        _ => format!("{} hours {}", minutes / 60, length_words(minutes % 60)),
    }
}
