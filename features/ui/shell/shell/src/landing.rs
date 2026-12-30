//! Where the words of a quick capture go, and what was read in them: pure,
//! so the surface only draws it.
//!
//! The rule a person can rely on: plain words are a thought for the inbox;
//! words with anything a to-do has (a day, a time, a project, a priority)
//! are that to-do, on that day, at that time; words with a from-to
//! (`12:30-13:30`) are an event. What it will be is said while typing, and
//! one tap changes it.

use capture_parser::{Draft, Piece, PieceKind, infer_project, parse_known};
use event::{Event, EventAction};
use kit::format::{clock12, date_short, duration_short, weekday_short};
use people::Creator;
use project::{App, ProjectAction, ProjectId};
use time::{Date, DateTime, Duration, TimeOfDay, When, Zone, Zoned, Zones};
use todo::{Todo, TodoAction};

/// How long an event is when only its start was said.
const EVENT_LENGTH: Duration = Duration(3600);

/// What the words become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// A thought, kept as it was typed until it is processed.
    #[default]
    Inbox,
    Todo,
    Event,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Inbox, Kind::Todo, Kind::Event];

    /// Its name on the switch.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Inbox => "Inbox",
            Kind::Todo => "To-do",
            Kind::Event => "Event",
        }
    }

    /// What the button that makes it says.
    pub fn verb(self) -> &'static str {
        match self {
            Kind::Inbox => "Capture",
            Kind::Todo => "Add to-do",
            Kind::Event => "Add event",
        }
    }
}

/// What was read in the words.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The first line, read.
    pub draft: Draft,
    /// The first line, as typed: what the pieces point into.
    line: String,
    /// Every line after it, as typed.
    pub notes: String,
    /// The wall clock it was read by.
    now: DateTime,
}

/// Read `words` by the wall clock `now`: the first line says what it is, the
/// rest is notes. A `+word` files only under one of `projects`, so "dinner
/// with Ana +Sam" stays what it says; a new project is asked for by its full
/// `[[name]]`, which the list under the words writes.
pub fn read(words: &str, now: DateTime, projects: &[(ProjectId, String)]) -> Reading {
    let words = words.trim_start();
    let (first, rest) = words.split_once('\n').unwrap_or((words, ""));
    Reading {
        draft: parse_known(first, now, projects),
        line: first.to_string(),
        notes: rest.trim().to_string(),
        now,
    }
}

/// Everything beyond the words that making something of them needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Making {
    pub now: Zoned,
    pub me: Creator,
    /// The projects there are.
    pub projects: Vec<(ProjectId, String)>,
}

impl Reading {
    /// What the words are when nobody says otherwise.
    pub fn kind(&self) -> Kind {
        if self.draft.range {
            Kind::Event
        } else if self.draft.at.is_some() || self.draft.is_more_than_words() {
            Kind::Todo
        } else {
            Kind::Inbox
        }
    }

    /// The day the words are about: the one they name, else today.
    pub fn day(&self) -> Date {
        self.draft.due.unwrap_or(self.now.date)
    }

