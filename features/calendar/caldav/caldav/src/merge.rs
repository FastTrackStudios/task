//! One event on two sides: which parts of it changed here and which on the
//! server since the two were the same, and what they come to together.
//!
//! What is kept of the last time they matched is a [`Marks`] for each event:
//! a short hash of each part, not the words. It is enough to say which side
//! changed a part, and small enough to keep for every event of a calendar.

use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::{Debug, Write};

use event::{Event, Recurrence};
use time::{Date, When};

use crate::sync::Fnv;

/// The mark of the series (or the one-off) itself among its resource's parts.
pub(crate) const SERIES: &str = "series";

/// The `RECURRENCE-ID` of a meeting whose series isn't in its file (an
/// invitation to one meeting of someone's series), as it was written.
pub(crate) fn detached(event: &Event) -> Option<&str> {
    if event.of.is_some() {
        return None;
    }
    let outside = event.outside.as_ref()?;
    let (_, value) = outside.extra.iter().find(|(name, _)| property(name) == "RECURRENCE-ID")?;
    Some(value.as_str())
}

/// `ATTENDEE` of `ATTENDEE;CN=…`, in capitals.
pub(crate) fn property(name: &str) -> String {
    name.split(';').next().unwrap_or_default().to_ascii_uppercase()
}

/// Which event of its resource an event is: the series, the meeting of a
/// date, or a meeting whose series is elsewhere. The same on both sides.
pub(crate) fn part_of(event: &Event) -> String {
    match (&event.of, detached(event)) {
        (Some(of), _) => of.occurrence.to_string(),
        (None, Some(id)) => format!("RECURRENCE-ID:{id}"),
        (None, None) => SERIES.to_string(),
    }
}

/// What each part of an event said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Marks {
    title: u32,
    when: u32,
    place: u32,
    notes: u32,
    repeat: u32,
    /// The dates themselves: two sides leaving out different dates agree.
    except: BTreeSet<Date>,
}

impl Marks {
    pub(crate) fn of(event: &Event) -> Marks {
        Marks {
            title: mark(&event.title.trim()),
            when: when_mark(event),
            place: mark(&event.place),
            notes: mark(&event.notes),
            repeat: mark(&event.recurrence.as_ref().map(Recurrence::raw)),
            except: event.except.clone(),
        }
    }

    /// As it is kept in a record.
    pub(crate) fn written(&self) -> String {
        let mut out = format!(
            "{:08x} {:08x} {:08x} {:08x} {:08x}",
            self.title, self.when, self.place, self.notes, self.repeat
        );
        for date in &self.except {
            // `write!` to a String can't fail.
            let _ = write!(out, " {date}");
        }
        out
    }

    /// Back from a record; none if it isn't one this version wrote.
    pub(crate) fn read(text: &str) -> Option<Marks> {
        let mut words = text.split(' ');
        let mut next = || u32::from_str_radix(words.next()?, 16).ok();
        let (title, when, place, notes, repeat) = (next()?, next()?, next()?, next()?, next()?);
        let except = words.map(|date| date.parse::<Date>().ok()).collect::<Option<BTreeSet<Date>>>()?;
        Some(Marks {
            title,
            when,
            place,
            notes,
            repeat,
            except,
        })
    }

    /// When its meetings are, as one thing.
    fn pattern(&self) -> (u32, u32, &BTreeSet<Date>) {
        (self.when, self.repeat, &self.except)
    }
}

fn mark(value: &impl Debug) -> u32 {
    let mut hash = Fnv::new();
    // `write!` to a hash can't fail.
    let _ = write!(hash, "{value:?}");
    let folded = (hash.0 ^ (hash.0 >> 32)) & 0xffff_ffff;
    u32::try_from(folded).unwrap_or_default()
}

/// When an event is, whichever way its zone is written: a one-off by its two
/// instants, a series by its zone too (what its meetings' hours follow). A
/// zone that is only an offset goes to a server as UTC, and comes back so.
fn when_mark(event: &Event) -> u32 {
    match &event.when {
        When::AllDay { first, days } => mark(&(first, days)),
        When::Timed { start, end } => {
            let zone = match start.zone.fixed_offset() {
                None if event.is_recurring() => start.zone.name(),
                _ => "",
            };
            mark(&(start.instant, end.instant, zone))
        }
    }
}

/// Who changed a part since both sides were the same.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Both sides say the same, or only the server's changed.
    Theirs,
    /// Only the one here did.
    Mine,
    /// Both did, differently (or nobody knows what they were).
    Both,
}

fn side<T: PartialEq>(base: Option<T>, here: &T, there: &T) -> Side {
    match base {
        _ if here == there => Side::Theirs,
        Some(base) if base == *there => Side::Mine,
        Some(base) if base == *here => Side::Theirs,
        _ => Side::Both,
    }
}

/// Two versions of one event made one.
pub(crate) struct Merged {
    pub event: Event,
    /// What was changed here and dropped, in words.
    pub lost: Vec<String>,
}

