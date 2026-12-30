//! Reads a capture's words the way quick-add does, and drafts the to-do they
//! describe. Ported from old Task's `capture()` with its tests (`task-proto`
//! `capture.rs`), with the pieces the rewrite changed:
//!
//! - **Today is passed in**, not read from a clock: the same words give the
//!   same draft on every device and in every test.
//! - `+project` joins `[[Project]]` as a way to name a project; `~30m`
//!   gives an estimate.
//! - The old discriminator tag `#task` is gone (a to-do is a record, not a
//!   page that has to look like one). A bare number (`#12`) is not a tag,
//!   as in `capture`'s marks.
//! - Priorities are the contract's [`todo::Priority`]; a repeat is a
//!   [`todo::Repeat`] with its anchor.
//!
//! What it extracts, in this order:
//!
//! 1. **Recurrence first** (`daily`, `every other friday`, `monthly on the
//!    1st`; the list is in `repeat`), so `every monday` swallows `monday`
//!    before a date rule reads it as a due date: a repeating to-do that
//!    silently became a one-off was the bug this ordering prevents. Then the
//!    `until friday` that ends it.
//! 2. **Times**, before the days they stand beside, because a part of the day
//!    is told by the day word next to it: `tonight`, `this evening`, the
//!    `morning` of `tomorrow morning`; then the first clock time or from-to
//!    range (`3pm`, `15:00`, `at 3`, `3-4pm`); then the first length
//!    (`for 45 min`, or `1h` beside a time). The rules are in `clock` and
//!    `length`, and what only looks like a time in `names`. A second time
//!    stays in the title.
//! 3. Each word with a sigil: `#tag`, `@context`, `[[Project]]`, `+project`,
//!    `!priority`, `~estimate`.
//! 4. **The day**: `next <day>`, `this <weekday>`, `dec 20`, `the 15th`, a
//!    date word or `YYYY-MM-DD`. It is the one beside the time, else the
//!    first; a second stays in the title. A short name
//!    is often a word (`sat by the sun`), so where it can stand is narrower,
//!    see `is_meant_as_a_day`.
//! 5. What is left is the title. Punctuation after something read stays only
//!    where the sentence goes on.
//!
//! "Move the 3pm call to 4pm" is read from its `to` on. A date nothing here
//! reads (`12/20`, `next week`) keeps the time beside it in the title: put on
//! today it would be wrong.
//!
//! Every phrase read is also a [`Piece`]: where it stood in the input, for a
//! screen that marks it there.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};

use people::Creator;
use project::ProjectId;
use time::{Date, DateTime, Duration, Instant, Rule, TimeOfDay, Weekday, Zone, Zones};
use todo::{Anchor, Placed, Priority, Repeat, Todo};

mod clock;
mod length;
mod names;
mod repeat;
mod words;

use clock::{Clock, Form, Part, Setting};
use words::{Token, Words};

/// Words that only introduce a date ("for Friday", "by tomorrow"), so they
/// leave the title along with the date they introduced.
const DATE_CONNECTORS: [&str; 10] = ["for", "on", "by", "due", "until", "till", "before", "from", "to", "starting"];

/// Words that only introduce a time ("at 3pm", "from 3 to 4pm"): they leave
/// with it in the same way. `until` and `before` are none: they say when it
/// ends, and only the title can.
const TIME_CONNECTORS: [&str; 9] = ["at", "from", "by", "@", "around", "for", "due", "to", "between"];

/// The slot a time gets when the words say nothing of how long.
const USUAL_LENGTH: Duration = Duration(30 * 60);

/// What the words say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    /// What is left of the words. `Untitled task` when nothing is.
    pub title: String,
    /// Without `#`.
    pub tags: BTreeSet<String>,
    /// Without `@`.
    pub contexts: BTreeSet<String>,
    /// Project names as written: `[[Going Home]]` and `+gohome` both.
    pub projects: Vec<String>,
    pub priority: Option<Priority>,
    pub due: Option<Date>,
    pub estimate: Option<Duration>,
    pub repeat: Option<Phrase>,
    /// The time of day, on `due`.
    pub at: Option<TimeOfDay>,
    /// How long it lasts: `3-4pm`, `for 45 min`, `1h` beside a time.
    pub length: Option<Duration>,
    /// A from-to range was typed; it set both `at` and `length`.
    pub range: bool,
    /// What was read, in the order it stands in the input.
    pub pieces: Vec<Piece>,
}

/// One phrase that was read, as a byte range in the input. No two overlap, and
/// each starts and ends at a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub kind: PieceKind,
    pub from: usize,
    pub to: usize,
}

/// What a piece of the input says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PieceKind {
    Date,
    Time,
    Length,
    Repeat,
    Tag,
    Context,
    Project,
    Priority,
    Estimate,
}

/// A parsed recurrence phrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    /// An RFC 5545 rule body, `FREQ=WEEKLY;INTERVAL=2`.
    pub rule: String,
    /// Which "next" it means after one is finished: the calendar's when the
    /// phrase names its days (`every monday`), else counted from the day it was
    /// done (`every 2 weeks`).
    pub anchor: Anchor,
    /// When the first one lands.
    pub first: Date,
}

/// What a draft with no words left is called.
const UNTITLED: &str = "Untitled task";

