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
//!    `length`. A second time stays in the title.
//! 3. Each word with a sigil: `#tag`, `@context`, `[[Project]]`, `+project`,
//!    `!priority`, `~estimate`.
//! 4. **The day**: `next <day>`, `this <weekday>`, a date word or
//!    `YYYY-MM-DD`. It is the one beside the time ("move friday's call to
//!    monday 3pm"), else the first; a second stays in the title. A short name
//!    is often a word (`sat by the sun`), so where it can stand is narrower,
//!    see `is_meant_as_a_day`.
//! 5. What is left is the title. Punctuation after something read stays only
//!    where the sentence goes on.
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
mod repeat;
mod words;

use clock::{Clock, Half, Setting};
use words::{Token, Words};

/// Words that only introduce a date ("for Friday", "by tomorrow"), so they
/// leave the title along with the date they introduced.
const DATE_CONNECTORS: [&str; 6] = ["for", "on", "by", "due", "until", "before"];

/// Words that only introduce a time ("at 3pm", "from 3 to 4pm"): they leave
/// with it in the same way, and so do the ones that introduce a date.
const TIME_CONNECTORS: [&str; 10] = ["at", "from", "by", "@", "around", "for", "on", "due", "until", "before"];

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
    let mut repeat = read_repeat(&mut words, today);
    let times = read_times(&mut words, today);
    let mut draft = Draft {
        at: times.at.map(|at| at.time),
        length: times.length,
        range: times.is_range,
        ..Draft::default()
    };
    read_marks(&mut words, known, &mut draft);
    // A date typed always wins over the start a recurrence implies.
    let named = read_day(&mut words, today).or(times.is_today.then_some(today));
    let first = repeat.as_ref().map(|phrase| phrase.first);
    draft.due = match times.at {
        Some(at) => Some(day_of(at, named, repeat.as_ref(), now)),
        None => named.or(first),
    };
    if let (None, Some(phrase), Some(due)) = (named, &mut repeat, draft.due) {
        phrase.first = due;
    }
    if draft.at.is_none() {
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

/// The first repeat, and its end when one is said. A second stays in the title.
fn read_repeat(words: &mut Words<'_>, today: Date) -> Option<Phrase> {
    let mut phrase = words.indices().find_map(|index| {
        let (phrase, bytes) = repeat::read(words.text_from(index), today)?;
        let word = words.get(index)?;
        words.read_to(PieceKind::Repeat, index, word.from + bytes);
        Some(phrase)
    })?;
    if let Some(last) = read_until(words, phrase.first, today) {
        let last = last.to_string().replace('-', "");
        phrase.rule = format!("{};UNTIL={last}", phrase.rule);
    }
    Some(phrase)
}

/// `until friday`, beside a repeat its last day. An end before its `first` day
/// would leave nothing to repeat, so that is left for the passes after.
fn read_until(words: &mut Words<'_>, first: Date, today: Date) -> Option<Date> {
    words.indices().find_map(|index| {
        words.unread_from(index).first().filter(|word| word.is("until"))?;
        let day = day_phrase(words, index + 1, today).filter(|day| day.date >= first)?;
        words.read_words(PieceKind::Repeat, index, day.last);
        Some(day.date)
    })
}

/// What the words say of the time in the day.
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
    /// `midnight`: 00:00 at the end of the day it is named with.
    ends_day: bool,
}

/// A part of a day: when it starts, and whether its words say it is today's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PartOfDay {
    start: TimeOfDay,
    is_today: bool,
}

/// A clock is more exact than a part of the day, so "tonight at 7pm" is at
/// seven, and `tonight` says which day.
fn read_times(words: &mut Words<'_>, today: Date) -> Times {
    let part = read_part_of_day(words);
    let clock = read_clock(words, part.map(|part| Half::of(part.start)), today);
    let at = match (clock, part) {
        (Some(clock), _) => Some(At {
            time: clock.time,
            ends_day: clock.ends_day,
        }),
        (None, Some(part)) => Some(At {
            time: part.start,
            ends_day: false,
        }),
        (None, None) => None,
    };
    let range = clock.and_then(|clock| clock.length);
    Times {
        at,
        is_today: part.is_some_and(|part| part.is_today),
        length: range.or_else(|| read_length(words, at)),
        is_range: range.is_some(),
    }
}

