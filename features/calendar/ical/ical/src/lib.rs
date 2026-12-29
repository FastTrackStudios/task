//! Events to and from iCalendar (RFC 5545): what CalDAV carries.
//!
//! - [`parse`] reads a calendar file into [`Resource`]s, one per `UID`: the
//!   series as an [`Event`], and each meeting of it that was changed as an
//!   event of its own (`RECURRENCE-ID`, an [`Event::of`]), `EXDATE`s as
//!   [`Event::except`], a cancelled meeting as an exception. All-day
//!   `VALUE=DATE` events are [`time::When::AllDay`]; `TZID`s are real zones.
//! - [`render`] writes the events of one `UID` as a calendar file, with a
//!   `VTIMEZONE` for each zone used.
//! - **The rule is kept raw** ([`event::Recurrence`]) and goes back out as it
//!   came, one Task can't expand (`FREQ=HOURLY`) too. Only the end of a series
//!   with a time is rewritten when it is a bare date: other calendars read
//!   that as midnight and drop the last meeting.
//! - **Extra dates** (`RDATE`) are meetings of their own, saying what the
//!   series says until somebody changes one.
//! - **What was cancelled is hidden** ([`event::Event::tombstone`]), a whole
//!   series with its meetings; [`is_cancelled`] tells it from what was removed.
//! - **Meetings of a series that isn't in the file** (invitations to some of
//!   somebody else's) are events of their own, each with its own id, that keep
//!   their `RECURRENCE-ID` for the way back.
//! - **Nothing the event doesn't model is lost.** `ORGANIZER`, `ATTENDEE`,
//!   `TRANSP`, `SEQUENCE`, `X-…`, `RDATE` and a nested `VALARM` stay in
//!   [`event::Outside::extra`] as written, so a round trip never drops them.
//!   A property is `("ATTENDEE;CN=\"Doe, J\";PARTSTAT=ACCEPTED",
//!   "mailto:j@x.org")`: its name with its parameters, and its value; a
//!   nested component is `("BEGIN:VALARM", "TRIGGER:-PT15M\nACTION:DISPLAY")`.
//!   `DTSTAMP` is not kept: it is written fresh each time (`stamp`). A meeting
//!   changed in Task has none of its own, and goes out with its series'
//!   guests, organizer and alarms.
//!
//! **Why the `icalendar` crate's parser, and only that.** Reading content
//! lines (unfolding, parameters with quoted values, nested components) is
//! the part everyone gets subtly wrong, and `icalendar` (hoodie, 0.17, MIT /
//! Apache, many releases, on crates.io since 2016) does it well. Its typed
//! builder and its date handling want chrono and would round a calendar
//! through types that drop what Task doesn't know, so what a property
//! *means* is this crate's, in Task's own `time` types. One quirk is worked
//! around and pinned by a test: its parser unescapes the values it takes for
//! TEXT, so a value kept for the way back is escaped again
//! ([`lines::raw_value`]).
//!
//! What a `TZID` means comes from the [`Zones`] it is given (the device's tz
//! database), under the zone's own name whatever the file calls it: an Outlook
//! `Eastern Standard Time` is `America/New_York`, in July too. A zone only the
//! file knows is read by its `VTIMEZONE`, which stays with the event; one
//! nobody knows reads in the `floating` zone. Today is never read from a
//! clock: the caller passes the `DTSTAMP`.

use event::Event;
use time::{Instant, Zone, Zones};

mod added;
mod lines;
mod read;
mod write;
mod zones;

pub use read::UNTITLED;

/// How to read a calendar file.
pub struct Reading<'a, Z> {
    /// What a `TZID` means (the tz database), tried before the file's own.
    pub zones: &'a Z,
    /// The zone of a time with no zone (a "floating" time): the calendar's own.
    pub floating: Zone,
}

/// Where a file came from: written into each event's
/// [`event::Outside`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub integration: String,
    pub calendar: String,
    pub href: String,
    pub etag: Option<String>,
}

/// How to write one.
pub struct Writing<'a, Z> {
    pub zones: &'a Z,
    /// The `DTSTAMP`.
    pub stamp: Instant,
}

/// One `UID` of a calendar file: the series (or the one-off) first, then
/// each of its changed meetings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub uid: String,
    pub events: Vec<Event>,
}

/// Why a file couldn't be read, or some events couldn't be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IcalError {
    #[error("not an iCalendar file: {0}")]
    Syntax(String),
    #[error("an event ({uid:?}) has no {what}")]
    Missing { uid: String, what: &'static str },
    #[error("{property} can't be read: {value:?}")]
    Bad { property: String, value: String },
    #[error("{uid} has two events that aren't meetings of a series")]
    TwoSeries { uid: String },
    #[error("nothing to write")]
    NothingToWrite,
    #[error("{first} and {second} are different calendar objects: write them separately")]
    MoreThanOneUid { first: String, second: String },
    #[error("{id} is a meeting of {series}, which isn't among the events")]
    SeriesMissing { id: String, series: String },
}

/// Read a calendar file: each `UID` in it as a [`Resource`], in the order
/// they first appear. Components that aren't events (`VTODO`, `VJOURNAL`)
/// are left out.
///
/// # Errors
///
/// [`IcalError`] when the text isn't a calendar, or an event can't be read.
pub fn parse<Z: Zones>(text: &str, reading: &Reading<'_, Z>, origin: &Origin) -> Result<Vec<Resource>, IcalError> {
    read::parse(text, reading, origin)
}

/// Write the events of one `UID` (a series with its changed meetings, or a
/// one-off) as a calendar file, CRLF lines folded at 75 octets.
///
/// # Errors
///
/// [`IcalError`] when there are none, they aren't of one `UID`, or a changed
/// meeting's series isn't among them.
pub fn render<Z: Zones>(events: &[Event], writing: &Writing<'_, Z>) -> Result<String, IcalError> {
    write::render(events, writing)
}

/// Whether an event was cancelled where it came from (`STATUS:CANCELLED`):
/// [`parse`] hides such an event, and a server that keeps it for the device
/// that wrote it can still tell it from one that is gone.
pub fn is_cancelled(event: &Event) -> bool {
    event
        .outside
        .iter()
        .flat_map(|outside| &outside.extra)
        .any(|(name, value)| lines::is_property(name, "STATUS") && value.trim().eq_ignore_ascii_case("CANCELLED"))
}

/// `20261211T170000Z` as an instant: how CalDAV writes a `time-range`.
pub fn parse_utc(text: &str) -> Option<Instant> {
    let text = text.trim();
    text.ends_with(['Z', 'z'])
        .then(|| read::basic_date_time(text))
        .flatten()
        .map(|wall| Instant(wall.wall_seconds()))
}

/// An instant as `20261211T170000Z`.
pub fn format_utc(at: Instant) -> String {
    write::basic_utc(at)
}

#[cfg(test)]
mod tests;