    /// The first project named that does not exist yet.
    pub fn new_project<'a>(&'a self, projects: &[(ProjectId, String)]) -> Option<&'a str> {
        let named = self.draft.projects.first()?;
        let there_is = infer_project(std::slice::from_ref(named), projects).is_some();
        (!named.trim().is_empty() && !there_is).then_some(named.trim())
    }

    /// What makes the new project the words name, under `id`.
    pub fn make_project(&self, id: &ProjectId, making: &Making) -> Option<(App, ProjectAction)> {
        self.new_project(&making.projects).map(|name| {
            (
                App::Task,
                ProjectAction::Create {
                    id: id.clone(),
                    name: name.to_string(),
                    kind: String::new(),
                    created: making.now.instant.0.saturating_mul(1000),
                },
            )
        })
    }

    /// The to-do the words are: on its day, and in the calendar at its time
    /// when one was said.
    pub fn todo(&self, id: &str, making: &Making, zones: &impl Zones) -> Todo {
        let mut todo = self.draft.todo(id, making.now.instant, making.me.clone(), &making.projects);
        todo.notes.clone_from(&self.notes);
        todo.placed = self.draft.placed(self.now.date, &making.now.zone, zones);
        todo
    }

    /// When the event is: from its time for its length (an hour when none
    /// was said); all day when the words name a day and no time; the next
    /// full hour when they name neither.
    pub fn when(&self, zone: &Zone, zones: &impl Zones) -> Option<When> {
        let day = self.day();
        let start = match self.draft.at {
            Some(at) => DateTime::new(day, at),
            None if self.draft.due.is_some() => return Some(When::all_day(day)),
            None => next_hour(self.now)?,
        };
        let length = self.draft.length.or(self.draft.estimate).unwrap_or(EVENT_LENGTH);
        let start = zones.resolve(zone, start)?.chosen();
        let end = start.instant.plus(length.clamped());
        When::timed(start, zones.zoned(zone, end)?)
    }

    /// What an event is called: its words, with the marks only a to-do has
    /// (`#gear`, `@home`, `!high`) left as typed, so nothing typed is lost.
    fn event_title(&self) -> String {
        let marks = self
            .draft
            .pieces
            .iter()
            .filter(|piece| !holds(Kind::Event, piece.kind))
            .filter_map(|piece| self.line.get(piece.from..piece.to))
            .map(str::trim);
        std::iter::once(self.draft.title.as_str())
            .chain(marks)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The event the words are.
    pub fn event(&self, id: &str, making: &Making, zones: &impl Zones) -> Option<Event> {
        let mut event = Event::new(id, &self.event_title(), self.when(&making.now.zone, zones)?);
        event.notes.clone_from(&self.notes);
        event.recurrence = self.draft.repeat.as_ref().map(|phrase| event::Recurrence::new(&phrase.rule));
        Some(event)
    }

    /// When an event will be, where the words do not say it all.
    pub fn assumed(&self, kind: Kind) -> Option<String> {
        if kind != Kind::Event || self.draft.at.is_some() {
            return None;
        }
        match self.draft.due {
            Some(_) => Some("All day".to_string()),
            None => next_hour(self.now).map(|at| format!("{}, {}", day_words(at.date, self.now.date), clock(at.time))),
        }
    }

    /// What was read that a `kind` holds, piece by piece, in the order it
    /// stands in the words. A thought is kept as typed: nothing is read.
    pub fn chips(&self, kind: Kind, projects: &[(ProjectId, String)]) -> Vec<Chip> {
        let dated = self.draft.pieces.iter().any(|piece| piece.kind == PieceKind::Date);
        let new = self.new_project(projects);
        self.draft
            .pieces
            .iter()
            .filter(|piece| holds(kind, piece.kind))
            .filter_map(|piece| {
                let words = self.words_for(piece, dated)?;
                Some(Chip {
                    kind: piece.kind,
                    new: piece.kind == PieceKind::Project && new == Some(words.as_str()),
                    words,
                    from: piece.from,
                    to: piece.to,
                })
            })
            .collect()
    }

    fn words_for(&self, piece: &Piece, dated: bool) -> Option<String> {
        let draft = &self.draft;
        Some(match piece.kind {
            PieceKind::Date => day_words(draft.due?, self.now.date),
            PieceKind::Time => {
                let at = clock(draft.at?);
                let time = match (draft.range, draft.length) {
                    (true, Some(length)) => format!("{at} - {}", clock(later(draft.at?, length))),
                    _ => at,
                };
                if dated {
                    time
                } else {
                    format!("{}, {time}", day_words(self.day(), self.now.date))
                }
            }
            PieceKind::Length => minutes_words(draft.length?),
            PieceKind::Estimate => minutes_words(draft.estimate?),
            PieceKind::Repeat => {
                let rule = &draft.repeat.as_ref()?.rule;
                time::Rule::parse(rule).map_or_else(|_| rule.clone(), |rule| format!("Repeats {}", rule.describe()))
            }
            PieceKind::Priority => match draft.priority? {
                todo::Priority::Critical => "Critical",
                todo::Priority::High => "High",
                todo::Priority::Normal => "Normal",
                todo::Priority::Low => "Low",
                todo::Priority::None => "No priority",
            }
            .to_string(),
            PieceKind::Tag | PieceKind::Context => self.line.get(piece.from..piece.to)?.trim().to_string(),
            PieceKind::Project => {
                let typed = self.line.get(piece.from..piece.to)?.trim();
                typed.trim_start_matches(['+', '[']).trim_end_matches(']').trim().to_string()
            }
        })
    }
}