/// `tonight`, `this evening`, and the second word of `tomorrow morning` and
/// `friday night`: the day itself is left for the passes that read days.
fn read_part_of_day(words: &mut Words<'_>) -> Option<PartOfDay> {
    words.indices().find_map(|index| {
        let (part, last) = part_of_day_at(words, index)?;
        let first = words.connector_before(index, &TIME_CONNECTORS).unwrap_or(index);
        words.read_words(PieceKind::Time, first, last);
        Some(part)
    })
}

/// The part of a day whose words start at `index`, and where they end.
fn part_of_day_at(words: &Words<'_>, index: usize) -> Option<(PartOfDay, usize)> {
    let ahead = words.unread_from(index);
    let word = ahead.first()?;
    if word.bare().eq_ignore_ascii_case("tonight") {
        let start = clock::part_of_day("night")?;
        return Some((PartOfDay { start, is_today: true }, index));
    }
    if word.is("this") {
        // "this night" is no way to say tonight.
        let part = ahead.get(1)?.bare();
        let start = clock::part_of_day(part).filter(|_| !part.eq_ignore_ascii_case("night"))?;
        return Some((PartOfDay { start, is_today: true }, index + 1));
    }
    let start = clock::part_of_day(word.bare())?;
    let follows_a_day = words.before(index).is_some_and(|day| is_day_name(day.text));
    follows_a_day.then_some((PartOfDay { start, is_today: false }, index))
}

/// The first clock time or range. A second stays in the title.
fn read_clock(words: &mut Words<'_>, beside: Option<Half>, today: Date) -> Option<Clock> {
    words.indices().find_map(|index| {
        let connector = words.connector_before(index, &TIME_CONNECTORS);
        let setting = match (beside, connector) {
            (Some(half), _) => Setting::Beside(half),
            (None, Some(_)) => Setting::Introduced,
            (None, None) => Setting::Alone,
        };
        let clock = clock::read(words.text_from(index), setting).or_else(|| hour_after_at(words, index, setting, today))?;
        let word = words.get(index)?;
        words.read_to(PieceKind::Time, connector.unwrap_or(index), word.from + clock.bytes);
        Some(clock)
    })
}

/// `at 3`: only after `at` is a bare number an hour, and not when the next
/// word says it counts or names something (`at 3 Main Street`, `at 5 kHz`).
fn hour_after_at(words: &Words<'_>, index: usize, setting: Setting, today: Date) -> Option<Clock> {
    words.connector_before(index, &["at"])?;
    let hour = clock::bare_hour(words.text_from(index), setting)?;
    let is_name = match words.unread_from(index) {
        [number, next, ..] => number.bare() == number.text && has_capital(next, today),
        _ => false,
    };
    (!is_name).then_some(hour)
}

/// Whether a word has a capital that makes it a name or a unit. A day has one
/// too (`at 3 Friday`) and is neither.
fn has_capital(word: &Token<'_>, today: Date) -> bool {
    let is_day = word.is("next") || word.is("this") || date_token(word.bare(), today).is_some();
    word.text.starts_with(char::is_alphabetic) && word.text.chars().any(char::is_uppercase) && !is_day
}

/// The first length: any after `for`, or beside a time also a plain `1h`.
fn read_length(words: &mut Words<'_>, at: Option<At>) -> Option<Duration> {
    words.indices().find_map(|index| {
        let found = length::read(words.text_from(index))?;
        // "every 4 hours" says how often, not how long.
        let is_how_often = words.before(index).is_some_and(|word| word.is("every"));
        if !found.after_for && (at.is_none() || is_how_often) {
            return None;
        }
        let word = words.get(index)?;
        words.read_to(PieceKind::Length, index, word.from + found.bytes);
        Some(found.length)
    })
}

