//! Season's schedule, for Task's calendar.
//!
//! Season keeps its household in the Loro document `<org>/season:home`,
//! synced through Drive like Task's own. `season-schedule` (Season's small
//! API crate) says what that document has scheduled: a meal per planned
//! slot, the cooking before it, the Sunday prep and the Saturday shop. This
//! crate opens the same document through the same source, **read-only**
//! (nothing here ever commits to it), and turns each of those into an
//! [`AppItem`] with the `season://...` link that opens it in Season.
//!
//! It is Season's rules that decide what is scheduled and when; this crate
//! only changes the vocabulary (Season's `time` crate's dates into Task's)
//! and the colour each kind is drawn in.

use std::sync::Arc;

use app_items::{AppItem, AppItems, Span, in_order};
use calendar_time::{Date as SeasonDate, Month, Time as SeasonTime};
use document_items::Document;
use event::Color;
use season_schedule::{Item, Kind, When};
use time::{Date, TimeOfDay};
use tokio::sync::watch;
use tokio_stream::{StreamExt, wrappers::WatchStream};

/// The name of Season's household document in an org (`<org>/season:home`).
pub const NAME: &str = "season:home";

/// The app the items say they are from.
pub const APP: &str = "season";

/// Season's schedule, read from its household document.
pub struct Season {
    document: Document,
    /// Counts the document's changes: how `changes` hears them.
    ticks: Arc<watch::Sender<u64>>,
    /// Dropping it stops the counting.
    _subscription: loro::Subscription,
}

impl Season {
    /// Read the household in `document` (`NAME` in the org's documents).
    /// Never writes to it.
    pub fn new(document: Document) -> Season {
        let ticks = Arc::new(watch::Sender::new(0));
        let counting = ticks.clone();
        let subscription = season_schedule::subscribe(&document.doc, move || {
            counting.send_modify(|count| *count += 1);
        });
        Season {
            document,
            ticks,
            _subscription: subscription,
        }
    }
}

impl AppItems for Season {
    fn between(&self, first: Date, last: Date) -> Vec<AppItem> {
        let (Some(first), Some(last)) = (season_day(first), season_day(last)) else {
            return Vec::new();
        };
        if last < first {
            return Vec::new();
        }
        let mut items: Vec<AppItem> = season_schedule::scheduled(&self.document.doc, first..=last)
            .iter()
            .filter_map(app_item)
            .collect();
        in_order(&mut items);
        items
    }

    fn changes(&self) -> architect::Subscription<()> {
        Box::pin(WatchStream::new(self.ticks.subscribe()).map(|_| ()))
    }
}

/// What Season scheduled, as the calendar's item. `None` for a thing whose
/// day or times Task's dates cannot hold.
pub fn app_item(item: &Item) -> Option<AppItem> {
    let span = match item.when {
        When::AllDay => Span::AllDay,
        When::Timed { start, end } => Span::timed(clock(start)?, clock(end)?)?,
    };
    Some(AppItem {
        id: item.id.clone(),
        app: APP.to_string(),
        title: item.title.clone(),
        date: task_day(item.date)?,
        span,
        color: color(item.kind),
        link: item.deep_link.clone(),
    })
}

/// The colour a kind of thing is drawn in.
fn color(kind: Kind) -> Color {
    match kind {
        Kind::Meal => Color::Success,
        Kind::Cook => Color::Warning,
        Kind::Prep => Color::Primary,
        Kind::Shop => Color::Neutral,
    }
}

fn clock(time: SeasonTime) -> Option<TimeOfDay> {
    TimeOfDay::new(time.hour(), time.minute(), time.second())
}

fn task_day(date: SeasonDate) -> Option<Date> {
    Date::new(date.year(), u8::from(date.month()), date.day())
}

fn season_day(date: Date) -> Option<SeasonDate> {
    SeasonDate::from_calendar_date(date.year(), Month::try_from(date.month()).ok()?, date.day()).ok()
}

#[cfg(test)]
mod tests;