/// Whether what the words become has a place for `piece`.
fn holds(kind: Kind, piece: PieceKind) -> bool {
    match kind {
        Kind::Inbox => false,
        Kind::Todo => true,
        Kind::Event => matches!(
            piece,
            PieceKind::Date | PieceKind::Time | PieceKind::Length | PieceKind::Estimate | PieceKind::Repeat
        ),
    }
}

/// One thing that was read, drawn under the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub kind: PieceKind,
    /// How it is said: `Tomorrow`, `3 PM`, `#gear`.
    pub words: String,
    /// A project that will be made.
    pub new: bool,
    /// Where it stands in the first line, in bytes.
    pub from: usize,
    pub to: usize,
}

/// `words` in runs, each with whether something was read there; joined they
/// are `words` again. The pieces stand in the first line without the blanks
/// before it, as [`Chip`] counts.
pub fn marked<'a>(words: &'a str, read: &[Chip]) -> Vec<(&'a str, bool)> {
    let start = words.len() - words.trim_start().len();
    let mut pieces: Vec<(usize, usize)> = read.iter().map(|chip| (start + chip.from, start + chip.to)).collect();
    pieces.sort_unstable();
    let (mut runs, mut at) = (Vec::new(), 0);
    for (from, to) in pieces {
        if from < at {
            continue;
        }
        let (Some(before), Some(piece)) = (words.get(at..from), words.get(from..to)) else {
            continue;
        };
        runs.extend([(before, false), (piece, true)]);
        at = to;
    }
    runs.push((&words[at..], false));
    runs.retain(|(run, _)| !run.is_empty());
    runs
}

/// `words` without the piece at `from..to` of its first line: a tap on a
/// chip says "no, not that". Out of bounds changes nothing.
pub fn without(words: &str, from: usize, to: usize) -> String {
    let words = words.trim_start();
    match (words.get(..from), words.get(to..)) {
        (Some(""), Some(after)) => after.trim_start().to_string(),
        (Some(before), Some(after)) => {
            let gap = if after.is_empty() || after.starts_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            format!("{}{gap}{after}", before.trim_end())
        }
        _ => words.to_string(),
    }
}

/// `words` with `more` said at the end of the first line, where it is read.
pub fn with_more(words: &str, more: &str) -> String {
    let (line, notes) = first_line(words);
    let line = line.trim_end();
    let gap = if line.is_empty() { "" } else { " " };
    let end = if notes.is_empty() { " " } else { "" };
    format!("{line}{gap}{more}{end}{notes}")
}

/// The name being typed at the end of the words, for the list under them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asking {
    /// `#ge`
    Tag(String),
    /// `@ho`
    Context(String),
    /// `+spr` or `[[spr`
    Project(String),
}

/// The first line, and what follows it with its line break.
fn first_line(words: &str) -> (&str, &str) {
    words.split_at(words.find('\n').unwrap_or(words.len()))
}

/// What the end of the first line is asking for, when it is a name begun
/// and not finished (no space after it).
pub fn asking(words: &str) -> Option<Asking> {
    let (line, _) = first_line(words);
    if let Some(at) = open_bracket(line) {
        return Some(Asking::Project(line[at + 2..].to_string()));
    }
    let word = line.rsplit(char::is_whitespace).next()?;
    let rest = |mark: char| word.strip_prefix(mark).map(str::to_string);
    rest('#')
        .map(Asking::Tag)
        .or_else(|| rest('@').map(Asking::Context))
        .or_else(|| rest('+').map(Asking::Project))
}

