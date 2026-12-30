//! The deck, as plain values: the queue that is frozen when the inbox opens,
//! what a row of the list shows, what each decision says in a toast, and
//! how a line of words is read for its marks. No screen here, so every
//! rule is a test with plain values.

use std::collections::BTreeSet;

use capture::{Capture, CaptureId, CaptureList, Source, Status};
use capture_parser::{Draft, parse_known};
use kit::format::{age, clock12, date_short, weekday_short};
use people::Creator;
use process::{Outcome, Plan, Write};
use time::{Date, Instant, Zone, Zones};

/// One capture's place in the deck.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The capture **as the store has it now** (a suggestion kept, words
    /// changed on another device), or as it last was once it is gone. Only
    /// the order is frozen.
    pub capture: Capture,
    /// Whether it still waits for a decision today.
    pub waiting: bool,
}

/// The queue the deck walks. **Its order is frozen once the captures have
/// loaded** (or the deck is opened): a decision changes the store, and a
/// capture arriving from another device changes it too, but neither
/// reshuffles the cards. Later captures are appended, so the order already
/// on screen (and the deck's place in it) never moves (`ui.inbox.3`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    places: Vec<Place>,
    settled: bool,
}

impl Queue {
    /// Take in what the list holds now. Until the queue is settled that is
    /// everything due, the oldest first (`CaptureList::due_queue`), read
    /// afresh each time: a first sync arrives in batches, in no order. Once
    /// settled, each place keeps its number and learns what became of its
    /// capture, and every due capture the queue doesn't have goes at the
    /// end, oldest first.
    pub fn absorb(&mut self, list: &CaptureList, today: Date) {
        if !self.settled {
            self.places = list.due_queue(today).into_iter().map(due_place).collect();
            return;
        }
        for place in &mut self.places {
            let now = list.get(&place.capture.id);
            place.waiting = now.is_some_and(|now| now.is_due(today));
            if let Some(now) = now.filter(|now| **now != place.capture) {
                place.capture = now.clone();
            }
        }
        let fresh: Vec<Place> = list
            .due_queue(today)
            .into_iter()
            .filter(|capture| self.position(&capture.id).is_none())
            .map(due_place)
            .collect();
        self.places.extend(fresh);
    }

    /// Freeze the order as it is.
    pub fn settle(&mut self) {
        self.settled = true;
    }

    /// Every place the deck has, in its order.
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// Where `id` is in the deck.
    pub fn position(&self, id: &CaptureId) -> Option<usize> {
        self.places.iter().position(|place| place.capture.id == *id)
    }

    /// The list's rows: the captures **still waiting** (a processed one
    /// drops out), with their place in the deck.
    pub fn waiting(&self) -> Vec<(usize, &Capture)> {
        self.places
            .iter()
            .enumerate()
            .filter(|(_, place)| place.waiting)
            .map(|(at, place)| (at, &place.capture))
            .collect()
    }
}

fn due_place(capture: &Capture) -> Place {
    Place {
        capture: capture.clone(),
        waiting: true,
    }
}

/// One sitting with the deck: which card is up, and which places are no part
/// of it. A place decided before the deck was opened is neither shown again
/// nor counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    /// The place of the card that is up; `None` once through.
    at: Option<usize>,
    /// The places already decided when the deck was opened.
    before: BTreeSet<usize>,
}

impl Round {
    /// Open the deck at the first capture still waiting from place `from` on.
    pub fn open(places: &[Place], from: usize) -> Round {
        Round {
            at: next_waiting(places, from),
            before: places
                .iter()
                .enumerate()
                .filter(|(_, place)| !place.waiting)
                .map(|(at, _)| at)
                .collect(),
        }
    }

    /// The place of the card that is up.
    pub fn card(&self) -> Option<usize> {
        self.at
    }

    /// On to the next capture still waiting; through, when none is.
    pub fn next(&self, places: &[Place]) -> Round {
        self.up(self.at.and_then(|at| next_waiting(places, at + 1)))
    }

