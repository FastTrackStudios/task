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
//!
//! **A zone called `local`.** Before the app knew the name of its device's
//! zone it stamped every time with `local`. What that means is for the
//! [`Zones`] to say (they answer with the zone's real name), and it is asked
//! here, where every event is read and written, so nobody else ever sees
//! `local`: the calendar on screen, the phone over CalDAV and the reminder
//! clock all get `America/New_York`. Nothing is rewritten for being read;
//! the real name is stored the next time the event's time is. A series that
//! app moved as a whole may say winter's offset on a start in summer: its hour
//! on the wall is what counts then (`keep_the_hour`).

use std::sync::{Arc, Mutex, PoisonError};

use architect::Subscription;
use document_items::{Document, Feed, Items};
use event::{Calendar, Event, EventAction, EventError, EventId, Events, Shown, Window};
use time::{FixedZones, Instant, Offset, When, Zone, Zoned, Zones};

/// The document's name within its org.
pub const NAME: &str = "task:event";

const ROOT: &str = "events";

/// The fields that are sets.
const SETS: &[&str] = &["except"];

/// A series' rule counts from its start: the two are written as one.
const TOGETHER: &[&str] = &["recurrence", "when"];

/// 2026-12-11T00:00:00Z: the day the app that stamped `local` came out. The
/// offset a person's own zone had then is the one it wrote that winter,
/// whatever the date it wrote it on.
const LOCAL_SINCE: Instant = Instant(1_796_947_200);

/// The events, kept in one Loro document. `Z` says what a wall-clock time
/// means on a given day; with none given, only UTC and fixed offsets.
pub struct EventDocument<Z = FixedZones> {
    items: Items,
    feed: Feed,
    writing: Mutex<()>,
    zones: Arc<Z>,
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
            zones: Arc::new(zones),
        }
    }
}

/// The calendar as stored, each time in the zone it means.
fn read(items: &Items, zones: &impl Zones) -> Calendar {
    in_named_zones(items.read::<Event>(), zones)
}

fn in_named_zones(events: impl IntoIterator<Item = Event>, zones: &impl Zones) -> Calendar {
    Calendar::from_events(events.into_iter().map(|mut event| {
        let repeats = event.is_recurring();
        if let When::Timed { start, end } = &mut event.when {
            if repeats {
                keep_the_hour(start, end, zones);
            }
            name_zone(start, zones);
            name_zone(end, zones);
        }
        event
    }))
}

/// Read a series an older app moved as a whole by its hour on the wall. That
/// app had no rules for `local`, so on the first meeting it wrote the offset
/// of the day the series was moved: winter's, on a start in October. The hour
/// is what the person chose and saw, so the hour stays and the first meeting
/// is when their own zone has it.
///
/// Only the offset their zone had when that app came out ([`LOCAL_SINCE`]) is
/// taken for theirs. One it has in another season is as likely a neighbour's:
/// a choir in Berlin, shared with somebody in London, must not move an hour.
fn keep_the_hour(start: &mut Zoned, end: &mut Zoned, zones: &impl Zones) {
    let Some(known) = zones.zoned(&start.zone, start.instant) else {
        return;
    };
    let theirs = known.zone != start.zone && zones.offset_at(&known.zone, LOCAL_SINCE) == Some(start.offset);
    if !theirs || known.offset == start.offset {
        return;
    }
    let Some(first) = zones.at_local(&known.zone, start.local()) else {
        return;
    };
    let ends = first.instant.plus(start.instant.until(end.instant));
    *end = zones
        .zoned(&end.zone, ends)
        .unwrap_or_else(|| Zoned::new(ends, end.zone.clone(), end.offset));
    *start = first;
}

/// Give `at` the real name of its zone, when `zones` say its zone stands for
/// another. The instant and the time on the wall stay as they are: when the
/// person's zone reads that instant differently, the event was written
/// somewhere else, and its own offset is all that is known of that place.
fn name_zone(at: &mut Zoned, zones: &impl Zones) {
    let Some(known) = zones.zoned(&at.zone, at.instant) else { return };
    if known.zone == at.zone {
        return;
    }
    at.zone = if known.offset == at.offset { known.zone } else { always(at.offset) };
}

/// The zone that is `offset` from UTC all year. By its name in the zone
/// database where it has one (`Etc/GMT+5` is five hours *behind*): a file for
/// a phone can say that name, so a series stays on its own weekdays there.
fn always(offset: Offset) -> Zone {
    let hours = offset.0 / 3600;
    if offset.0 % 3600 == 0 && (-12..=14).contains(&hours) {
        Zone::new(format!("Etc/GMT{:+}", -hours))
    } else {
        Zone::fixed(offset)
    }
}

impl<Z: Zones + Send + Sync + 'static> Events for EventDocument<Z> {
    fn execute(&self, action: EventAction) -> Result<(), EventError> {
        // One writer at a time: the calendar read is the calendar written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = read(&self.items, &*self.zones);
        let after = before.apply(&*self.zones, &action)?;
        // What an older app or a phone sends may still say `local`.
        let after = in_named_zones(after.iter().cloned(), &*self.zones);
        // A meeting changed on its own for the first time begins as its series
        // has it, the same on every device, so one device's new time and
        // another's new name both stay.
        let begun: Vec<Event> = after
            .iter()
            .filter(|event| before.get(&event.id).is_none())
            .filter_map(|event| {
                let of = event.of.as_ref()?;
                let series = after.get(&of.series).or_else(|| before.get(&of.series))?;
                let shown = Calendar::from_events([series.clone()]).meeting(&*self.zones, &of.series, of.occurrence)?;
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
        read(&self.items, &*self.zones).get(&id).cloned()
    }

    fn calendar(&self) -> Calendar {
        read(&self.items, &*self.zones)
    }

    fn range(&self, window: Window) -> Vec<Shown> {
        read(&self.items, &*self.zones).range(&*self.zones, &window, &[])
    }

    fn changes(&self) -> Subscription<Calendar> {
        let (items, zones) = (self.items.clone(), self.zones.clone());
        self.feed.stream(move || read(&items, &*zones))
    }
}

#[cfg(test)]
mod tests;
