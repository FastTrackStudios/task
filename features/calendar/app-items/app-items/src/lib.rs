//! What other apps have scheduled, for Task's calendar to show.
//!
//! Season keeps its household's meals in its own document and says what it
//! has planned; Studio will say its services and rehearsals. Task shows
//! those next to its own events and **never edits them**: a tap opens the
//! item's [`AppItem::link`] in the app that owns it. Task links instead of
//! holding.
//!
//! An [`AppItem`] is written the way the other app writes it: a day, and
//! clock times on that day, with no zone. The calendar reads them on the
//! viewer's wall, the way an all-day event is the same day everywhere.
//!
//! [`AppItems`] is the service; an implementation reads one app's document
//! (`season-items`), and `app-items-fake` is the one tests use.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use event::Color;
use time::{Date, TimeOfDay};

/// When on its day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    AllDay,
    /// From `start` to `end` on the same day (`end` after `start`).
    Timed {
        start: TimeOfDay,
        end: TimeOfDay,
    },
}

impl Span {
    /// A timed span, if it does not run backwards or stand still.
    pub fn timed(start: TimeOfDay, end: TimeOfDay) -> Option<Span> {
        (start < end).then_some(Span::Timed { start, end })
    }

    /// Where it sorts within its day: all-day first, then by start.
    pub fn sort_key(&self) -> Option<TimeOfDay> {
        match self {
            Span::AllDay => None,
            Span::Timed { start, .. } => Some(*start),
        }
    }
}

/// One thing another app has scheduled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppItem {
    /// Stable: the same thing has the same id on every device and every
    /// read, so the calendar can key on it.
    pub id: String,
    /// Which app: `season`, `studio`.
    pub app: String,
    pub title: String,
    pub date: Date,
    pub span: Span,
    pub color: Color,
    /// Opens it in its app: `season://plan/2026-12-11/dinner`.
    pub link: String,
}

/// The order a day's items are read in: by date, all-day first, then by
/// start, then by id.
pub fn in_order(items: &mut [AppItem]) {
    items.sort_by(|a, b| (a.date, a.span.sort_key(), &a.id).cmp(&(b.date, b.span.sort_key(), &b.id)));
}

/// What another app has scheduled. Every answer is as of now.
#[architect::service(fake)]
pub trait AppItems {
    /// The items with a day from `first` to `last`, both included, in
    /// [`in_order`]. Empty when the app has nothing, or has not arrived yet.
    #[traced(skip)]
    fn between(&self, first: Date, last: Date) -> Vec<AppItem>;

    /// Told once now, then each time the app's schedule may have changed
    /// (here or on another device). Read [`between`](AppItems::between)
    /// again when it fires.
    fn changes(&self) -> architect::Subscription<()>;
}

#[cfg(test)]
mod tests;