/// Where a `[[` begun and not closed stands in `line`.
fn open_bracket(line: &str) -> Option<usize> {
    line.rfind("[[").filter(|at| !line[*at..].contains("]]"))
}

/// The names of `known` that answer `asked`: those that start with it first,
/// then those that hold it, at most six. None once a name is typed in full,
/// so Enter then makes the thing instead of finishing the word.
pub fn answers(asked: &str, known: &[String]) -> Vec<String> {
    let asked = asked.trim().to_lowercase();
    if known.iter().any(|name| name.to_lowercase() == asked) {
        return Vec::new();
    }
    let mut found: Vec<&String> = known.iter().filter(|name| name.to_lowercase().contains(&asked)).collect();
    found.sort_by_key(|name| (!name.to_lowercase().starts_with(&asked), name.to_lowercase()));
    found.dedup();
    found.into_iter().take(6).cloned().collect()
}

/// One line of the list under the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    /// There is no project of this name: picking it asks for one.
    pub new: bool,
}

/// What to offer for a project begun as `asked`: those there are, then a new
/// one of that name when none is called that.
pub fn project_offers(asked: &str, known: &[(ProjectId, String)]) -> Vec<Offer> {
    let names: Vec<String> = known.iter().map(|(_, name)| name.clone()).collect();
    let mut offers: Vec<Offer> = answers(asked, &names).into_iter().map(|name| Offer { name, new: false }).collect();
    let asked = asked.trim();
    if !asked.is_empty() && infer_project(&[asked.to_string()], known).is_none() {
        offers.push(Offer {
            name: asked.to_string(),
            new: true,
        });
    }
    offers
}

/// Which offer Enter takes, given the one moved to with the arrows: the first
/// there is; never a new project nobody moved to, so "Ana +Sam" and Enter is
/// just sent.
pub fn chosen(moved_to: Option<usize>, offers: &[Offer]) -> Option<usize> {
    let last = offers.len().checked_sub(1)?;
    moved_to.map(|at| at.min(last)).or_else(|| (!offers[0].new).then_some(0))
}

/// The offer the arrows go to from `at`, around the ends.
pub fn stepped(at: Option<usize>, by: isize, count: usize) -> Option<usize> {
    let count = isize::try_from(count).ok().filter(|count| *count > 0)?;
    let from = at.and_then(|at| isize::try_from(at).ok()).unwrap_or(if by > 0 { -1 } else { 0 });
    usize::try_from((from + by).rem_euclid(count)).ok()
}

/// `words` with the name being typed finished as `offer`, and a space so
/// typing goes on.
pub fn answered(words: &str, offer: &Offer) -> String {
    let (line, notes) = first_line(words);
    let Some(asked) = asking(line) else {
        return words.to_string();
    };
    let word = line.rsplit(char::is_whitespace).next().unwrap_or_default();
    let before = &line[..open_bracket(line).unwrap_or(line.len() - word.len())];
    let name = &offer.name;
    let said = match asked {
        Asking::Tag(_) => format!("#{name}"),
        Asking::Context(_) => format!("@{name}"),
        Asking::Project(_) if !offer.new && name.chars().all(char::is_alphanumeric) => format!("+{name}"),
        Asking::Project(_) => format!("[[{name}]]"),
    };
    format!("{before}{said} {notes}")
}

/// `words` with a name begun at the end of the first line: `mark` is `#`,
/// `@` or `+`, and the list of names answers it.
pub fn begun(words: &str, mark: char) -> String {
    let (line, notes) = first_line(words);
    let line = line.trim_end();
    let gap = if line.is_empty() { "" } else { " " };
    format!("{line}{gap}{mark}{notes}")
}

/// What the toast says was made: its title, and when it is.
pub fn said(kind: Kind, reading: &Reading) -> (&'static str, Option<String>) {
    let title = reading.draft.title.clone();
    let day = |at: Date| day_words(at, reading.now.date);
    let time = reading.draft.at.map(clock);
    match kind {
        Kind::Inbox => ("In your inbox", None),
        Kind::Todo => (
            "To-do added",
            Some(match (reading.draft.due, time) {
                (_, Some(time)) => format!("{title} · {}, {time}", day(reading.day())),
                (Some(due), None) => format!("{title} · {}", day(due)),
                (None, None) => title,
            }),
        ),
        Kind::Event => (
            "Event added",
            Some(match time {
                Some(time) => format!("{title} · {}, {time}", day(reading.day())),
                None => format!("{title} · {}", day(reading.day())),
            }),
        ),
    }
}