    /// Back to the capture at place `at`, which an Undo has put back.
    pub fn back_to(&self, at: usize) -> Round {
        self.up(Some(at))
    }

    /// The same sitting with the card at `at` up. A card that is up counts,
    /// also one decided before the deck was opened and put back since (by an
    /// Undo, or on another device): or the deck would say "4 of 3".
    fn up(&self, at: Option<usize>) -> Round {
        let mut before = self.before.clone();
        if let Some(at) = at {
            before.remove(&at);
        }
        Round { at, before }
    }

    /// Which card this is of how many, as a person counts: "3 of 5".
    pub fn progress(&self, places: &[Place]) -> (usize, usize) {
        let up_to = |end: usize| (0..end).filter(|at| !self.before.contains(at)).count();
        let total = up_to(places.len());
        (self.at.map_or(total, |at| up_to(at) + 1), total)
    }
}

fn next_waiting(places: &[Place], from: usize) -> Option<usize> {
    places
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, place)| place.waiting)
        .map(|(at, _)| at)
}

/// What a capture is, at a glance: an icon tile and a word. The old kinds
/// that came from mail, a watch, readings and lectures are gone with the
/// things that made them (no mail in Task).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    /// Offered by an assistant: a yes or no.
    Suggested,
    /// Made by an assistant (over MCP), already trusted.
    Agent,
    /// Your own passing thought.
    Thought,
}

impl CaptureKind {
    /// A suggestion says so first.
    pub fn of(capture: &Capture) -> CaptureKind {
        if capture.status == Status::Suggested {
            CaptureKind::Suggested
        } else if capture.source == Source::Mcp {
            CaptureKind::Agent
        } else {
            CaptureKind::Thought
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CaptureKind::Suggested => "Suggested",
            CaptureKind::Agent => "Agent",
            CaptureKind::Thought => "Thought",
        }
    }

    /// The tile's colours: a soft wash and its ink.
    pub fn tint(self) -> &'static str {
        match self {
            CaptureKind::Suggested => "bg-primary/15 text-primary",
            CaptureKind::Agent => "bg-violet-500/15 text-violet-400",
            CaptureKind::Thought => "bg-foreground/[0.07] text-muted-foreground",
        }
    }
}

/// A `#tag`'s badge colours, the same for the same tag everywhere.
pub fn tag_tint(tag: &str) -> &'static str {
    const TINTS: [&str; 6] = [
        "bg-sky-500/15 text-sky-400",
        "bg-amber-500/15 text-amber-400",
        "bg-emerald-500/15 text-emerald-400",
        "bg-violet-500/15 text-violet-400",
        "bg-rose-500/15 text-rose-400",
        "bg-teal-500/15 text-teal-400",
    ];
    let hash = tag
        .to_lowercase()
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    TINTS[hash as usize % TINTS.len()]
}