/// Every word with a sigil that no phrase took.
fn read_marks(words: &mut Words<'_>, known: Option<&[(ProjectId, String)]>, draft: &mut Draft) {
    for index in words.indices() {
        let Some(word) = words.unread_from(index).first().copied() else {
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
}

/// The one day the words name: the one a time stands by, else the first. Any
/// other stays in the title.
fn read_day(words: &mut Words<'_>, today: Date) -> Option<Date> {
    let days: Vec<Day> = words
        .indices()
        .filter_map(|index| day_phrase(words, index, today))
        .filter(|day| day.first < day.last || is_meant_as_a_day(words, day.first))
        .collect();
    let timed = days.iter().find(|day| stands_by_a_time(words, day.first, day.last));
    let day = *timed.or(days.first())?;
    let first = leave_with_connector(words, day.first);
    words.read_words(PieceKind::Date, first, day.last);
    Some(day.date)
}

/// The day whose words start at `index`: `next monday`, `this friday`,
/// `tomorrow`, `2026-12-14`.
fn day_phrase(words: &Words<'_>, index: usize, today: Date) -> Option<Day> {
    let ahead = words.unread_from(index);
    let word = ahead.first()?;
    let next = ahead.get(1).map(Token::bare).filter(|next| {
        let is_weekday = Weekday::from_word(next).is_some();
        word.is("next") || (word.is("this") && is_weekday)
    });
    if let Some(date) = next.and_then(|next| date_token(next, today)) {
        return Some(Day {
            date,
            first: index,
            last: index + 1,
        });
    }
    let date = date_token(word.bare(), today)?;
    Some(Day {
        date,
        first: index,
        last: index,
    })
}

/// Whether the day word at `index` is one. A short name (`sat`, `sun`, `wed`,
/// `mon`) is as often a word or a name, so it is a day only after `on` or
/// `by`, beside a time, or at the end of the sentence; there not after an
/// article, or "sat by the sun" would be due on Sunday.
fn is_meant_as_a_day(words: &Words<'_>, index: usize) -> bool {
    let is_short = words
        .get(index)
        .is_some_and(|word| Weekday::from_word(word.bare()).is_some() && word.bare().len() < "monday".len());
    let follows = |before: &[&str]| words.before(index).is_some_and(|word| before.iter().any(|it| word.is(it)));
    !is_short
        || follows(&["on", "by"])
        || stands_by_a_time(words, index, index)
        || (words.ends_sentence(index) && !follows(&["the", "a", "an"]))
}

/// Whether a time stands right beside the day from `first` to `last`: `sat
/// 3pm`, `sat night`, `3pm sat`. Not one that says its own day, like `tonight`.
fn stands_by_a_time(words: &Words<'_>, first: usize, last: usize) -> bool {
    let time_at = |index: usize| words.get(index).filter(|_| words.is_read_as(index, PieceKind::Time));
    let is_tonight = |word: &Token<'_>| word.bare().eq_ignore_ascii_case("tonight");
    let before = first.checked_sub(1).and_then(time_at);
    let after = time_at(last + 1);
    before.is_some_and(|word| !is_tonight(&word) && clock::part_of_day(word.bare()).is_none())
        || after.is_some_and(|word| !is_tonight(&word) && !word.is("this"))
}

/// "Book the booth for Friday" -> "Book the booth": the connector before the
/// date at `index` leaves the title. Gives where the date's piece starts.
fn leave_with_connector(words: &mut Words<'_>, index: usize) -> usize {
    let is_connector = |word: Token<'_>| DATE_CONNECTORS.iter().any(|connector| word.is(connector));
    let connector = words.unread_before(index).filter(|at| words.get(*at).is_some_and(is_connector));
    match connector {
        Some(before) if before + 1 == index => before,
        // Something else read in between ("for @studio friday") is its own piece.
        Some(before) => {
            words.leave_out(before, PieceKind::Date);
            index
        }
        None => index,
    }
}

// ── days ────────────────────────────────────────────────────────────────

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