/// Read `input` on `today`, whatever the time: a time with no day is today's.
pub fn parse(input: &str, today: Date) -> Draft {
    parse_at(input, DateTime::new(today, TimeOfDay::MIDNIGHT))
}

/// Like [`parse`], with the wall clock now: a time with no day is today, or
/// tomorrow if that time has passed.
pub fn parse_at(input: &str, now: DateTime) -> Draft {
    draft(input, now, None)
}

/// Like [`parse_at`], for whoever has the projects there are: a `+word` that
/// names none of them is a word of the title and no piece, so a slip of the
/// finger shows and nothing typed is lost.
pub fn parse_known(input: &str, now: DateTime, known: &[(ProjectId, String)]) -> Draft {
    draft(input, now, Some(known))
}

fn draft(input: &str, now: DateTime, known: Option<&[(ProjectId, String)]>) -> Draft {
    let today = now.date;
    let mut words = Words::new(input);
    if let Some(index) = moved_to(&words, today) {
        words.only_from(index);
    }
    let (mut repeat, every) = read_repeat(&mut words, today).map_or((None, None), |(phrase, part)| (Some(phrase), part));
    let mut times = read_times(&mut words, every, now);
    let mut draft = Draft::default();
    read_marks(&mut words, known, &mut draft);
    // `tonight` is today, whatever other day is spoken of.
    let named = if times.is_today { Some(today) } else { read_day(&mut words, today) };
    if named.is_none() && repeat.is_none() && names_an_unknown_day(&words) {
        words.put_back(PieceKind::Time);
        words.put_back(PieceKind::Length);
        times = Times::default();
    }
    let at = times.at.map(|at| settled(at, named, repeat.as_ref(), now));
    // A date typed always wins over the start a recurrence implies.
    let first = repeat.as_ref().map(|phrase| phrase.first);
    draft.due = match at {
        Some(at) => Some(day_of(at, named, repeat.as_ref(), now)),
        None => named.or(first),
    };
    if let (None, Some(phrase), Some(due)) = (named, &mut repeat, draft.due) {
        phrase.first = due;
    }
    draft.at = at.map(|at| at.time);
    draft.length = times.length;
    draft.range = times.is_range;
    if at.is_none() {
        // "practise for 45 min" with no time in the day says how much work it is.
        draft.estimate = draft.estimate.or(draft.length);
    }
    draft.repeat = repeat;
    draft.title = Some(words.title().trim())
        .filter(|title| !title.is_empty())
        .unwrap_or(UNTITLED)
        .to_string();
    draft.pieces = words.into_pieces();
    draft
}

impl Draft {
    /// The to-do these words describe: open, with what was read. The project
    /// is the first named one `known` has (case-insensitive), see
    /// [`infer_project`]; a `+word` that names none is put back in the title.
    ///
    /// A time that was typed is not in it yet: [`Draft::place`] says where in
    /// the calendar it goes.
    pub fn todo(&self, id: &str, created: Instant, creator: Creator, known: &[(ProjectId, String)]) -> Todo {
        let mut todo = Todo::new(id, &self.title_with_unknown(known), created);
        todo.priority = self.priority.unwrap_or_default();
        todo.due = self.due;
        todo.estimate = self.estimate;
        todo.tags.clone_from(&self.tags);
        todo.contexts.clone_from(&self.contexts);
        todo.project = infer_project(&self.projects, known);
        todo.repeat = self
            .repeat
            .as_ref()
            .and_then(|phrase| Repeat::new(&phrase.rule, phrase.anchor).ok());
        todo.creator = creator;
        todo
    }

    /// The slot in the calendar when a time was typed: as long as was typed,
    /// else the estimate, else 30 minutes. The day is `due`, else `today`.
    /// None without a time, and for a zone `zones` does not know.
    pub fn placed(&self, today: Date, zone: &Zone, zones: &impl Zones) -> Option<Placed> {
        let wall = DateTime::new(self.due.unwrap_or(today), self.at?);
        Some(Placed {
            start: zones.at_local(zone, wall)?,
            length: self.length.or(self.estimate).unwrap_or(USUAL_LENGTH),
        })
    }

    /// Put `todo` where the words of `input` say, see [`Draft::placed`]. In a
    /// zone `zones` does not know, the words of the time go back into the
    /// title: they left it, and would be nowhere.
    pub fn place(&self, todo: &mut Todo, input: &str, today: Date, zone: &Zone, zones: &impl Zones) {
        todo.placed = self.placed(today, zone, zones);
        if self.at.is_none() || todo.placed.is_some() {
            return;
        }
        for piece in &self.pieces {
            if matches!(piece.kind, PieceKind::Time | PieceKind::Length) {
                todo.title = format!("{} {}", todo.title, &input[piece.from..piece.to]);
            }
        }
    }

    /// Whether the words say anything a to-do has that a capture doesn't: a
    /// date, a time, a length, a priority, a project, a context, an estimate
    /// or a repeat. Plain text stays a capture (`process.capture.as`).
    pub fn is_more_than_words(&self) -> bool {
        self.due.is_some()
            || self.priority.is_some()
            || !self.projects.is_empty()
            || !self.contexts.is_empty()
            || self.estimate.is_some()
            || self.repeat.is_some()
            || self.at.is_some()
            || self.length.is_some()
    }