/// What taking a to-do or an event back does.
pub fn take_back(kind: Kind, id: &str) -> Option<Back> {
    match kind {
        Kind::Inbox => None,
        Kind::Todo => Some(Back::Todo(Box::new(TodoAction::Delete {
            id: todo::TodoId(id.to_string()),
        }))),
        Kind::Event => Some(Back::Event(Box::new(EventAction::Delete {
            id: event::EventId(id.to_string()),
            scope: event::Scope::All,
            occurrence: None,
        }))),
    }
}

/// The action that takes something back, for the service it is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Back {
    Todo(Box<TodoAction>),
    Event(Box<EventAction>),
}

/// A day as a person says it: Today, Tomorrow, a weekday within the week,
/// else the date.
pub fn day_words(day: Date, today: Date) -> String {
    match day.days_after(today) {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        -1 => "Yesterday".to_string(),
        2..=6 => format!("{} {}", weekday_short(day.weekday()), date_short(day)),
        _ if day.year() == today.year() => date_short(day),
        _ => format!("{} {}", date_short(day), day.year()),
    }
}

fn clock(at: TimeOfDay) -> String {
    clock12(u16::from(at.hour()) * 60 + u16::from(at.minute()))
}

fn later(at: TimeOfDay, length: Duration) -> TimeOfDay {
    let seconds = i64::from(at.seconds_since_midnight()) + length.as_seconds();
    u32::try_from(seconds.rem_euclid(86_400))
        .ok()
        .and_then(TimeOfDay::from_seconds)
        .unwrap_or(at)
}

fn minutes_words(length: Duration) -> String {
    duration_short(u32::try_from(length.as_seconds() / 60).unwrap_or(0))
}

fn next_hour(now: DateTime) -> Option<DateTime> {
    DateTime::from_wall_seconds((now.wall_seconds().div_euclid(3600) + 1) * 3600)
}

#[cfg(test)]
mod tests {
    use time::{FixedZones, Instant, Offset};

    use super::*;

    /// Tuesday 29 December 2026, 10:44.
    fn now() -> DateTime {
        DateTime::new(Date::new(2026, 12, 29).expect("a date"), clock_at(10, 44))
    }

    fn clock_at(hour: u8, minute: u8) -> TimeOfDay {
        TimeOfDay::new(hour, minute, 0).expect("a time")
    }

    fn day(month: u8, day: u8) -> Date {
        Date::new(if month == 12 { 2026 } else { 2027 }, month, day).expect("a date")
    }

    fn making() -> Making {
        Making {
            now: Zoned::new(Instant(now().wall_seconds()), Zone::utc(), Offset::UTC),
            me: Creator::new("user:me", "Me"),
            projects: vec![(ProjectId("spring".into()), "Spring concert".into())],
        }
    }

    #[test]
    fn call_the_drummer_tomorrow_3pm_is_a_to_do_tomorrow_at_three() {
        let reading = read("call the drummer tomorrow 3pm", now(), &making().projects);
        assert_eq!(reading.kind(), Kind::Todo);
        let todo = reading.todo("t1", &making(), &FixedZones);
        assert_eq!((todo.title.as_str(), todo.due), ("call the drummer", Some(day(12, 30))));
        let placed = todo.placed.expect("in the calendar");
        assert_eq!(placed.start.local(), DateTime::new(day(12, 30), clock_at(15, 0)));
        assert_eq!(
            said(Kind::Todo, &reading),
            ("To-do added", Some("call the drummer · Tomorrow, 3 PM".to_string()))
        );
    }