/// The title and the rest of a capture's words: the first line (at most 120
/// characters, `Untitled` when empty), then what follows.
pub fn split_title_body(words: &str) -> (String, String) {
    let trimmed = words.trim();
    let (first, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
    let title: String = first.trim().chars().take(120).collect();
    let title = if title.is_empty() { "Untitled".to_string() } else { title };
    (title, rest.trim().to_string())
}

/// A line read for its marks: the words with `#tags` and `@contexts` lifted
/// out (they are drawn as badges), and the marks themselves, each once, in
/// the order written. Punctuation after a mark goes to the word before it,
/// so the sentence still ends: "Buy milk @errands." reads "Buy milk."
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lifted {
    pub text: String,
    pub tags: Vec<String>,
    pub contexts: Vec<String>,
}

/// Read `line` for its marks. An `@name` is a context only when it is one of
/// `contexts` (the ones the to-dos use, and the usual few); any other is a
/// person, and stays where the sentence needs it: "Ask @ana about the
/// amp" (`process.capture.people`).
pub fn lift_marks(line: &str, contexts: &[String]) -> Lifted {
    let mut lifted = Lifted::default();
    let mut kept: Vec<String> = Vec::new();
    let is_name =
        |name: &str| name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/')) && name.chars().any(char::is_alphabetic);
    let is_context = |name: &str| {
        contexts
            .iter()
            .any(|known| known.trim_start_matches('@').eq_ignore_ascii_case(name))
    };
    let push = |list: &mut Vec<String>, name: &str| {
        if !list.iter().any(|have| have == name) {
            list.push(name.to_string());
        }
    };
    for word in line.split_whitespace() {
        let core = word.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
        let tail = &word[core.len()..];
        if let Some(tag) = core.strip_prefix('#').filter(|tag| is_name(tag)) {
            push(&mut lifted.tags, tag);
        } else if let Some(context) = core.strip_prefix('@').filter(|name| is_name(name) && is_context(name)) {
            push(&mut lifted.contexts, context);
        } else {
            kept.push(word.to_string());
            continue;
        }
        if let Some(before) = kept.last_mut().filter(|word| word.ends_with(char::is_alphanumeric)) {
            before.push_str(tail);
        }
    }
    lifted.text = kept.join(" ");
    lifted
}

/// Whether `creator` is the person whose inbox this is. Task holds one
/// person's things, so every `user:` is them, under whatever name the place
/// it was typed knew them by (the signed-in app, the CLI on a laptop, the
/// app before signing in). An assistant is a `bot:`.
pub fn is_mine(creator: &Creator, me: &Creator) -> bool {
    creator
        .key
        .as_ref()
        .is_some_and(|key| key.starts_with("user:") || Some(key) == me.key.as_ref())
}

/// Who a capture came from, the way a row says it: nothing for one from
/// before creators were written, "from you", or "from Atlas".
pub fn from_label(creator: &Creator, me: &Creator) -> Option<String> {
    if is_mine(creator, me) {
        return Some("from you".to_string());
    }
    creator.name.as_ref().map(|name| format!("from {name}"))
}

/// The day the words name, and the time: "today", "tomorrow 3 PM",
/// "Fri 12:30 PM", "Jan 20". Said a while ago, "tomorrow" is a day by now.
fn when_said(draft: &Draft, today: Date) -> Option<String> {
    let due = draft.due?;
    let day = match due.days_after(today) {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        2..=6 => weekday_short(due.weekday()).to_string(),
        _ => date_short(due),
    };
    Some(match draft.at {
        Some(at) => format!("{day} {}", clock12(u16::from(at.hour()) * 60 + u16::from(at.minute()))),
        None => day,
    })
}

/// One row of the list, as plain data (so the list re-renders only when a
/// row's text changes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: CaptureId,
    /// Its place in the deck: tapping the row opens the deck here.
    pub at: usize,
    pub kind: CaptureKind,
    pub title: String,
    pub rest: String,
    pub age: String,
    pub from: Option<String>,
    pub tags: Vec<String>,
    pub contexts: Vec<String>,
    /// All of the above in one line, for a phone: how old it is, then
    /// whatever else there is to say.
    pub facts: String,
}