    /// The title, with every `+word` that no project in `known` is called. In
    /// its own place when [`parse_known`] read the words; at the end when they
    /// were read without knowing the projects.
    fn title_with_unknown(&self, known: &[(ProjectId, String)]) -> String {
        let typed = self.pieces.iter().filter(|piece| piece.kind == PieceKind::Project);
        let unknown = typed
            .zip(&self.projects)
            // One byte more than the name: a `+`, where `[[…]]` has four.
            .filter(|(piece, name)| piece.to - piece.from == name.len() + 1)
            .filter(|(_, name)| project_called(name, known).is_none())
            .map(|(_, name)| format!("+{name}"));
        let title = Some(self.title.clone()).filter(|title| title != UNTITLED);
        let words: Vec<String> = title.into_iter().chain(unknown).collect();
        if words.is_empty() { self.title.clone() } else { words.join(" ") }
    }

    /// Keep what one mark says.
    fn note(&mut self, mark: Mark<'_>) -> PieceKind {
        match mark {
            Mark::Tag(name) => {
                self.tags.insert(name.to_string());
                PieceKind::Tag
            }
            Mark::Context(name) => {
                self.contexts.insert(name.to_string());
                PieceKind::Context
            }
            Mark::Project(name) => {
                self.projects.push(name.to_string());
                PieceKind::Project
            }
            Mark::Priority(priority) => {
                self.priority = Some(priority);
                PieceKind::Priority
            }
            Mark::Estimate(estimate) => {
                self.estimate = Some(estimate);
                PieceKind::Estimate
            }
        }
    }
}

/// The first named project that `known` has, by name, ignoring case.
pub fn infer_project(names: &[String], known: &[(ProjectId, String)]) -> Option<ProjectId> {
    names.iter().find_map(|name| project_called(name, known).cloned())
}

fn project_called<'a>(name: &str, known: &'a [(ProjectId, String)]) -> Option<&'a ProjectId> {
    known
        .iter()
        .find(|(_, title)| title.eq_ignore_ascii_case(name.trim()))
        .map(|(id, _)| id)
}

/// `30m`, `1h`, `1h30m`, `2d`. None for more than a number can hold.
fn estimate(text: &str) -> Option<Duration> {
    let mut seconds = 0_i64;
    let mut rest = text;
    while !rest.is_empty() {
        let (number, after) = words::digits(rest);
        let mut characters = after.chars();
        let unit = match characters.next()?.to_ascii_lowercase() {
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => return None,
        };
        let amount: i64 = number.parse().ok()?;
        seconds = seconds.checked_add(amount.checked_mul(unit)?)?;
        rest = characters.as_str();
    }
    (seconds > 0).then(|| Duration::seconds(seconds))
}

// ── one word ────────────────────────────────────────────────────────────

/// What a word with a sigil says. Names are without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark<'a> {
    Tag(&'a str),
    Context(&'a str),
    Project(&'a str),
    Priority(Priority),
    Estimate(Duration),
}

fn mark(word: &str) -> Option<Mark<'_>> {
    if let Some(name) = word.strip_prefix("[[") {
        return name.strip_suffix("]]").filter(|name| !name.is_empty()).map(Mark::Project);
    }
    let mut characters = word.chars();
    let sigil = characters.next()?;
    let name = characters.as_str();
    match sigil {
        '#' => (!name.is_empty() && !name.chars().all(|c| c.is_ascii_digit())).then_some(Mark::Tag(name)),
        '@' => Some(name.trim_start_matches('@'))
            .filter(|name| !name.is_empty())
            .map(Mark::Context),
        '+' => name.starts_with(char::is_alphabetic).then_some(Mark::Project(name)),
        '!' => Priority::parse(name).map(Mark::Priority),
        '~' => estimate(name).map(Mark::Estimate),
        _ => None,
    }
}

fn date_token(token: &str, today: Date) -> Option<Date> {
    match token.to_ascii_lowercase().as_str() {
        "today" => return Some(today),
        "tomorrow" | "tmrw" => return today.plus_days(1),
        _ => {}
    }
    if let Some(day) = Weekday::from_word(token) {
        return Some(next_weekday(today, day));
    }
    // Only a full ISO date; a bare number or a word is not a date.
    (token.len() == 10).then(|| token.parse().ok()).flatten()
}

/// A word that names a day a part of the day can follow: `friday night`.
fn is_day_name(word: &str) -> bool {
    word.eq_ignore_ascii_case("tomorrow") || word.eq_ignore_ascii_case("tmrw") || Weekday::from_word(word).is_some()
}

// ── the passes, in the order they run ───────────────────────────────────

/// Where the new time of "move the 3pm call to 4pm" starts: nothing before it
/// says when. None in any other line.
fn moved_to(words: &Words<'_>, today: Date) -> Option<usize> {
    let is_when = |index: usize| {
        clock::read(words.text_from(index), Setting::Introduced).is_some()
            || part_of_day_at(words, index).is_some()
            || day_phrase(words, index, today).is_some()
    };
    let is_moved = words.is_one_of(0, &names::MOVING);
    words
        .indices()
        .filter(|index| is_moved && words.follows(*index, &["to"]))
        .find(|index| is_when(*index))
}

/// The first repeat, and its end when one is said. A second stays in the title.
fn read_repeat(words: &mut Words<'_>, today: Date) -> Option<(Phrase, Option<Part>)> {
    let (mut phrase, part) = words.indices().find_map(|index| {
        let found = repeat::read(words.text_from(index), today)?;
        // "the monthly report", "twice daily", "cancel monthly subscription".
        let describes = words.follows(index, &names::DETERMINERS) || words.follows(index, &["twice", "once", "cancel"]);
        if found.is_adverb && (describes || names::is_in_name(words, index, index)) {
            return None;
        }
        let word = words.get(index)?;
        words.read_to(PieceKind::Repeat, index, word.from + found.bytes);
        Some((found.phrase, found.part))
    })?;
    if let Some(last) = read_until(words, phrase.first, today) {
        let last = last.to_string().replace('-', "");
        phrase.rule = format!("{};UNTIL={last}", phrase.rule);
    }
    Some((phrase, part))
}

/// `until friday`, beside a repeat its last day. An end before its `first` day
/// would leave nothing to repeat, so that is left for the passes after.
fn read_until(words: &mut Words<'_>, first: Date, today: Date) -> Option<Date> {
    words.indices().find_map(|index| {
        words.unread(index).filter(|word| word.is("until"))?;
        let day = day_phrase(words, index + 1, today).filter(|day| day.date >= first)?;
        words.read_words(PieceKind::Repeat, index, day.last);
        Some(day.date)
    })
}

/// What the words say of the time in the day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Times {
    at: Option<At>,
    /// They say it is today: `tonight`, `this morning`.
    is_today: bool,
    length: Option<Duration>,
    /// The length is a from-to range's.
    is_range: bool,
}