    #[test]
    fn a_from_to_is_an_event_at_those_times() {
        let reading = read("lunch with Ana friday 12:30-13:30", now(), &making().projects);
        assert_eq!(reading.kind(), Kind::Event);
        let event = reading.event("e1", &making(), &FixedZones).expect("an event");
        assert_eq!(event.title, "lunch with Ana");
        let When::Timed { start, end } = event.when else { panic!("timed") };
        assert_eq!(start.local(), DateTime::new(day(1, 1), clock_at(12, 30)));
        assert_eq!(end.local(), DateTime::new(day(1, 1), clock_at(13, 30)));
    }

    #[test]
    fn plain_words_stay_a_thought() {
        for words in ["the green one, not the grey one", "", "Recipe\n500 g flour"] {
            assert_eq!(read(words, now(), &making().projects).kind(), Kind::Inbox, "{words}");
        }
    }

    #[test]
    fn the_first_line_is_read_and_the_rest_is_notes() {
        let reading = read(
            "pay the choir tomorrow\nask for a receipt\nfriday is fine too",
            now(),
            &making().projects,
        );
        let todo = reading.todo("t1", &making(), &FixedZones);
        assert_eq!(todo.due, Some(day(12, 30)));
        assert_eq!(todo.notes, "ask for a receipt\nfriday is fine too");
        assert_eq!(todo.placed, None, "no time was said");
    }

    #[test]
    fn an_event_with_a_day_and_no_time_is_all_day_and_with_neither_the_next_hour() {
        let zones = &FixedZones;
        assert_eq!(
            read("picnic friday", now(), &making().projects).when(&Zone::utc(), zones),
            Some(When::all_day(day(1, 1)))
        );
        let When::Timed { start, end } = read("a walk", now(), &making().projects).when(&Zone::utc(), zones).expect("a time") else {
            panic!("timed")
        };
        assert_eq!(start.local(), DateTime::new(day(12, 29), clock_at(11, 0)));
        assert_eq!(end.local(), DateTime::new(day(12, 29), clock_at(12, 0)));
    }

    #[test]
    fn an_event_keeps_the_marks_it_has_no_place_for_in_its_title() {
        let reading = read("rehearsal friday 19:00-21:00 #band @studio", now(), &making().projects);
        let event = reading.event("e1", &making(), &FixedZones).expect("an event");
        assert_eq!(event.title, "rehearsal #band @studio");
    }

    #[test]
    fn an_event_says_when_it_will_be_where_the_words_do_not() {
        assert_eq!(
            read("a walk", now(), &making().projects).assumed(Kind::Event).as_deref(),
            Some("Today, 11 AM")
        );
        assert_eq!(
            read("picnic friday", now(), &making().projects).assumed(Kind::Event).as_deref(),
            Some("All day")
        );
        assert_eq!(read("call at 3pm", now(), &making().projects).assumed(Kind::Event), None);
        assert_eq!(read("a walk", now(), &making().projects).assumed(Kind::Todo), None);
    }

    #[test]
    fn a_project_nobody_has_is_offered_as_new_and_a_known_one_is_not() {
        let making = making();
        let unknown = read("buy strings [[Album]]", now(), &making.projects);
        assert_eq!(unknown.new_project(&making.projects), Some("Album"));
        assert!(unknown.make_project(&ProjectId("p1".into()), &making).is_some());
        let slip = read("dinner with Ana +Sam", now(), &making.projects);
        assert_eq!((slip.new_project(&making.projects), slip.kind()), (None, Kind::Inbox));
        let known = read("buy strings [[spring concert]]", now(), &making.projects);
        assert_eq!(known.new_project(&making.projects), None);
        assert_eq!(known.todo("t1", &making, &FixedZones).project, Some(ProjectId("spring".into())));
    }