impl Row {
    /// The line of facts: "3h · Fri 12:30 PM · #garden · about the quote".
    /// That a thought is your own goes without saying.
    fn facts(&self, mine: bool, when: Option<String>) -> String {
        let suggested = (self.kind == CaptureKind::Suggested).then(|| "suggested".to_string());
        let from = self.from.clone().filter(|_| !mine);
        let rest = Some(self.rest.clone()).filter(|rest| !rest.is_empty());
        [Some(self.age.clone()), suggested, from, when]
            .into_iter()
            .flatten()
            .chain(self.tags.iter().map(|tag| format!("#{tag}")))
            .chain(self.contexts.iter().map(|context| format!("@{context}")))
            .chain(rest)
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Everything a row needs to be read from a capture.
pub struct Reading<'a, Z: Zones> {
    pub me: &'a Creator,
    pub now: Instant,
    pub zone: &'a Zone,
    pub zones: &'a Z,
    /// The `@names` that are contexts, see [`lift_marks`].
    pub contexts: &'a [String],
}

/// A capture as a row of the list.
pub fn row<Z: Zones>(at: usize, capture: &Capture, reading: &Reading<'_, Z>) -> Row {
    let (line, rest) = split_title_body(&capture.words);
    let first_line = rest.lines().next().unwrap_or_default();
    let title = lift_marks(&line, reading.contexts);
    let rest = lift_marks(first_line, reading.contexts);
    let mut tags = title.tags;
    let mut contexts = title.contexts;
    for tag in rest.tags {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    for context in rest.contexts {
        if !contexts.contains(&context) {
            contexts.push(context);
        }
    }
    let wall = |at: Instant| reading.zones.zoned(reading.zone, at).map(|at| at.local());
    let when = wall(capture.created)
        .zip(wall(reading.now))
        .and_then(|(written, now)| when_said(&parse_known(&line, written, &[]), now.date));
    let mut row = Row {
        id: capture.id.clone(),
        at,
        kind: CaptureKind::of(capture),
        // Nothing but marks: the marks are its words, or the row has none.
        title: if title.text.is_empty() { line } else { title.text },
        rest: rest.text,
        age: age(capture.created, reading.now, reading.zone, reading.zones),
        from: from_label(&capture.creator, reading.me),
        tags,
        contexts,
        facts: String::new(),
    };
    row.facts = row.facts(is_mine(&capture.creator, reading.me), when);
    row
}

/// What processing a capture did: the deck says so in a toast and offers
/// Undo where undoing is honest (the capture comes back exactly as it was).
#[derive(Debug, Clone, PartialEq)]
pub enum Decided {
    /// Became a to-do, an event or a project: something new exists
    /// elsewhere, so there is no Undo.
    Filed(String),
    /// A suggestion kept: the card stays up, to be decided like any other.
    Kept,
    /// Put back to resurface later.
    Later { id: CaptureId, label: String, undo: Vec<Write> },
    /// Marked handled.
    Done { id: CaptureId, undo: Vec<Write> },
    /// Deleted.
    Deleted { id: CaptureId, undo: Vec<Write> },
    /// Left for another pass.
    Skipped,
}

impl Decided {
    /// Whether the card is finished with, and the deck goes on to the next.
    pub fn moves_on(&self) -> bool {
        !matches!(self, Decided::Kept)
    }

    /// The capture an Undo brings back, for the deck to step back to.
    pub fn id(&self) -> Option<&CaptureId> {
        match self {
            Decided::Later { id, .. } | Decided::Done { id, .. } | Decided::Deleted { id, .. } => Some(id),
            Decided::Filed(_) | Decided::Kept | Decided::Skipped => None,
        }
    }
}

/// The toast a decision raises: its words, and the writes that undo it. None
/// for a suggestion kept: the card, still up, says it.
pub fn toast_for(decided: &Decided) -> Option<(String, Option<&[Write]>)> {
    match decided {
        Decided::Filed(words) => Some((words.clone(), None)),
        Decided::Later { label, undo, .. } => Some((label.clone(), Some(undo.as_slice()))),
        Decided::Done { undo, .. } => Some(("Marked done".to_string(), Some(undo.as_slice()))),
        Decided::Deleted { undo, .. } => Some(("Deleted".to_string(), Some(undo.as_slice()))),
        Decided::Kept | Decided::Skipped => None,
    }
}

/// What `outcome` did, in the deck's words, given the `plan` that carried
/// it out. (Doing it now is not decided here: the card stays on it until it
/// is done or paused, see `follow`.)
pub fn decided(outcome: &Outcome, plan: &Plan, capture: &Capture, today: Date) -> Decided {
    let undo = || plan.undo.clone().unwrap_or_default();
    let id = capture.id.clone();
    match outcome {
        Outcome::Task { todo } => Decided::Filed(format!("Task added: {}", todo.title)),
        Outcome::Waiting { todo, .. } => Decided::Filed(format!("Waiting: {}", todo.title)),
        Outcome::DoNow { todo, .. } => Decided::Filed(format!("Doing: {}", todo.title)),
        Outcome::Project { name, .. } => Decided::Filed(format!("New project: {name}")),
        Outcome::Event { event } => Decided::Filed(format!("Event added: {}", event.title)),
        Outcome::Later { response } => Decided::Later {
            label: back_when(capture.reviewed(*response, today).interval),
            id,
            undo: undo(),
        },
        Outcome::Done => Decided::Done { id, undo: undo() },
        Outcome::Keep => Decided::Kept,
        Outcome::Delete => Decided::Deleted { id, undo: undo() },
    }
}

/// A human-friendly interval ("tomorrow", "3 days", "2 weeks").
pub fn fmt_interval(days: i64) -> String {
    let count = |number: i64, unit: &str| {
        if number == 1 {
            format!("1 {unit}")
        } else {
            format!("{number} {unit}s")
        }
    };
    match days {
        ..=0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        2..=6 => count(days, "day"),
        7..=29 => count((days + 3) / 7, "week"),
        30..=364 => count((days + 15) / 30, "month"),
        365 => count(1, "year"),
        _ => format!("{:.1} years", days as f64 / 365.0),
    }
}

/// When a capture put off comes back, as the toast says it: "Back tomorrow",
/// "Back in 3 days".
pub fn back_when(days: i64) -> String {
    let interval = fmt_interval(days);
    if days <= 1 {
        format!("Back {interval}")
    } else {
        format!("Back in {interval}")
    }
}

/// How far through the deck, as a whole percent: `done` cards of `total`.
pub fn progress_percent(done: usize, total: usize) -> u32 {
    ((done as f64 / total.max(1) as f64) * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use time::FixedZones;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn at(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("a time")
    }

    fn capture(id: &str, words: &str, created: &str) -> Capture {
        Capture::new(id, words, Source::Ui, at(created), Creator::nobody())
    }

    fn list(captures: impl IntoIterator<Item = Capture>) -> CaptureList {
        CaptureList::from_captures(captures)
    }

    fn ids(queue: &Queue) -> Vec<&str> {
        queue.places().iter().map(|place| place.capture.id.0.as_str()).collect()
    }

    fn rows(queue: &Queue) -> Vec<usize> {
        queue.waiting().into_iter().map(|(at, _)| at).collect()
    }

    #[test]
    fn the_deck_holds_the_due_captures_oldest_first() {
        let today = day("2026-12-11");
        let mut put_off = capture("later", "put off", "2026-12-01T00:00:00Z");
        put_off.resurface_on = Some(day("2026-12-20"));
        let mut suggested = capture("idea", "an idea", "2026-12-03T00:00:00Z");
        suggested.status = Status::Suggested;
        let mut processed = capture("gone", "was done", "2026-12-01T00:00:00Z");
        processed.status = Status::Processed;
        let mut queue = Queue::default();
        queue.absorb(
            &list([
                capture("new", "newer", "2026-12-05T00:00:00Z"),
                capture("old", "older", "2026-12-02T00:00:00Z"),
                put_off,
                suggested,
                processed,
            ]),
            today,
        );
        assert_eq!(ids(&queue), ["old", "idea", "new"], "the put-off and the processed are not due");
    }

    #[test]
    fn captures_that_arrive_in_batches_are_still_oldest_first() {
        let today = day("2026-12-11");
        let mut queue = Queue::default();
        let mut captures = vec![capture("c", "third", "2026-12-03T00:00:00Z")];
        queue.absorb(&list(captures.clone()), today);
        captures.push(capture("a", "first", "2026-12-01T00:00:00Z"));
        queue.absorb(&list(captures), today);
        assert_eq!(ids(&queue), ["a", "c"], "nothing is frozen before the captures have loaded");
    }

    #[test]
    fn deck_order_does_not_shift_under_a_live_change() {
        let today = day("2026-12-11");
        let mut queue = Queue::default();
        let mut captures = vec![
            capture("b", "second", "2026-12-02T00:00:00Z"),
            capture("c", "third", "2026-12-03T00:00:00Z"),
        ];
        queue.absorb(&list(captures.clone()), today);
        queue.settle();
        // Another device captures something older than both, and the first is processed here.
        captures.push(capture("a", "arrived from the phone", "2026-12-01T00:00:00Z"));
        captures[0].status = Status::Processed;
        queue.absorb(&list(captures.clone()), today);
        assert_eq!(
            ids(&queue),
            ["b", "c", "a"],
            "what was on screen keeps its place; the newcomer goes last"
        );
        let before = queue.clone();
        queue.absorb(&list(captures.clone()), today);
        assert_eq!(queue, before, "nothing new, nothing changed");
        assert_eq!(
            rows(&queue),
            [1, 2],
            "the processed one leaves the list but not the deck's numbering"
        );
        captures[0].status = Status::Open;
        captures.retain(|capture| capture.id.0 != "c");
        queue.absorb(&list(captures), today);
        assert_eq!(
            rows(&queue),
            [0, 2],
            "one put back returns to its place; one deleted elsewhere is gone"
        );
    }

    #[test]
    fn a_place_has_the_capture_as_it_is_now() {
        let today = day("2026-12-11");
        let mut queue = Queue::default();
        let mut idea = capture("idea", "an idea", "2026-12-03T00:00:00Z");
        idea.status = Status::Suggested;
        queue.absorb(&list([idea.clone()]), today);
        queue.settle();
        idea.status = Status::Open;
        queue.absorb(&list([idea.clone()]), today);
        assert_eq!(queue.places()[0].capture, idea, "kept: no longer a suggestion");
        assert_eq!(CaptureKind::of(queue.waiting()[0].1), CaptureKind::Thought);
    }

    fn places(waiting: &[bool]) -> Vec<Place> {
        waiting
            .iter()
            .enumerate()
            .map(|(at, waiting)| Place {
                capture: capture(&format!("c{at}"), "words", "2026-12-01T00:00:00Z"),
                waiting: *waiting,
            })
            .collect()
    }

    #[test]
    fn the_deck_opens_at_the_next_capture_still_waiting_and_counts_from_there() {
        // Two of five were decided the last time the deck was open.
        let round = Round::open(&places(&[false, false, true, true, true]), 0);
        assert_eq!(round.card(), Some(2));
        assert_eq!(round.progress(&places(&[false, false, true, true, true])), (1, 3));
        let round = round.next(&places(&[false, false, false, true, true]));
        assert_eq!(round.card(), Some(3));
        assert_eq!(round.progress(&places(&[false, false, false, true, true])), (2, 3));
    }

    #[test]
    fn the_deck_opens_at_the_row_tapped_and_passes_over_what_was_decided_elsewhere() {
        let round = Round::open(&places(&[true, true, true, true]), 1);
        assert_eq!(
            (round.card(), round.progress(&places(&[true, true, true, true]))),
            (Some(1), (2, 4))
        );
        let round = round.next(&places(&[true, false, false, true]));
        assert_eq!(round.card(), Some(3), "the third was decided on another device");
        let round = round.next(&places(&[true, false, false, false]));
        assert_eq!(round.card(), None);
        assert_eq!(
            Round::open(&places(&[true, false, false, false]), 0).card(),
            Some(0),
            "and again from the top"
        );
    }

    #[test]
    fn a_capture_put_back_elsewhere_counts_when_the_deck_reaches_it() {
        let round = Round::open(&places(&[true, false]), 0);
        assert_eq!(round.progress(&places(&[true, false])), (1, 1));
        let put_back = places(&[false, true]);
        let round = round.next(&put_back);
        assert_eq!((round.card(), round.progress(&put_back)), (Some(1), (2, 2)));
    }

    #[test]
    fn an_undo_steps_the_deck_back() {
        let through = Round::open(&places(&[false, true]), 0).next(&places(&[false, false]));
        assert_eq!(through.card(), None);
        let back = through.back_to(1);
        assert_eq!((back.card(), back.progress(&places(&[false, true]))), (Some(1), (1, 1)));
        // An Undo still on screen from the time before.
        let earlier = through.back_to(0);
        assert_eq!((earlier.card(), earlier.progress(&places(&[true, true]))), (Some(0), (1, 2)));
    }

    #[test]
    fn a_capture_shows_where_it_came_from() {
        let mut one = capture("x", "body", "2026-10-01T00:00:00Z");
        assert_eq!(CaptureKind::of(&one), CaptureKind::Thought);
        one.source = Source::Mcp;
        assert_eq!(CaptureKind::of(&one), CaptureKind::Agent);
        one.status = Status::Suggested;
        assert_eq!(CaptureKind::of(&one), CaptureKind::Suggested, "a suggestion says so first");
    }

    #[test]
    fn marks_are_lifted_out_of_the_words() {
        let contexts = ["@errands".to_string()];
        let lifted = lift_marks("Return the books #chore @Errands, then #chore again", &contexts);
        assert_eq!(lifted.text, "Return the books, then again");
        assert_eq!(lifted.tags, ["chore"]);
        assert_eq!(lifted.contexts, ["Errands"]);
        assert_eq!(lift_marks("issue #12 and a@b.com", &contexts).tags, Vec::<String>::new());
        let home = ["@home".to_string()];
        assert_eq!(
            lift_marks("Descale the espresso machine #chore @home.", &home).text,
            "Descale the espresso machine."
        );
        assert_eq!(lift_marks("Milk, @home, then", &home).text, "Milk, then", "one comma is enough");
        assert_eq!(lift_marks("#idea.", &home).text, "", "nothing for it to end");
    }

    #[test]
    fn a_person_stays_in_the_sentence() {
        let contexts = ["@errands".to_string()];
        let lifted = lift_marks("Ask @ana about the amp @errands", &contexts);
        assert_eq!(lifted.text, "Ask @ana about the amp");
        assert_eq!(lifted.contexts, ["errands"]);
    }

    #[test]
    fn a_title_is_the_first_line() {
        assert_eq!(
            split_title_body("  call mum \nabout Sunday"),
            ("call mum".into(), "about Sunday".into())
        );
        assert_eq!(split_title_body("   ").0, "Untitled");
    }

    #[test]
    fn a_row_says_age_and_author() {
        let me = Creator::new("user:me", "Me");
        let zone = Zone::utc();
        let contexts = ["@calls".to_string()];
        let reading = Reading {
            me: &me,
            now: at("2026-10-15T12:00:00Z"),
            zone: &zone,
            zones: &FixedZones,
            contexts: &contexts,
        };
        let mut mine = capture("m", "Call Ana #phone\nabout the quote @calls", "2026-10-15T09:00:00Z");
        mine.creator = me.clone();
        let one = row(0, &mine, &reading);
        assert_eq!((one.age.as_str(), one.from.as_deref()), ("3h", Some("from you")));
        assert_eq!((one.title.as_str(), one.rest.as_str()), ("Call Ana", "about the quote"));
        assert_eq!(
            (one.tags.as_slice(), one.contexts.as_slice()),
            (["phone".to_string()].as_slice(), ["calls".to_string()].as_slice())
        );
        assert_eq!(
            one.facts, "3h · #phone · @calls · about the quote",
            "that it is mine goes without saying"
        );
        mine.creator = Creator::new("user:ana", "ana");
        assert_eq!(
            row(0, &mine, &reading).from.as_deref(),
            Some("from you"),
            "typed on a laptop that knows me by another name"
        );
        mine.creator = Creator::new("bot:atlas", "Atlas");
        let theirs = row(0, &mine, &reading);
        assert_eq!(theirs.from.as_deref(), Some("from Atlas"));
        assert!(theirs.facts.starts_with("3h · from Atlas · "), "{}", theirs.facts);
        mine.creator = Creator::nobody();
        assert_eq!(row(0, &mine, &reading).from, None, "from before creators were written");
        mine.words = "#idea @calls".into();
        assert_eq!(row(0, &mine, &reading).title, "#idea @calls", "a row is never blank");
    }

    #[test]
    fn a_row_says_the_day_its_words_name_as_it_is_now() {
        let me = Creator::new("user:me", "Me");
        let zone = Zone::utc();
        // A Thursday.
        let reading = Reading {
            me: &me,
            now: at("2026-10-15T12:00:00Z"),
            zone: &zone,
            zones: &FixedZones,
            contexts: &[],
        };
        let facts = |words: &str, created: &str| row(0, &capture("c", words, created), &reading).facts;
        assert_eq!(facts("lunch friday at 12:30", "2026-10-15T09:00:00Z"), "3h · tomorrow 12:30 PM");
        assert_eq!(facts("call the drummer tomorrow", "2026-10-14T13:00:00Z"), "23h · today");
        assert_eq!(facts("pack the car sunday", "2026-10-15T12:00:00Z"), "now · Sun");
        assert_eq!(facts("the green one", "2026-10-15T12:00:00Z"), "now");
    }

    #[test]
    fn a_suggestion_says_so_in_its_facts() {
        let me = Creator::new("user:me", "Me");
        let zone = Zone::utc();
        let reading = Reading {
            me: &me,
            now: at("2026-10-15T12:00:00Z"),
            zone: &zone,
            zones: &FixedZones,
            contexts: &[],
        };
        let mut idea = capture("c", "Renew the domain", "2026-10-15T11:00:00Z");
        idea.status = Status::Suggested;
        idea.creator = Creator::new("bot:atlas", "Atlas");
        assert_eq!(row(0, &idea, &reading).facts, "1h · suggested · from Atlas");
    }

    #[test]
    fn a_decision_says_what_it_did_and_only_the_honest_ones_undo() {
        let id = CaptureId("x".into());
        let undo = vec![];
        assert_eq!(
            toast_for(&Decided::Filed("Task added: x".into())),
            Some(("Task added: x".into(), None))
        );
        assert!(
            toast_for(&Decided::Done {
                id: id.clone(),
                undo: undo.clone()
            })
            .is_some_and(|(_, undo)| undo.is_some())
        );
        assert!(toast_for(&Decided::Deleted { id, undo }).is_some_and(|(words, undo)| words == "Deleted" && undo.is_some()));
        assert_eq!(toast_for(&Decided::Skipped), None);
        assert_eq!(toast_for(&Decided::Kept), None, "the card, still up, says it");
        assert!(Decided::Skipped.moves_on() && !Decided::Kept.moves_on());
    }

    #[test]
    fn what_was_decided_is_read_from_the_outcome_and_its_plan() {
        let today = day("2026-12-11");
        let one = capture("c", "words", "2026-12-10T00:00:00Z");
        let card = process::Card {
            capture: one.clone(),
            stored: true,
        };
        let plan_of = |outcome: &Outcome| process::plan(&card, outcome, today).expect("a plan");
        let done = Outcome::Done;
        assert!(matches!(decided(&done, &plan_of(&done), &one, today), Decided::Done { undo, .. } if undo.len() == 1));
        let later = Outcome::Later {
            response: capture::Response::Good,
        };
        let Decided::Later { label, undo, .. } = decided(&later, &plan_of(&later), &one, today) else {
            panic!("later")
        };
        assert!(label.starts_with("Back in ") && undo.len() == 1, "{label}");
        let task = Outcome::Task {
            todo: todo::Todo::new("t", "Buy milk", Instant(0)),
        };
        assert_eq!(
            decided(&task, &plan_of(&task), &one, today),
            Decided::Filed("Task added: Buy milk".into())
        );
    }

    #[test]
    fn intervals_and_progress_read_plainly() {
        assert_eq!(
            [0, 1, 3, 7, 14, 30, 60, 365, 730].map(fmt_interval),
            [
                "today",
                "tomorrow",
                "3 days",
                "1 week",
                "2 weeks",
                "1 month",
                "2 months",
                "1 year",
                "2.0 years"
            ]
            .map(String::from)
        );
        assert_eq!([1, 3].map(back_when), ["Back tomorrow", "Back in 3 days"].map(String::from));
        assert_eq!(progress_percent(1, 4), 25);
        assert_eq!(progress_percent(0, 0), 0);
    }
}