/// A time in a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct At {
    time: TimeOfDay,
    /// `midnight`, `tonight at 1`: after the end of the day it is named with.
    ends_day: bool,
    /// Which half of the day it is in was a guess.
    is_open: bool,
}

/// A part of a day, and whether its words say it is today's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PartOfDay {
    part: Part,
    is_today: bool,
}

/// A clock is more exact than a part of the day, so "tonight at 7pm" is at
/// seven, and `tonight` says which day. `every` is the part a repeat named:
/// `every morning`.
fn read_times(words: &mut Words<'_>, every: Option<Part>, now: DateTime) -> Times {
    let part = read_part_of_day(words).or(every.map(|part| PartOfDay { part, is_today: false }));
    let clock = read_clock(words, part, now.date);
    let at = match (clock, part) {
        (Some(clock), _) => Some(At {
            time: clock.time,
            ends_day: clock.ends_day,
            is_open: clock.is_open,
        }),
        // "this morning", said at noon, is only a day.
        (None, Some(part)) if part.is_today && part.part.start() <= now.time => None,
        (None, Some(part)) => Some(At {
            time: part.part.start(),
            ends_day: false,
            is_open: false,
        }),
        (None, None) => None,
    };
    let range = clock.and_then(|clock| clock.length);
    Times {
        at,
        is_today: part.is_some_and(|part| part.is_today),
        length: range.or_else(|| read_length(words, at.is_some())),
        is_range: range.is_some(),
    }
}

/// `tonight`, `this evening`, and the second word of `tomorrow morning` and
/// `friday night`: the day itself is left for the passes that read days.
fn read_part_of_day(words: &mut Words<'_>) -> Option<PartOfDay> {
    words.indices().find_map(|index| {
        let (part, last) = part_of_day_at(words, index)?;
        let first = connector_before(words, index, &TIME_CONNECTORS).unwrap_or(index);
        words.read_words(PieceKind::Time, first, last);
        Some(part)
    })
}

/// The part of a day whose words start at `index`, and where they end.
fn part_of_day_at(words: &Words<'_>, index: usize) -> Option<(PartOfDay, usize)> {
    let ahead = words.unread_from(index);
    let word = ahead.first()?;
    let part_in = |at: usize| ahead.get(at).and_then(|word| Part::from_word(word.bare()));
    let is_night = |part: &Part| *part == Part::Night;
    if word.bare().eq_ignore_ascii_case("tonight") {
        let night = PartOfDay {
            part: Part::Night,
            is_today: true,
        };
        return (!names::is_in_name(words, index, index)).then_some((night, index));
    }
    if word.is("this") {
        // "this night" is no way to say tonight.
        let part = part_in(1).filter(|part| !is_night(part))?;
        return Some((PartOfDay { part, is_today: true }, index + 1));
    }
    // "at 4 in the morning", "at 10 at night".
    let in_the = part_in(2).filter(|_| word.is("in") && ahead.get(1).is_some_and(|the| the.is("the")));
    let at_night = part_in(1).filter(|part| word.is("at") && is_night(part));
    if let Some((part, last)) = in_the
        .map(|part| (part, index + 2))
        .or(at_night.map(|part| (part, index + 1)))
        .filter(|_| ends_a_clock(words, index))
    {
        return Some((PartOfDay { part, is_today: false }, last));
    }
    let part = part_in(0)?;
    let day = index.checked_sub(1).filter(|before| {
        let is_every_day = words.is_read_as(*before, PieceKind::Repeat) && words.is_one_of(*before, &["weekday", "weekend"]);
        is_every_day || words.get(*before).is_some_and(|day| is_day_name(day.text))
    })?;
    (!names::is_in_name(words, day, index)).then_some((PartOfDay { part, is_today: false }, index))
}