    #[test]
    fn a_chip_says_what_was_read_and_a_tap_takes_its_words_out() {
        let words = "call the drummer tomorrow 3pm #phone";
        let reading = read(words, now(), &making().projects);
        let chips = reading.chips(Kind::Todo, &[]);
        assert_eq!(
            chips.iter().map(|chip| chip.words.as_str()).collect::<Vec<_>>(),
            ["Tomorrow", "3 PM", "#phone"]
        );
        assert_eq!(reading.chips(Kind::Event, &[]).len(), 2, "an event has no tags");
        assert_eq!(reading.chips(Kind::Inbox, &[]), [], "a thought is kept as typed");
        assert_eq!(without(words, chips[1].from, chips[1].to), "call the drummer tomorrow #phone");
        assert_eq!(without("tomorrow call", 0, 8), "call");
        assert_eq!(without("abc", 2, 90), "abc", "out of bounds");
    }

    #[test]
    fn what_was_read_is_marked_where_it_stands() {
        let words = "  call the drummer tomorrow 3pm\nabout friday";
        let chips = read(words, now(), &making().projects).chips(Kind::Todo, &[]);
        let runs = marked(words, &chips);
        assert_eq!(runs.iter().map(|(run, _)| *run).collect::<String>(), words, "nothing is lost");
        let read: Vec<&str> = runs.iter().filter(|(_, read)| *read).map(|(run, _)| *run).collect();
        assert_eq!(read, ["tomorrow", "3pm"], "and notes are left alone");
        assert_eq!(marked("", &chips), []);
    }

    #[test]
    fn a_time_alone_says_its_day_too() {
        let words = "call the drummer 9am";
        let chips = read(words, now(), &making().projects).chips(Kind::Todo, &[]);
        assert_eq!(chips[0].words, "Tomorrow, 9 AM", "nine has passed today");
    }

    fn offer(name: &str) -> Offer {
        Offer {
            name: name.into(),
            new: false,
        }
    }

    #[test]
    fn a_name_begun_is_asked_for_and_finished() {
        assert_eq!(asking("buy strings #ge"), Some(Asking::Tag("ge".into())));
        assert_eq!(asking("buy strings @"), Some(Asking::Context(String::new())));
        assert_eq!(asking("buy strings [[spring co"), Some(Asking::Project("spring co".into())));
        assert_eq!(asking("buy strings #gear "), None, "finished");
        assert_eq!(answered("buy #ge", &offer("gear")), "buy #gear ");
        assert_eq!(answered("buy +sp", &offer("Spring concert")), "buy [[Spring concert]] ");
        assert_eq!(answered("buy [[sp", &offer("Album")), "buy +Album ");
        assert_eq!(answered("buy #ge\nabout the van", &offer("gear")), "buy #gear \nabout the van");
        assert_eq!((begun("buy ", '#').as_str(), begun("", '@').as_str()), ("buy #", "@"));
        let known = ["garden", "gear", "big gear"].map(String::from);
        assert_eq!(answers("ge", &known), ["gear", "big gear"]);
        assert!(answers("Gear", &known).is_empty(), "typed in full: Enter makes the to-do");
    }

    #[test]
    fn a_new_project_is_offered_and_never_taken_by_enter_alone() {
        let projects = making().projects;
        let offers = project_offers("Sam", &projects);
        assert_eq!(offers.len(), 1);
        assert!(offers[0].new);
        assert_eq!(chosen(None, &offers), None, "Enter sends the words");
        let moved = stepped(None, 1, offers.len());
        assert_eq!(chosen(moved, &offers), Some(0));
        assert_eq!(answered("dinner with Ana +Sam", &offers[0]), "dinner with Ana [[Sam]] ");
        let offers = project_offers("spr", &projects);
        assert_eq!(chosen(None, &offers), Some(0), "one there is, is taken");
        assert_eq!(
            (stepped(Some(1), 1, 2), stepped(Some(0), -1, 2), stepped(None, -1, 3)),
            (Some(0), Some(1), Some(2))
        );
        assert_eq!(project_offers("Spring concert", &projects), [], "typed in full");
    }

    #[test]
    fn more_goes_to_the_end_of_the_first_line() {
        assert_eq!(with_more("call Ana", "tomorrow"), "call Ana tomorrow ");
        assert_eq!(with_more("call Ana\nabout the van", "tomorrow"), "call Ana tomorrow\nabout the van");
        assert_eq!(with_more("", "today"), "today ");
    }
}