/// The server's version, with what was only changed here put back in it. A
/// part changed on both sides is the server's, and what it said here is in
/// `lost`. `base` is what they last agreed on; with none, every part that
/// differs counts as changed on both sides.
pub(crate) fn merged(base: Option<&Marks>, mine: &Event, theirs: &Event) -> Merged {
    let (here, there) = (Marks::of(mine), Marks::of(theirs));
    let mut event = theirs.clone();
    let mut lost = Vec::new();
    match side(base.map(|base| base.title), &here.title, &there.title) {
        Side::Mine => event.title.clone_from(&mine.title),
        Side::Both => lost.push(said_title(mine)),
        Side::Theirs => {}
    }
    merge_pattern(base, (&here, &there), mine, &mut event, &mut lost);
    match side(base.map(|base| base.place), &here.place, &there.place) {
        Side::Mine => event.place.clone_from(&mine.place),
        Side::Both => lost.push(said_text("place", &mine.place)),
        Side::Theirs => {}
    }
    match side(base.map(|base| base.notes), &here.notes, &there.notes) {
        Side::Mine => event.notes.clone_from(&mine.notes),
        Side::Both => lost.push(said_text("notes", &mine.notes)),
        Side::Theirs => {}
    }
    Merged { event, lost }
}

/// When the meetings are: the time and the dates left out each by itself,
/// unless somebody changed how it repeats. The three are one then: half of
/// one side's days with half of the other's is a series nobody asked for.
fn merge_pattern(base: Option<&Marks>, (here, there): (&Marks, &Marks), mine: &Event, event: &mut Event, lost: &mut Vec<String>) {
    let same_rule = base.is_some_and(|base| base.repeat == here.repeat && base.repeat == there.repeat);
    if let (true, Some(base)) = (same_rule, base) {
        match side(Some(base.when), &here.when, &there.when) {
            Side::Mine => event.when = mine.when.clone(),
            Side::Both => lost.push(said_when(mine)),
            Side::Theirs => {}
        }
        // A set: what each side left out or put back stands.
        event.except.extend(here.except.difference(&base.except).copied());
        event
            .except
            .retain(|date| here.except.contains(date) || !base.except.contains(date));
        return;
    }
    match side(base.map(Marks::pattern), &here.pattern(), &there.pattern()) {
        Side::Mine => {
            event.when = mine.when.clone();
            event.recurrence.clone_from(&mine.recurrence);
            event.except.clone_from(&mine.except);
        }
        Side::Both => {
            if here.when != there.when {
                lost.push(said_when(mine));
            }
            if here.repeat != there.repeat {
                lost.push(said_repeat(mine));
            }
            if here.except != there.except && !mine.except.is_empty() {
                lost.push(said_except(mine));
            }
        }
        Side::Theirs => {}
    }
}

/// A meeting changed only here, after its series changed from `was` to
/// `now` on the server: what was still the series' own follows it.
pub(crate) fn followed(mut meeting: Event, was: &Event, now: &Event) -> Event {
    if meeting.title == was.title {
        meeting.title.clone_from(&now.title);
    }
    if meeting.place == was.place {
        meeting.place.clone_from(&now.place);
    }
    if meeting.notes == was.notes {
        meeting.notes.clone_from(&now.notes);
    }
    meeting
}

// ── in words ────────────────────────────────────────────────────────────

/// Everything an event said, for one that is dropped whole.
pub(crate) fn said(event: &Event) -> Vec<String> {
    let mut parts = Vec::from([said_title(event), said_when(event)]);
    if !event.place.is_empty() {
        parts.push(said_text("place", &event.place));
    }
    if !event.notes.is_empty() {
        parts.push(said_text("notes", &event.notes));
    }
    if event.is_recurring() {
        parts.push(said_repeat(event));
    }
    if !event.except.is_empty() {
        parts.push(said_except(event));
    }
    parts
}

/// `lost`, with which meeting it was of when it isn't the series.
pub(crate) fn of_which(event: &Event, lost: &[String]) -> String {
    let lost = lost.join("; ");
    match &event.of {
        Some(of) => format!("the meeting of {}: {lost}", of.occurrence),
        None => lost,
    }
}

fn said_title(event: &Event) -> String {
    format!("title {:?}", event.title)
}

fn said_when(event: &Event) -> String {
    match &event.when {
        When::AllDay { first, days } => format!("when {first}, {days} day(s)"),
        When::Timed { start, end } => {
            let (from, to) = (start.local(), end.local());
            format!("when {} {} to {} {} ({})", from.date, from.time, to.date, to.time, start.zone)
        }
    }
}

fn said_text(what: &str, text: &str) -> String {
    if text.is_empty() {
        format!("no {what}")
    } else {
        format!("{what} {:?}", shortened(text))
    }
}

fn said_repeat(event: &Event) -> String {
    match &event.recurrence {
        Some(rule) => format!("repeats {}", rule.raw()),
        None => "no repeat".to_string(),
    }
}

fn said_except(event: &Event) -> String {
    let dates: Vec<String> = event.except.iter().map(ToString::to_string).collect();
    format!("left out {}", dates.join(", "))
}

fn shortened(text: &str) -> String {
    const LIMIT: usize = 120;
    if text.chars().count() <= LIMIT {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(LIMIT).collect();
    cut.push('…');
    cut
}