/// Whether a clock ends just before `index`. A bare number is one only after a
/// word that introduces a time: "room 4 in the morning" has none.
fn ends_a_clock(words: &Words<'_>, index: usize) -> bool {
    let Some(before) = index.checked_sub(1) else {
        return false;
    };
    words.unread(before).is_some_and(|word| {
        let is_bare = word.text.chars().all(|c| c.is_ascii_digit());
        clock::is_last_word(word.text) && (!is_bare || words.follows(before, &["at", "by", "from", "around", "to"]))
    })
}

/// The first clock time or range. A second stays in the title.
fn read_clock(words: &mut Words<'_>, beside: Option<PartOfDay>, today: Date) -> Option<Clock> {
    let part = beside.map(|beside| beside.part).or_else(|| part_meant(words));
    let is_today = beside.is_some_and(|beside| beside.is_today);
    words.indices().find_map(|index| {
        let (clock, first, to) = clock_at(words, index, part, today)?;
        // "tonight" has its own time; one beside another day is that day's.
        let is_other_days = is_today && (is_day_at(words, first.checked_sub(1)) || is_day_at(words, Some(words.last_before(to) + 1)));
        if is_other_days {
            return None;
        }
        words.read_to(PieceKind::Time, first, to);
        Some(clock)
    })
}

/// The half of the day what is planned is in: a dinner at 7 is in the evening,
/// and nobody wakes up at 18:00. Only what the line starts with says so: "book
/// the gig at 10" is a call to make.
fn part_meant(words: &Words<'_>) -> Option<Part> {
    let gets_up = words.is_one_of(0, &["get"]) && words.is_one_of(1, &["up"]);
    if gets_up || words.is_one_of(0, &["wake", "alarm", "breakfast"]) {
        return Some(Part::Morning);
    }
    let is_evening = words.is_one_of(0, &["dinner", "supper", "drinks", "gig", "concert"]);
    is_evening.then_some(Part::Afternoon)
}

/// The clock whose words start at `index`: with the word that introduces it,
/// where its piece starts and ends.
fn clock_at(words: &Words<'_>, index: usize, part: Option<Part>, today: Date) -> Option<(Clock, usize, usize)> {
    let word = words.unread(index)?;
    let text = words.text_from(index);
    if let Some(text) = text.strip_prefix('@').filter(|_| word.text.len() > 1) {
        // "call Ana @3pm" is no context.
        let to = |clock: &Clock| word.from + 1 + clock.bytes;
        let clock = clock::read(text, Setting::Introduced)
            .or_else(|| clock::bare(text, Setting::Introduced).filter(|clock| names::ends_phrase(words, words.last_before(to(clock)))))?;
        return Some((clock, index, to(&clock)));
    }
    // An end is no start, and "the 3pm call" is a call.
    if words.follows(index, &names::ENDS) || words.follows(index, &names::DETERMINERS) {
        return None;
    }
    let connector = connector_before(words, index, &TIME_CONNECTORS);
    let setting = match (part, connector) {
        (Some(part), _) => Setting::Beside(part),
        (None, Some(_)) => Setting::Introduced,
        (None, None) => Setting::Alone,
    };
    let is_after = |connector: &str| connector.len() > 0 && words.connector_before(index, &[connector]).is_some();
    let follows_part = index.checked_sub(1).is_some_and(|before| words.is_read_as(before, PieceKind::Time));
    let last = |clock: &Clock| words.last_before(word.from + clock.bytes);
    let between = is_after("between").then(|| clock::between(text, setting)).flatten();
    let clock = between.or_else(|| clock::read(text, setting)).or_else(|| {
        let takes_bare = is_after("at") || follows_part;
        let bare = clock::bare(text, setting).filter(|_| takes_bare)?;
        names::ends_phrase(words, last(&bare)).then_some(bare)
    })?;
    let last = last(&clock);
    // "tickets for 8pm show" is about the show.
    if is_after("for") && !names::ends_phrase(words, last) {
        return None;
    }
    let first = connector.unwrap_or(index);
    let has_day = is_a_day(words, first.checked_sub(1), today) || is_a_day(words, Some(last + 1), today);
    let is_time = match clock.form {
        Form::Plain => true,
        Form::Pair => !names::is_no_clock(words, index, last, has_day),
        // `midnight` and `noon` are words of names as well.
        Form::Named => {
            let stands_alone = index > 0 && names::ends_phrase(words, last);
            (connector.is_some() || has_day || follows_part || stands_alone) && !names::is_in_name(words, index, last)
        }
    };
    is_time.then_some((clock, first, word.from + clock.bytes))
}

/// The connector just before `index`, when it leaves with what it introduces.
fn connector_before(words: &Words<'_>, index: usize, connectors: &[&str]) -> Option<usize> {
    words.connector_before(index, connectors).filter(|at| !is_a_verbs(words, *at))
}

