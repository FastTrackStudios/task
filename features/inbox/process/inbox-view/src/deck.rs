//! The deck, as plain values: the queue that is frozen when the inbox opens,
//! what a row of the list shows, what each decision says in a toast, and
//! how a line of words is read for its marks. No screen here, so every
//! rule is a test with plain values.

use capture::{Capture, CaptureId, CaptureList, Source, Status};
use kit::format::age;
use people::Creator;
use process::{Outcome, Plan, Write};
use time::{Date, Instant, Zone, Zones};

/// The queue the deck walks. **Frozen when the list first loads**: a
/// decision changes the store, and a capture arriving from another device
/// changes it too, but neither reshuffles the cards. Later captures are
/// appended, so the order already on screen (and the deck's place in it)
/// never moves (`ui.inbox.3`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    items: Vec<Capture>,
    seeded: bool,
}

impl Queue {
    /// What the list holds the first time it is read, the oldest first
    /// (`CaptureList::due_queue`).
    pub fn seeded(list: &CaptureList, today: Date) -> Queue {
        Queue {
            items: list.due_queue(today).into_iter().cloned().collect(),
            seeded: true,
        }
    }

    /// Take in what the list holds now: every due capture the queue doesn't
    /// have goes at the end, oldest first. Returns whether anything was
    /// added.
    pub fn absorb(&mut self, list: &CaptureList, today: Date) -> bool {
        if !self.seeded {
            *self = Queue::seeded(list, today);
            return true;
        }
        let fresh: Vec<Capture> = list
            .due_queue(today)
            .into_iter()
            .filter(|capture| !self.items.iter().any(|have| have.id == capture.id))
            .cloned()
            .collect();
        let added = !fresh.is_empty();
        self.items.extend(fresh);
        added
    }

    /// Every capture the deck will show, in its frozen order.
    pub fn items(&self) -> &[Capture] {
        &self.items
    }

    /// Where `id` is in the deck.
    pub fn position(&self, id: &CaptureId) -> Option<usize> {
        self.items.iter().position(|capture| capture.id == *id)
    }

    /// The list's rows: the queue's captures that are **still due as the
    /// store has them now** (a processed one drops out), with their place
    /// in the deck.
    pub fn open_rows<'a>(&'a self, list: &CaptureList, today: Date) -> Vec<(usize, &'a Capture)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, capture)| list.get(&capture.id).is_some_and(|now| now.is_due(today)))
            .collect()
    }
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
/// the order written. Punctuation after a mark stays in the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lifted {
    pub text: String,
    pub tags: Vec<String>,
    pub contexts: Vec<String>,
}

/// Read `line` for its marks.
pub fn lift_marks(line: &str) -> Lifted {
    let mut lifted = Lifted::default();
    let mut kept: Vec<String> = Vec::new();
    for word in line.split_whitespace() {
        let core = word.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
        let tail = &word[core.len()..];
        let is_name =
            |name: &str| name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/')) && name.chars().any(char::is_alphabetic);
        let push = |list: &mut Vec<String>, name: &str| {
            if !list.iter().any(|have| have == name) {
                list.push(name.to_string());
            }
        };
        if let Some(tag) = core.strip_prefix('#').filter(|tag| is_name(tag)) {
            push(&mut lifted.tags, tag);
            if !tail.is_empty() {
                kept.push(tail.to_string());
            }
        } else if let Some(context) = core.strip_prefix('@').filter(|context| is_name(context)) {
            push(&mut lifted.contexts, context);
            if !tail.is_empty() {
                kept.push(tail.to_string());
            }
        } else {
            kept.push(word.to_string());
        }
    }
    lifted.text = kept.join(" ");
    lifted
}

/// Who a capture came from, the way a row says it: nothing for one from
/// before creators were written, "from you", or "from Atlas".
pub fn from_label(creator: &Creator, me: &Creator) -> Option<String> {
    if creator.is_nobody() {
        return None;
    }
    if creator.key.is_some() && creator.key == me.key {
        return Some("from you".to_string());
    }
    creator.name.as_ref().map(|name| format!("from {name}"))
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
}

/// Everything a row needs to be read from a capture.
pub struct Reading<'a, Z: Zones> {
    pub me: &'a Creator,
    pub now: Instant,
    pub zone: &'a Zone,
    pub zones: &'a Z,
}

/// A capture as a row of the list.
pub fn row<Z: Zones>(at: usize, capture: &Capture, reading: &Reading<'_, Z>) -> Row {
    let (title, rest) = split_title_body(&capture.words);
    let first_line = rest.lines().next().unwrap_or_default();
    let title = lift_marks(&title);
    let rest = lift_marks(first_line);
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
    Row {
        id: capture.id.clone(),
        at,
        kind: CaptureKind::of(capture),
        title: title.text,
        rest: rest.text,
        age: age(capture.created, reading.now, reading.zone, reading.zones),
        from: from_label(&capture.creator, reading.me),
        tags,
        contexts,
    }
}

