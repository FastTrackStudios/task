//! What the page script says a pointer did, and the script itself.
//!
//! On the phone every event is a trip from the web view to Rust and back, so
//! nothing here hears a pointer move. `drag.js` owns the pointer from press
//! to release and sends one message, a [`Gesture`]; [`read`] checks it, and
//! [`crate::plan`] says what it means.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use serde::Deserialize;
use time::Date;

use crate::plan::{DAY, SNAP};

/// The id of the element the script listens on: the whole calendar.
pub const SURFACE: &str = "calendar-surface";

/// What was done on the page. Minutes are counted from the midnight `day`
/// starts with, so a block that began the evening before starts below zero
/// and one that runs past midnight ends above 1440.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Gesture {
    /// A block was carried somewhere else.
    Move { id: String, day: Date, start: i64, end: i64 },
    /// The top edge of a block was pulled.
    Start { id: String, day: Date, start: i64, end: i64 },
    /// The bottom edge of a block was pulled.
    End { id: String, day: Date, start: i64, end: i64 },
    /// Empty time was clicked, swept or held.
    New { day: Date, start: i64, end: i64 },
    /// A to-do was carried from the tray onto the grid.
    Todo { id: String, day: Date, start: i64, end: i64 },
    /// A bar was picked up on `from` and let go on `day`.
    Day { id: String, from: Date, day: Date },
    /// A swipe: `by` pages on, or that many weeks when it was on the strip
    /// of days.
    Page {
        by: i64,
        #[serde(default)]
        week: bool,
    },
    /// One of the calendar's keys.
    Key { key: String },
}

/// Read a message of `drag.js`. None for what it never sends: words that are
/// not its own, a stretch of no length, or one that is not in the day at all.
pub fn read(message: &str) -> Option<Gesture> {
    let gesture = serde_json::from_str::<Gesture>(message).ok()?;
    let holds = match &gesture {
        // An event may take no time at all, and is carried like another.
        Gesture::Move { start, end, .. } => start <= end && *start < DAY && *end >= 0,
        Gesture::Start { start, .. } => (0..DAY).contains(start),
        Gesture::End { end, .. } => (1..=DAY).contains(end),
        Gesture::New { start, end, .. } => *start >= 0 && *end <= DAY && end - start >= SNAP,
        Gesture::Todo { start, end, .. } => (0..DAY).contains(start) && start < end,
        Gesture::Day { .. } => true,
        Gesture::Page { by, .. } => by.abs() == 1,
        Gesture::Key { .. } => true,
    };
    holds.then_some(gesture)
}

/// Run the page script for as long as the calendar is up, and hand each
/// gesture to `on_gesture`.
pub fn use_gestures(on_gesture: Callback<Gesture>) {
    let script = use_hook(|| Rc::new(Cell::new(None::<document::Eval>)));
    let running = script.clone();
    use_effect(move || {
        let mut eval = document::eval(include_str!("drag.js"));
        running.set(Some(eval));
        spawn(async move {
            // It ends when the script does, or where there is no page.
            while let Ok(message) = eval.recv::<String>().await {
                if let Some(gesture) = read(&message) {
                    on_gesture.call(gesture);
                }
            }
        });
    });
    use_drop(move || {
        if let Some(eval) = script.get() {
            let _ = eval.send("stop");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    #[test]
    fn a_message_of_the_script_is_read() {
        assert_eq!(
            read(r#"{"what":"move","id":"standup@2026-12-11","day":"2026-12-12","start":-60,"end":30}"#),
            Some(Gesture::Move {
                id: "standup@2026-12-11".into(),
                day: day("2026-12-12"),
                start: -60,
                end: 30
            })
        );
        assert_eq!(
            read(r#"{"what":"end","id":"a","day":"2026-12-11","start":1380,"end":1440}"#),
            Some(Gesture::End {
                id: "a".into(),
                day: day("2026-12-11"),
                start: 1380,
                end: 1440
            }),
            "an end at midnight is the end of that day"
        );
        assert!(
            read(r#"{"what":"move","id":"a","day":"2026-12-11","start":600,"end":600}"#).is_some(),
            "one that takes no time can be carried too"
        );
        assert_eq!(read(r#"{"what":"page","by":-1}"#), Some(Gesture::Page { by: -1, week: false }));
        assert_eq!(read(r#"{"what":"key","key":"n"}"#), Some(Gesture::Key { key: "n".into() }));
        assert_eq!(
            read(r#"{"what":"day","id":"trip","from":"2026-12-11","day":"2026-12-14"}"#),
            Some(Gesture::Day {
                id: "trip".into(),
                from: day("2026-12-11"),
                day: day("2026-12-14")
            })
        );
    }

    #[test]
    fn what_the_script_never_says_is_not_acted_on() {
        for message in [
            "",
            "{}",
            r#"{"what":"delete","id":"a"}"#,
            r#"{"what":"new","day":"2026-12-11","start":600,"end":600}"#,
            r#"{"what":"new","day":"2026-12-11","start":-30,"end":60}"#,
            r#"{"what":"new","day":"2026-02-31","start":600,"end":660}"#,
            r#"{"what":"move","id":"a","day":"2026-12-11","start":1500,"end":1560}"#,
            r#"{"what":"start","id":"a","day":"2026-12-11","start":null,"end":60}"#,
            r#"{"what":"page","by":40}"#,
        ] {
            assert_eq!(read(message), None, "{message}");
        }
    }
}