/// Whether the `by` at `index` is a verb's: "drop by at 3pm".
fn is_a_verbs(words: &Words<'_>, index: usize) -> bool {
    words.is_one_of(index, &["by"]) && words.follows(index, &names::GOES_BY)
}

fn is_day_at(words: &Words<'_>, index: Option<usize>) -> bool {
    index
        .and_then(|index| words.get(index))
        .is_some_and(|word| is_day_name(word.bare()))
}

fn is_a_day(words: &Words<'_>, index: Option<usize>, today: Date) -> bool {
    index
        .and_then(|index| words.get(index))
        .is_some_and(|word| date_token(word.bare(), today).is_some())
}

/// The first length: any after `for`, or beside a time also a plain `1h`.
fn read_length(words: &mut Words<'_>, has_time: bool) -> Option<Duration> {
    words.indices().find_map(|index| {
        let found = length::read(words.text_from(index))?;
        let word = words.get(index)?;
        let to = word.from + found.bytes;
        // "2 hours of parking" and "15 minutes before 8pm" are something else.
        let describes = words.is_one_of(words.last_before(to) + 1, &["of", "before", "after", "past", "to"]);
        // "every 4 hours" says how often, and "in 10 min" when.
        let is_no_length = words.follows(index, &["every", "each", "in", "the", "a", "last", "first"]);
        let follows_time = index.checked_sub(1).is_some_and(|before| words.is_read_as(before, PieceKind::Time));
        let is_said = found.after_for || (has_time && !is_no_length && (follows_time || !found.is_lone_m));
        if describes || !is_said || !found.could_be_minutes() {
            return None;
        }
        words.read_to(PieceKind::Length, index, to);
        Some(found.length)
    })
}

/// Every word with a sigil that no phrase took.
fn read_marks(words: &mut Words<'_>, known: Option<&[(ProjectId, String)]>, draft: &mut Draft) {
    for index in words.all() {
        let Some(word) = words.unread(index) else {
            continue;
        };
        let is_unknown = |name: &str| known.is_some_and(|known| project_called(name, known).is_none());
        if word.bare().strip_prefix('+').is_some_and(is_unknown) {
            continue;
        }
        if let Some(mark) = mark(word.bare()) {
            words.read_words(draft.note(mark), index, index);
        }
    }
}

/// A day among the words, and which of them say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Day {
    date: Date,
    first: usize,
    last: usize,
    said: Said,
}

/// How sure its words are to be a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    /// `next monday`, `dec 20`: they can be nothing else.
    Surely,
    /// One word: `friday`, `sat`, see [`is_meant_as_a_day`].
    InAWord,
    /// `15th`, `may 5`: only where a day goes.
    Loosely,
}

/// The one day the words name: the one a time stands by, else the first. Any
/// other stays in the title.
fn read_day(words: &mut Words<'_>, today: Date) -> Option<Date> {
    let days: Vec<Day> = words
        .indices()
        .filter_map(|index| day_phrase(words, index, today))
        .filter(|day| is_meant_as_a_day(words, day))
        .collect();
    let timed = days.iter().find(|day| stands_by_a_time(words, day.first, day.last));
    let day = *timed.or(days.first())?;
    // "practise monday and wednesday" would lose half of what it says.
    if let Some(date) = first_of_joined(words, &day, today) {
        return Some(date);
    }
    let first = leave_with_connector(words, &day);
    words.read_words(PieceKind::Date, first, day.last);
    Some(day.date)
}

/// The first of several days said together with `day`: "mon, wed and fri".
/// None when it stands for itself.
fn first_of_joined(words: &Words<'_>, day: &Day, today: Date) -> Option<Date> {
    let day_at = |index: usize| {
        let word = words.unread(index).filter(|_| words.indices().contains(&index))?;
        date_token(word.bare(), today)
    };
    let is_joiner = |index: usize| words.unread(index).is_some() && words.is_one_of(index, &names::JOINERS);
    let before = |first: usize| {
        let joined = first.checked_sub(2).filter(|_| is_joiner(first - 1));
        let listed = first
            .checked_sub(1)
            .filter(|at| words.get(*at).is_some_and(|word| word.text.ends_with(',')));
        joined.or(listed).and_then(|at| Some((at, day_at(at)?)))
    };
    let mut earliest = (day.first, day.date);
    while let Some(earlier) = before(earliest.0) {
        earliest = earlier;
    }
    let goes_on = is_joiner(day.last + 1) && day_at(day.last + 2).is_some();
    (goes_on || earliest.0 < day.first).then_some(earliest.1)
}

/// The day whose words start at `index`: `tomorrow`, `the day after tomorrow`,
/// `next monday`, `friday next week`, `this coming friday`, `the end of
/// friday`, `dec 20`, `the 15th`, `2026-12-14`.
fn day_phrase(words: &Words<'_>, index: usize, today: Date) -> Option<Day> {
    let said_at = |at: usize, word: &str| words.unread(at).is_some_and(|it| it.is(word));
    let after_the = index + usize::from(said_at(index, "the"));
    let lead = if said_at(after_the, "end") && said_at(after_the + 1, "of") {
        after_the + 2
    } else if said_at(index, "this") && said_at(index + 1, "coming") {
        index + 2
    } else if said_at(after_the, "next") || said_at(after_the, "day") || words.unread(after_the).is_some_and(|word| has_ending(&word)) {
        after_the
    } else {
        index
    };
    let day = plain_day(words, lead, today)?;
    let said = if lead > index && day.said == Said::InAWord {
        Said::Surely
    } else {
        day.said
    };
    Some(Day { first: index, said, ..day })
}