/// What processing a capture did: the deck says so in a toast and offers
/// Undo where undoing is honest (the capture comes back exactly as it was).
#[derive(Debug, Clone, PartialEq)]
pub enum Decided {
    /// Became a to-do, an event or a project: something new exists
    /// elsewhere, so there is no Undo.
    Filed(String),
    /// A suggestion kept.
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

/// The toast a decision raises: its words, and the writes that undo it.
pub fn toast_for(decided: &Decided) -> Option<(String, Option<&[Write]>)> {
    match decided {
        Decided::Filed(words) => Some((words.clone(), None)),
        Decided::Kept => Some(("Kept in your inbox".to_string(), None)),
        Decided::Later { label, undo, .. } => Some((label.clone(), Some(undo.as_slice()))),
        Decided::Done { undo, .. } => Some(("Marked done".to_string(), Some(undo.as_slice()))),
        Decided::Deleted { undo, .. } => Some(("Deleted".to_string(), Some(undo.as_slice()))),
        Decided::Skipped => None,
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
            label: format!("Back in {}", fmt_interval(capture.reviewed(*response, today).interval)),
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
    if days <= 0 {
        "today".to_string()
    } else if days == 1 {
        "tomorrow".to_string()
    } else if days < 7 {
        format!("{days} days")
    } else if days < 30 {
        format!("{} weeks", (days + 3) / 7)
    } else if days < 365 {
        format!("{} months", (days + 15) / 30)
    } else {
        format!("{:.1} years", days as f64 / 365.0)
    }
}

/// How far through the deck, as a whole percent.
pub fn progress_percent(at: usize, total: usize) -> u32 {
    ((at as f64 / total.max(1) as f64) * 100.0).round() as u32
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

    #[test]
    fn the_deck_holds_the_due_captures_oldest_first() {
        let today = day("2026-12-11");
        let mut put_off = capture("later", "put off", "2026-12-01T00:00:00Z");
        put_off.resurface_on = Some(day("2026-12-20"));
        let mut suggested = capture("idea", "an idea", "2026-12-03T00:00:00Z");
        suggested.status = Status::Suggested;
        let mut processed = capture("gone", "was done", "2026-12-01T00:00:00Z");
        processed.status = Status::Processed;
        let queue = Queue::seeded(
            &list([
                capture("new", "newer", "2026-12-05T00:00:00Z"),
                capture("old", "older", "2026-12-02T00:00:00Z"),
                put_off,
                suggested,
                processed,
            ]),
            today,
        );
        let ids: Vec<&str> = queue.items().iter().map(|capture| capture.id.0.as_str()).collect();
        assert_eq!(ids, ["old", "idea", "new"], "the put-off and the processed are not due");
    }

    #[test]
    fn deck_order_does_not_shift_under_a_live_change() {
        let today = day("2026-12-11");
        let mut queue = Queue::default();
        let mut captures = vec![
            capture("b", "second", "2026-12-02T00:00:00Z"),
            capture("c", "third", "2026-12-03T00:00:00Z"),
        ];
        assert!(queue.absorb(&list(captures.clone()), today));
        // Another device captures something older than both, and the first is processed here.
        captures.push(capture("a", "arrived from the phone", "2026-12-01T00:00:00Z"));
        captures[0].status = Status::Processed;
        assert!(queue.absorb(&list(captures.clone()), today));
        let ids: Vec<&str> = queue.items().iter().map(|capture| capture.id.0.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"], "what was on screen keeps its place; the newcomer goes last");
        assert!(!queue.absorb(&list(captures.clone()), today), "nothing new, nothing changed");
        let rows: Vec<usize> = queue.open_rows(&list(captures), today).into_iter().map(|(at, _)| at).collect();
        assert_eq!(rows, [1, 2], "the processed one leaves the list but not the deck's numbering");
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
        let lifted = lift_marks("Return the books #chore @errands, then #chore again");
        assert_eq!(lifted.text, "Return the books , then again");
        assert_eq!(lifted.tags, ["chore"]);
        assert_eq!(lifted.contexts, ["errands"]);
        assert_eq!(lift_marks("issue #12 and a@b.com").tags, Vec::<String>::new());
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
        let me = Creator::new("me", "Cody");
        let zone = Zone::utc();
        let reading = Reading {
            me: &me,
            now: at("2026-10-15T12:00:00Z"),
            zone: &zone,
            zones: &FixedZones,
        };
        let mut mine = capture("m", "Call Sam #phone\nabout the quote @calls", "2026-10-15T09:00:00Z");
        mine.creator = me.clone();
        let one = row(0, &mine, &reading);
        assert_eq!((one.age.as_str(), one.from.as_deref()), ("3h", Some("from you")));
        assert_eq!((one.title.as_str(), one.rest.as_str()), ("Call Sam", "about the quote"));
        assert_eq!(
            (one.tags.as_slice(), one.contexts.as_slice()),
            (["phone".to_string()].as_slice(), ["calls".to_string()].as_slice())
        );
        mine.creator = Creator::new("atlas", "Atlas");
        assert_eq!(row(0, &mine, &reading).from.as_deref(), Some("from Atlas"));
        mine.creator = Creator::nobody();
        assert_eq!(row(0, &mine, &reading).from, None, "from before creators were written");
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
            [0, 1, 3, 14, 60].map(fmt_interval),
            ["today", "tomorrow", "3 days", "2 weeks", "2 months"].map(String::from)
        );
        assert_eq!(progress_percent(1, 4), 25);
        assert_eq!(progress_percent(0, 0), 0);
    }
}
