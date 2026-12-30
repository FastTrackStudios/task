//! The calendar's events as a Loro document, carried by Drive (or kept in
//! memory).
//!
//! **Layout.** One document per org for every stored event, `<org>/task:event`
//! (`NAME`). Its root map `events` holds one mergeable map per event, under
//! the event's id, with a field for each of its fields. A series is one event
//! with a `recurrence`; **one meeting moved or changed is an event of its own**
//! (`of` names the series and the date it replaces), so two devices editing
//! two different meetings of one series write two different maps and both
//! stay. `except`, the dates left out of a series, is a **set**, so two
//! devices skipping different dates keep both. A field with structure of its
//! own (`when`, `outside`, a link) is one value, edited as a unit; the
//! outside calendar's identity (account, `href`, `etag`, `UID`) travels with
//! the event so the always-on peer, which alone talks to an outside server,
//! can pick it up. Why one document for all events and not one per month:
//! a series reaches across months, an override must live beside its series,
//! and the calendar's range is laid out from the whole list.
//!
//! **Writing.** [`Events::execute`] reads the calendar, asks
//! [`Calendar::apply`] what it becomes, and writes the difference. An edit of
//! "this and following" splits a series: the old series gets an end and the
//! new one is a new map, in one commit.
//!
//! **Two devices.** Different fields of one event: both kept. The same field:
//! the later write wins, the same on both. A series' rule and its start are
//! one field when the rule changes: a start one device moved means nothing
//! under a rule another gave. A line appended to an event's
//! history on two devices at once keeps one of the two lists (the history is
//! one value); only the always-on peer writes it.
//!
//! [`Events::range`] is laid out from the document as it is now, in the
//! [`Zones`] the document is built with.

use std::sync::{Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use event::{Calendar, Event, EventAction, EventError, EventId, Events, Shown, Window};
use time::{FixedZones, Zones};

/// The document's name within its org.
pub const NAME: &str = "task:event";

const ROOT: &str = "events";

/// The fields that are sets.
const SETS: &[&str] = &["except"];

/// A series' rule counts from its start: the two are written as one.
const TOGETHER: &[&str] = &["recurrence", "when"];

/// The events, kept in one Loro document. `Z` says what a wall-clock time
/// means on a given day; with none given, only UTC and fixed offsets.
pub struct EventDocument<Z = FixedZones> {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
    zones: Z,
}

impl EventDocument<FixedZones> {
    /// The events in `document`, in UTC and fixed-offset zones.
    pub fn new(document: Document) -> EventDocument<FixedZones> {
        EventDocument::with_zones(document, FixedZones)
    }
}

impl<Z: Zones> EventDocument<Z> {
    /// The events in `document`, with `zones` to say what the clock means.
    pub fn with_zones(document: Document, zones: Z) -> EventDocument<Z> {
        let items = Items::new(document, ROOT, SETS).with_texts(&["notes"]).with_together(TOGETHER);
        EventDocument {
            feed: items.feed(),
            items,
            writing: Mutex::new(()),
            zones,
        }
    }
}

fn read(items: &Items) -> Calendar {
    Calendar::from_events(items.read::<Event>())
}

impl<Z: Zones + Send + Sync + 'static> Events for EventDocument<Z> {
    fn execute(&self, action: EventAction) -> Result<(), EventError> {
        // One writer at a time: the calendar read is the calendar written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = read(&self.items);
        let after = before.apply(&self.zones, &action)?;
        // A meeting changed on its own for the first time begins as its series
        // has it, the same on every device, so one device's new time and
        // another's new name both stay.
        let begun: Vec<Event> = after
            .iter()
            .filter(|event| before.get(&event.id).is_none())
            .filter_map(|event| {
                let of = event.of.as_ref()?;
                let series = after.get(&of.series).or_else(|| before.get(&of.series))?;
                let shown = Calendar::from_events([series.clone()]).meeting(&self.zones, &of.series, of.occurrence)?;
                let meeting = Event {
                    id: event.id.clone(),
                    ..shown
                };
                self.items.begin(&event.id.0, &meeting).then_some(meeting)
            })
            .collect();
        self.items
            .write(before.iter().chain(&begun), after.iter(), |event| event.id.0.clone());
        Ok(())
    }

    fn get(&self, id: EventId) -> Option<Event> {
        read(&self.items).get(&id).cloned()
    }

    fn calendar(&self) -> Calendar {
        read(&self.items)
    }

    fn range(&self, window: Window) -> Vec<Shown> {
        read(&self.items).range(&self.zones, &window, &[])
    }

    fn changes(&self) -> Subscription<Calendar> {
        let items = self.items.clone();
        self.feed.stream(move || read(&items))
    }
}

#[cfg(test)]
mod tests;