/// Like [`day_phrase`], without the words that can lead up to one.
fn plain_day(words: &Words<'_>, index: usize, today: Date) -> Option<Day> {
    let ahead = words.unread_from(index);
    let word = ahead.first()?;
    let day = |date: Date, length: usize, said: Said| Day {
        date,
        first: index,
        last: index + length - 1,
        said,
    };
    let is_next_word = |at: usize, text: &str| ahead.get(at).is_some_and(|word| word.bare().eq_ignore_ascii_case(text));
    if word.is("day") && is_next_word(1, "after") && is_next_word(2, "tomorrow") {
        return Some(day(today.plus_days(2)?, 3, Said::Surely));
    }
    let weekday = Weekday::from_word(word.bare());
    if let Some(weekday) = weekday.filter(|_| word.bare() == word.text && is_next_word(1, "next") && is_next_word(2, "week")) {
        let to_monday = 8 - i64::from(today.weekday().number());
        let date = today.plus_days(to_monday + i64::from(weekday.number()) - 1)?;
        return Some(day(date, 3, Said::Surely));
    }
    let next = ahead.get(1).map(Token::bare);
    if let Some(weekday) = next.and_then(Weekday::from_word).filter(|_| word.is("next") || word.is("this")) {
        let date = next_weekday(today, weekday);
        // Nobody calls tomorrow "next friday".
        let is_tomorrow = word.is("next") && date.days_after(today) == 1;
        let date = if is_tomorrow { date.plus_days(7)? } else { date };
        return Some(day(date, 2, Said::Surely));
    }
    if let Some(date) = date_token(word.bare(), today) {
        return Some(day(date, 1, Said::InAWord));
    }
    if has_ending(word) {
        let number = repeat::day_number(word.bare())?;
        let months = (0..12).filter_map(|ahead| {
            let month = i32::from(today.month()) - 1 + ahead;
            Date::new(today.year() + month / 12, u8::try_from(month % 12).ok()? + 1, number)
        });
        let of_a_month = repeat::month_and_day(words.text_from(index)).is_some();
        if !of_a_month {
            return Some(day(first_from(today, months)?, 1, Said::Loosely));
        }
    }
    day_of_a_month(words, index, today)
}

/// `dec 20`, `20 december`, `march 3rd 2027`: the next one, if no year says
/// which.
fn day_of_a_month(words: &Words<'_>, index: usize, today: Date) -> Option<Day> {
    let text = words.text_from(index);
    let (found, rest) = repeat::month_and_day(text).filter(|(_, rest)| words::is_ended(rest))?;
    let year = words::next_word(rest).filter(|(year, _)| year.len() == 4 && year.starts_with("20"));
    let year = year.and_then(|(year, rest)| Some((year.parse::<i32>().ok()?, rest)));
    let (date, rest) = match year.filter(|(_, rest)| words::is_ended(rest)) {
        Some((year, rest)) => (Date::new(year, found.month, found.day)?, rest),
        None => {
            // Eight years on there has been a 29th of february.
            let years = (0..=8).filter_map(|ahead| Date::new(today.year() + ahead, found.month, found.day));
            (first_from(today, years)?, rest)
        }
    };
    let to = words.get(index)?.from + (text.len() - rest.len());
    Some(Day {
        date,
        first: index,
        last: words.last_before(to),
        said: if found.is_sure { Said::Surely } else { Said::Loosely },
    })
}

fn first_from(today: Date, mut dates: impl Iterator<Item = Date>) -> Option<Date> {
    dates.find(|date| *date >= today)
}

/// `15th`: a number written as a place in a row.
fn has_ending(word: &Token<'_>) -> bool {
    word.text.starts_with(|c: char| c.is_ascii_digit()) && repeat::day_number(word.bare()).is_some() && repeat::has_ending(word.bare())
}

/// Whether the words of `day` mean it there.
///
/// A short name (`sat`, `sun`, `wed`, `mon`) is as often a word or a name, so
/// it is a day only after `on` or `by`, beside a time, or at the end of the
/// sentence; there not after an article, or "sat by the sun" would be due on
/// Sunday.
fn is_meant_as_a_day(words: &Words<'_>, day: &Day) -> bool {
    let index = day.first;
    let is_timed = stands_by_a_time(words, day.first, day.last);
    match day.said {
        Said::Surely => true,
        Said::Loosely => (is_timed || words.follows(index, &DATE_CONNECTORS)) && names::ends_phrase(words, day.last),
        Said::InAWord if names::is_no_day(words, index) => false,
        Said::InAWord => {
            let is_short = words
                .get(index)
                .is_some_and(|word| Weekday::from_word(word.bare()).is_some() && word.bare().len() < "monday".len());
            !is_short
                || words.follows(index, &["on", "by"])
                || is_timed
                || (words.ends_sentence(index) && !words.follows(index, &["the", "a", "an"]))
        }
    }
}

/// Whether a time stands right beside the day from `first` to `last`: `sat
/// 3pm`, `sat night`, `3pm sat`.
fn stands_by_a_time(words: &Words<'_>, first: usize, last: usize) -> bool {
    let is_time = |index: usize| words.is_read_as(index, PieceKind::Time);
    first.checked_sub(1).is_some_and(is_time) || is_time(last + 1)
}

/// Whether the words name a day no pass can read. A time beside one is not
/// today's, so it is better left where it was typed.
fn names_an_unknown_day(words: &Words<'_>) -> bool {
    let is_pair = |word: &str, sign: &[char], is_one: fn(&str) -> bool| {
        word.split_once(sign).is_some_and(|(first, second)| is_one(first) && is_one(second))
    };
    let is_number = |text: &str| (1..=2).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    words.indices().any(|index| {
        let Some(word) = words.unread(index) else {
            return false;
        };
        let spans = ["week", "weekend", "month", "year"];
        // `12/20`, `mon-fri`, `tuesdays`, `next week`, `after friday`.
        is_pair(word.bare(), &['/'], is_number)
            || is_pair(word.bare(), &['-', '–', '/'], |day| Weekday::from_word(day).is_some())
            || repeat::plural_weekday(word.bare()).is_some()
            || (words.is_one_of(index, &["next", "this"]) && words.is_one_of(index + 1, &spans))
            || (words.follows(index, &names::NOT_ON) && is_day_name(word.bare()))
    })
}

/// "Book the booth for Friday" -> "Book the booth": the connector before `day`
/// leaves the title. Gives where the day's piece starts.
fn leave_with_connector(words: &mut Words<'_>, day: &Day) -> usize {
    let connector = words
        .unread_before_marks(day.first)
        .filter(|at| words.is_one_of(*at, &DATE_CONNECTORS) && words.get(*at).is_some_and(|word| word.bare() == word.text))
        .filter(|at| !is_a_verbs(words, *at))
        // Nobody says "on tomorrow": it is the heater that is turned on.
        .filter(|at| !(words.is_one_of(*at, &["on"]) && words.is_one_of(day.last, &["today", "tomorrow", "tmrw"])));
    match connector {
        Some(before) if before + 1 == day.first => before,
        // Something else read in between ("for @studio friday") is its own piece.
        Some(before) => {
            words.leave_out(before, PieceKind::Date);
            day.first
        }
        None => day.first,
    }
}

// ── days ────────────────────────────────────────────────────────────────

/// `at`, once it is known which day it is on.
fn settled(at: At, named: Option<Date>, repeat: Option<&Phrase>, now: DateTime) -> At {
    let is_midnight = at.ends_day && at.time == TimeOfDay::MIDNIGHT;
    let keeps_its_days = repeat.is_some_and(|phrase| phrase.anchor == Anchor::Scheduled);
    if let Some(last_minute) = TimeOfDay::new(23, 59, 0).filter(|_| is_midnight && keeps_its_days && named.is_none()) {
        // The midnight that ends every friday, on a rule that says friday.
        return At {
            time: last_minute,
            ends_day: false,
            ..at
        };
    }
    // "today at 9", said at ten, is nine in the evening.
    let later = TimeOfDay::from_seconds(at.time.seconds_since_midnight() + 43_200);
    let has_passed = named == Some(now.date) && !at.ends_day && at.time <= now.time;
    match later.filter(|later| at.is_open && has_passed && *later > now.time) {
        Some(time) => At { time, ..at },
        None => at,
    }
}

/// The day `at` falls on: the one the words name, else the first of the
/// repeat, else the next time the clock shows it.
fn day_of(at: At, named: Option<Date>, repeat: Option<&Phrase>, now: DateTime) -> Date {
    match (named, repeat) {
        (Some(day), _) if at.ends_day => day_after(day),
        (Some(day), _) => day,
        (None, Some(phrase)) => first_ahead(phrase, at, now),
        (None, None) if at.time > now.time => now.date,
        (None, None) => day_after(now.date),
    }
}

/// The first day of a repeat whose `at` is still ahead: `daily at 9am`, said
/// at ten, starts tomorrow.
fn first_ahead(phrase: &Phrase, at: At, now: DateTime) -> Date {
    // A rule that names its days is held to them, so its midnight starts the
    // day; an interval can begin at the midnight that ends today.
    if at.ends_day && phrase.anchor == Anchor::Completion {
        return day_after(phrase.first);
    }
    if DateTime::new(phrase.first, at.time) > now {
        return phrase.first;
    }
    Rule::parse(&phrase.rule)
        .ok()
        .and_then(|rule| rule.next_after(phrase.first, phrase.first))
        .unwrap_or(phrase.first)
}

fn day_after(day: Date) -> Date {
    day.plus_days(1).unwrap_or(day)
}

/// The next `target`, never today: on a Monday, `monday` is seven days out.
fn next_weekday(today: Date, target: Weekday) -> Date {
    let delta = (i64::from(target.number()) - i64::from(today.weekday().number())).rem_euclid(7);
    let delta = if delta == 0 { 7 } else { delta };
    today.plus_days(delta).unwrap_or(today)
}

#[cfg(test)]
mod tests;
