//! Shaping what a capture becomes: the to-do (or the one waiting on
//! someone, or the event) the card fills in from the words, which the
//! person edits before it is made. All of it plain values.

use std::collections::BTreeSet;

use capture::Capture;
use capture_parser::{Draft, PieceKind};
use event::{Event, Recurrence};
use kit::{
    Environment,
    format::{date_short, duration_short, weekday_short},
};
use people::{Creator, Person};
use process::Outcome;
use project::ProjectId;
use time::{Date, DateTime, Duration, Instant, Rule, TimeOfDay, Weekday, When, Zone, Zones};
use todo::{Placed, Todo};

/// Context names offered as one-tap chips: the person's own (from the
/// to-dos they have), then a few that are always useful, each with its `@`
/// and without repeats.
pub fn context_suggestions(existing: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let context = format!("@{}", raw.trim().trim_start_matches('@').to_ascii_lowercase());
        if context.len() > 1 && !out.contains(&context) {
            out.push(context);
        }
    };
    for context in existing {
        push(context);
    }
    for context in ["errands", "chores", "home", "calls", "computer", "out"] {
        push(context);
    }
    out
}

/// What a capture says it is: what is left of its first line once the marks
/// are read, the day, time and length it names, and the lines after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub title: String,
    pub day: Option<Date>,
    pub at: Option<TimeOfDay>,
    pub length: Option<Duration>,
    /// The lines after the first.
    pub notes: String,
    /// What the first line says that only a to-do has room for (`#gear`,
    /// `@clinic`, `!high`), as typed and not in the title.
    pub marks: String,
    /// Everything the first line said, for a to-do (its tags, contexts,
    /// project, priority and repeat).
    pub draft: Draft,
}

/// Read a capture, **as of the moment it was written** where the person is:
/// "tomorrow" is the day after the thought, and "at 3pm" the next three
/// o'clock from there, whenever it is processed. The one reading behind both
/// forms, so a to-do and an event made from the same words fall on the same
/// day.
///
/// A `+word` is a project only when `known` has one of that name. Any other
/// is a word of the title, so "Buy +milk" keeps its milk. An event has no
/// project, so it is read with none known.
pub fn reading(capture: &Capture, environment: &Environment, known: &[(ProjectId, String)]) -> Said {
    let written = written(capture, environment);
    let words = capture.words.trim();
    let (line, rest) = words.split_once('\n').unwrap_or((words, ""));
    let line = line.trim();
    let draft = capture_parser::parse_known(line, written, known);
    let (title, marks) = if draft.title == "Untitled task" && !line.is_empty() {
        // Nothing but marks and a date: the words themselves, then.
        (line.chars().take(120).collect(), String::new())
    } else {
        (draft.title.clone(), marks(line, &draft))
    };
    Said {
        title,
        day: draft.due,
        at: draft.at,
        length: draft.length.or(draft.estimate),
        notes: rest.trim().to_string(),
        marks,
        draft,
    }
}

/// The tags, contexts, projects and priority of `line`, as typed.
fn marks(line: &str, draft: &Draft) -> String {
    draft
        .pieces
        .iter()
        .filter(|piece| {
            matches!(
                piece.kind,
                PieceKind::Tag | PieceKind::Context | PieceKind::Project | PieceKind::Priority
            )
        })
        .filter_map(|piece| line.get(piece.from..piece.to))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The project a capture is, under the name its first line gives it.
pub fn project_of(words: &str, id: String, now: Instant) -> Outcome {
    let (name, _) = crate::deck::split_title_body(words);
    Outcome::Project {
        id: ProjectId(id),
        name,
        // Projects count in milliseconds, instants in seconds.
        created: now.0.saturating_mul(1000),
    }
}

/// When a capture was written, as the person's wall read it.
fn written(capture: &Capture, environment: &Environment) -> DateTime {
    environment
        .zoned(&environment.zone(), capture.created)
        .map_or_else(|| environment.zoned_now().local(), |at| at.local())
}

/// The to-do a capture's words read as: the first line through the quick-add
/// parser (tags, contexts, `[[project]]`, dates, priority, repeat), the rest
/// of the words as notes, the project resolved against `known` when the line
/// named one, and a slot in the calendar when it named a time. `known` is
/// what the words were read with, see [`reading`].
pub fn draft_todo(said: &Said, id: &str, environment: &Environment, creator: &Creator, known: &[(ProjectId, String)]) -> Todo {
    let mut todo = said.draft.todo(id, environment.now(), creator.clone(), known);
    todo.title.clone_from(&said.title);
    todo.due = said.day;
    todo.estimate = said.length;
    todo.notes.clone_from(&said.notes);
    todo.placed = slot(&todo, said.at, &environment.zone(), environment);
    todo
}

/// How long a slot is when nothing says, as quick-add has it.
const USUAL_SLOT: Duration = Duration(30 * 60);

/// The slot in the calendar a to-do with a time has: on the day it is due,
/// as long as it takes. None without a time, or without a day for it.
fn slot(todo: &Todo, at: Option<TimeOfDay>, zone: &Zone, zones: &impl Zones) -> Option<Placed> {
    Some(Placed {
        start: zones.at_local(zone, DateTime::new(todo.due?, at?))?,
        length: todo.estimate.unwrap_or(USUAL_SLOT),
    })
}

/// A day as a person says it: "Today", "Tomorrow", else "Wed Dec 30".
pub fn day_words(day: Date, today: Date) -> String {
    match day.days_after(today) {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        _ => format!("{} {}", weekday_short(day.weekday()), date_short(day)),
    }
}

/// "Today", "Tomorrow", "Weekend" and "Next week" as dates: the coming
/// Saturday is today, on a Saturday.
pub fn due_choices(today: Date) -> [(&'static str, Date); 4] {
    let to_saturday = (i64::from(Weekday::Saturday.number()) - i64::from(today.weekday().number())).rem_euclid(7);
    let day = |days: i64| today.plus_days(days).unwrap_or(today);
    [
        ("Today", today),
        ("Tomorrow", day(1)),
        ("Weekend", day(to_saturday)),
        ("Next week", day(7)),
    ]
}

/// The "how long" chips, in minutes.
pub const ESTIMATES: [(&str, i64); 5] = [("5m", 5), ("15m", 15), ("30m", 30), ("1h", 60), ("2h", 120)];

/// The length chips to offer: the usual ones, and `said` among them when the
/// words named another ("~45m"), so what was read is seen and can be taken
/// off.
pub fn lengths(usual: &[(&str, i64)], said: Option<i64>) -> Vec<(String, i64)> {
    let mut chips: Vec<(String, i64)> = usual.iter().map(|(label, minutes)| ((*label).to_string(), *minutes)).collect();
    let is_offered = |minutes: i64| usual.iter().any(|(_, have)| *have == minutes);
    if let Some(minutes) = said.filter(|minutes| *minutes > 0 && !is_offered(*minutes)) {
        chips.push((duration_short(u32::try_from(minutes).unwrap_or(u32::MAX)), minutes));
        chips.sort_by_key(|(_, minutes)| *minutes);
    }
    chips
}

/// How many lines `text` takes in its box, for a browser that does not size
/// a box by what is in it: `letters` is about what fits in one line of a
/// phone, `most` where the box begins to scroll.
pub fn rows(text: &str, letters: usize, most: usize) -> usize {
    text.split('\n')
        .map(|line| line.chars().count().div_ceil(letters).max(1))
        .sum::<usize>()
        .min(most)
}

/// The form the card shows for a to-do, filled from the draft.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub todo: Todo,
    /// The time of day on the day it is due, when the words named one.
    pub at: Option<TimeOfDay>,
    /// Who it waits on, for the waiting form.
    pub who: String,
}

impl Shape {
    pub fn new(todo: Todo) -> Shape {
        Shape {
            at: todo.placed.as_ref().map(|placed| placed.start.local().time),
            todo,
            who: String::new(),
        }
    }

    pub fn set_title(&mut self, title: &str) {
        self.todo.title = title.to_string();
    }

    /// A context chip tapped: on becomes off and off becomes on, ignoring
    /// case and the `@`.
    pub fn toggle_context(&mut self, chip: &str) {
        let name = chip.trim_start_matches('@').to_ascii_lowercase();
        let present: Vec<String> = self
            .todo
            .contexts
            .iter()
            .filter(|have| have.trim_start_matches('@').eq_ignore_ascii_case(&name))
            .cloned()
            .collect();
        if present.is_empty() {
            self.todo.contexts.insert(format!("@{name}"));
        } else {
            for have in present {
                self.todo.contexts.remove(&have);
            }
        }
    }

    pub fn has_context(&self, chip: &str) -> bool {
        let name = chip.trim_start_matches('@');
        self.todo
            .contexts
            .iter()
            .any(|have| have.trim_start_matches('@').eq_ignore_ascii_case(name))
    }

    /// A due chip tapped: the same date again clears it.
    pub fn toggle_due(&mut self, date: Date) {
        self.todo.due = if self.todo.due == Some(date) { None } else { Some(date) };
    }

    /// An estimate chip tapped: the same again clears it.
    pub fn toggle_estimate(&mut self, minutes: i64) {
        let chosen = Some(Duration::minutes(minutes));
        self.todo.estimate = if self.todo.estimate == chosen { None } else { chosen };
    }

    /// Give the to-do its slot in the calendar, now that its day, its time
    /// and its length are decided: a slot moves with the day it is due.
    pub fn place(&mut self, zone: &Zone, zones: &impl Zones) {
        self.todo.placed = slot(&self.todo, self.at, zone, zones);
    }

    pub fn can_save(&self) -> bool {
        !self.todo.title.trim().is_empty()
    }

    /// Whether the waiting form can be saved: it needs to know who, too.
    pub fn can_wait(&self) -> bool {
        self.can_save() && Person::named(&self.who).is_ok()
    }

    /// The outcome of saving as a to-do.
    pub fn task(&self) -> Outcome {
        Outcome::Task { todo: self.cleaned() }
    }

    /// The outcome of saving as waiting on someone: needs a name, or the
    /// words of the capture are the only trace of who.
    pub fn waiting(&self, today: Date) -> Option<Outcome> {
        let person = Person::named(self.who.trim()).ok()?;
        Some(Outcome::Waiting {
            todo: self.cleaned(),
            person,
            asked_on: today,
        })
    }

    fn cleaned(&self) -> Todo {
        let mut todo = self.todo.clone();
        todo.title = todo.title.trim().to_string();
        todo.notes = todo.notes.trim().to_string();
        todo
    }
}

/// How long an event the quick form makes lasts, in minutes.
pub const EVENT_LENGTHS: [(&str, i64); 4] = [("30m", 30), ("1h", 60), ("90m", 90), ("2h", 120)];

/// The form the card shows for an event: a title, a day, either all day or a
/// start and a length, a place, notes, and the repeat the words named.
#[derive(Debug, Clone, PartialEq)]
pub struct EventForm {
    pub title: String,
    pub date: Date,
    pub all_day: bool,
    /// Minutes from midnight.
    pub start: u32,
    pub minutes: i64,
    pub place: String,
    pub notes: String,
    /// The rule of a repeat ("every monday"), while it is kept.
    pub repeat: Option<String>,
}

impl EventForm {
    /// What the words said. A day without a time is all day, as a calendar
    /// has it; with neither, it is the next whole hour of `now`. An hour long
    /// unless the words said how long.
    pub fn new(said: &Said, now: DateTime) -> EventForm {
        let next_hour = ((now.time.seconds_since_midnight() / 3600 + 1) * 60).min(23 * 60);
        EventForm {
            // An event has no tags and no contexts: "@clinic" stays in the
            // title, or it would be gone.
            title: format!("{} {}", said.title, said.marks).trim_end().to_string(),
            date: said.day.unwrap_or(now.date),
            all_day: said.day.is_some() && said.at.is_none(),
            start: said.at.map_or(next_hour, |at| at.seconds_since_midnight() / 60),
            minutes: said.length.map_or(60, |length| (length.as_seconds() / 60).max(1)),
            place: String::new(),
            notes: said.notes.clone(),
            repeat: said.draft.repeat.as_ref().map(|phrase| phrase.rule.clone()),
        }
    }

    pub fn can_save(&self) -> bool {
        !self.title.trim().is_empty()
    }

    /// The event, in `zone`. None for an empty title, or a wall time that
    /// does not exist there.
    pub fn event(&self, id: &str, zone: &Zone, zones: &impl Zones) -> Option<Event> {
        if !self.can_save() {
            return None;
        }
        let when = if self.all_day {
            When::all_day(self.date)
        } else {
            let start = zones.at_local(zone, DateTime::new(self.date, TimeOfDay::from_seconds(self.start * 60)?))?;
            let end = start.plus(Duration::minutes(self.minutes));
            let end = zones.zoned(zone, end.instant).unwrap_or(end);
            When::timed(start, end)?
        };
        let mut event = Event::new(id, self.title.trim(), when);
        event.place = self.place.trim().to_string();
        event.notes = self.notes.trim().to_string();
        event.recurrence = self.repeat.as_deref().map(Recurrence::new);
        Some(event)
    }
}

/// A repeat's rule in words, for its chip: "Repeats weekly".
pub fn repeats(rule: &str) -> String {
    Rule::parse(rule).map_or_else(|_| "Repeats".to_string(), |rule| format!("Repeats {}", rule.describe()))
}

/// The ids a project list offers: id and name, projects still current.
pub fn project_choices(portfolio: &project::Portfolio) -> Vec<(ProjectId, String)> {
    portfolio
        .list()
        .into_iter()
        .filter(|project| !project.work.state.is_closed())
        .map(|project| (project.core.id.clone(), project.core.name.clone()))
        .collect()
}

/// The contexts of every to-do, each once, for the chips.
pub fn contexts_in_use(todos: &todo::TodoList) -> Vec<String> {
    let seen: BTreeSet<String> = todos.iter().flat_map(|todo| todo.contexts.iter().cloned()).collect();
    seen.into_iter().collect()
}

/// A capture's creation as a date line (`2026-10-15`), in the person's zone.
pub fn created_on(capture: &Capture, zone: &Zone, zones: &impl Zones) -> String {
    zones
        .zoned(zone, capture.created)
        .map_or_else(String::new, |at| at.date().to_string())
}

#[cfg(test)]
mod tests {
    use time::FixedZones;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn known() -> Vec<(ProjectId, String)> {
        vec![(ProjectId("house".into()), "House".into())]
    }

    /// A clock at 09:20 on Friday 2026-12-11.
    fn friday() -> Environment {
        Environment::fixed(Instant::parse_rfc3339("2026-12-11T09:20:00Z").expect("a time"))
    }

    fn said_on(words: &str, created: &str) -> Said {
        let created = Instant::parse_rfc3339(created).expect("a time");
        reading(
            &Capture::new("c", words, capture::Source::Ui, created, Creator::nobody()),
            &friday(),
            &known(),
        )
    }

    fn said(words: &str) -> Said {
        said_on(words, "2026-12-11T08:00:00Z")
    }

    #[test]
    fn a_capture_drafts_the_task_quick_add_would_make() {
        let said = said("Return the library books @errands #chore [[House]] tomorrow\nThey're on the hall table.");
        let todo = draft_todo(&said, "t1", &friday(), &Creator::nobody(), &known());
        assert_eq!(todo.title, "Return the library books");
        assert!(todo.contexts.contains("errands") || todo.contexts.contains("@errands"));
        assert!(todo.tags.contains("chore"));
        assert_eq!(todo.project, Some(ProjectId("house".into())));
        assert_eq!(todo.due, Some(day("2026-12-12")), "tomorrow parsed");
        assert_eq!(todo.notes, "They're on the hall table.");
    }

    #[test]
    fn a_bare_capture_keeps_its_words() {
        let todo = draft_todo(&said("   call mum   "), "t1", &friday(), &Creator::nobody(), &[]);
        assert_eq!(todo.title, "call mum");
        assert!(todo.contexts.is_empty() && todo.project.is_none() && todo.due.is_none());
        assert_eq!(said("tomorrow").title, "tomorrow", "nothing but a date is still words");
    }

    #[test]
    fn a_plus_word_that_is_no_project_stays_in_the_title() {
        let titled = |words: &str| {
            let todo = draft_todo(&said(words), "t1", &friday(), &Creator::nobody(), &known());
            (todo.title, todo.project)
        };
        assert_eq!(titled("Buy +milk tomorrow"), ("Buy +milk".into(), None));
        assert_eq!(
            titled("Paint the door +house"),
            ("Paint the door".into(), Some(ProjectId("house".into())))
        );
        let form = EventForm::new(&said("Lunch +Ana tomorrow"), friday().zoned_now().local());
        assert_eq!(form.title, "Lunch +Ana");
    }

    #[test]
    fn tomorrow_is_the_day_after_the_words_were_written() {
        // Written on Wednesday, processed on Friday.
        let said = said_on("Call the roofer tomorrow ~45m", "2026-12-09T22:00:00Z");
        assert_eq!(said.day, Some(day("2026-12-10")));
        assert_eq!(said.length, Some(Duration::minutes(45)));
        assert_eq!(EventForm::new(&said, friday().zoned_now().local()).date, day("2026-12-10"));
    }

    #[test]
    fn a_length_the_words_named_joins_the_chips() {
        let labels = |said| -> Vec<String> { lengths(&ESTIMATES, said).into_iter().map(|(label, _)| label).collect() };
        assert_eq!(labels(Some(45)), ["5m", "15m", "30m", "45m", "1h", "2h"]);
        assert_eq!(labels(Some(30)), ["5m", "15m", "30m", "1h", "2h"]);
        assert_eq!(labels(None).len(), ESTIMATES.len());
    }

    #[test]
    fn a_long_title_gets_more_lines() {
        let rows = |text: &str| rows(text, 28, 4);
        assert_eq!((rows(""), rows("Call mum")), (1, 1));
        assert_eq!(rows(&"word ".repeat(10)), 2);
        assert_eq!(rows(&"word ".repeat(300)), 4);
        assert_eq!(rows("one\ntwo\n"), 3, "the line being begun counts");
    }

    #[test]
    fn a_day_is_said_the_way_a_person_says_it() {
        let words = |on: &str| day_words(day(on), day("2026-12-11"));
        assert_eq!(
            [words("2026-12-11"), words("2026-12-12"), words("2026-12-30"), words("2026-12-09")],
            ["Today", "Tomorrow", "Wed Dec 30", "Wed Dec 9"].map(String::from)
        );
    }

    #[test]
    fn a_project_is_called_by_its_first_line_and_made_in_milliseconds() {
        let made = project_of("Renovate the studio\nstart with the floor", "p1".into(), Instant(1_797_000_000));
        assert_eq!(
            made,
            Outcome::Project {
                id: ProjectId("p1".into()),
                name: "Renovate the studio".into(),
                created: 1_797_000_000_000,
            }
        );
    }

    #[test]
    fn context_chips_lead_with_the_persons_own_and_never_repeat() {
        let chips = context_suggestions(&["@Studio".into(), "@errands".into()]);
        assert_eq!(chips[0], "@studio");
        assert_eq!(chips.iter().filter(|chip| *chip == "@errands").count(), 1);
        assert!(chips.contains(&"@chores".to_string()));
    }

    #[test]
    fn the_due_chips_land_on_the_right_days() {
        // 2026-12-11 is a Friday.
        let [today, tomorrow, weekend, next_week] = due_choices(day("2026-12-11")).map(|(_, date)| date.to_string());
        assert_eq!(
            (today.as_str(), tomorrow.as_str(), weekend.as_str(), next_week.as_str()),
            ("2026-12-11", "2026-12-12", "2026-12-12", "2026-12-18")
        );
        let saturday = due_choices(day("2026-12-12"));
        assert_eq!(saturday[2].1, day("2026-12-12"), "the weekend is today, on a Saturday");
    }

    #[test]
    fn the_chips_toggle_on_and_off() {
        let todo = Todo::new("t", "Water the plants", Instant(0));
        let mut shape = Shape::new(todo);
        shape.toggle_context("@Home");
        assert!(shape.has_context("home"));
        shape.toggle_context("@home");
        assert!(!shape.has_context("home"));
        let tomorrow = day("2026-12-12");
        shape.toggle_due(tomorrow);
        assert_eq!(shape.todo.due, Some(tomorrow));
        shape.toggle_due(tomorrow);
        assert_eq!(shape.todo.due, None);
        shape.toggle_estimate(30);
        assert_eq!(shape.todo.estimate, Some(Duration::minutes(30)));
        shape.toggle_estimate(30);
        assert_eq!(shape.todo.estimate, None);
    }

    #[test]
    fn waiting_needs_a_name_and_a_title() {
        let mut shape = Shape::new(Todo::new("t", "  ", Instant(0)));
        assert!(!shape.can_save());
        shape.set_title("Quote for the roof");
        assert!(shape.can_save());
        assert!(shape.waiting(day("2026-12-11")).is_none(), "who is needed");
        shape.who = "  ".into();
        assert!(!shape.can_wait(), "and the form says so before it is tried");
        shape.who = "Ana".into();
        assert!(shape.can_wait());
        assert!(matches!(shape.waiting(day("2026-12-11")), Some(Outcome::Waiting { asked_on, .. }) if asked_on == day("2026-12-11")));
    }

    #[test]
    fn an_event_form_starts_at_the_next_hour_and_builds_a_timed_event() {
        let form = EventForm::new(&said("Dentist"), friday().zoned_now().local());
        assert_eq!((form.title.as_str(), form.start, form.all_day), ("Dentist", 10 * 60, false));
        let event = form.event("e1", &Zone::utc(), &FixedZones).expect("an event");
        let When::Timed { start, end } = event.when else { panic!("timed") };
        assert_eq!(end.instant.0 - start.instant.0, 3600);
        assert_eq!(start.date(), day("2026-12-11"));
        let mut all_day = form.clone();
        all_day.all_day = true;
        assert!(all_day.event("e1", &Zone::utc(), &FixedZones).expect("an event").when.is_all_day());
        all_day.title = " ".into();
        assert!(all_day.event("e1", &Zone::utc(), &FixedZones).is_none());
    }

    #[test]
    fn an_event_keeps_the_day_the_place_and_the_rest_of_the_words() {
        let mut form = EventForm::new(&said("Dentist tomorrow\nbring the letter"), friday().zoned_now().local());
        assert_eq!((form.title.as_str(), form.date, form.all_day), ("Dentist", day("2026-12-12"), true));
        let marked = EventForm::new(&said("Dentist tomorrow @clinic #health"), friday().zoned_now().local());
        assert_eq!(marked.title, "Dentist @clinic #health", "what an event has no room for is not lost");
        assert_eq!(
            EventForm::new(&said("#idea"), friday().zoned_now().local()).title,
            "#idea",
            "and not said twice"
        );
        form.place = " Mill Road 3 ".into();
        let event = form.event("e1", &Zone::utc(), &FixedZones).expect("an event");
        assert_eq!((event.place.as_str(), event.notes.as_str()), ("Mill Road 3", "bring the letter"));
    }

    #[test]
    fn a_time_in_the_words_is_a_slot_that_moves_with_the_day() {
        let todo = draft_todo(&said("Call the roofer tomorrow at 3pm"), "t1", &friday(), &Creator::nobody(), &[]);
        assert_eq!((todo.title.as_str(), todo.due), ("Call the roofer", Some(day("2026-12-12"))));
        let mut shape = Shape::new(todo);
        assert_eq!(shape.at, TimeOfDay::new(15, 0, 0));
        let slot_of = |shape: &Shape| shape.todo.placed.as_ref().map(|placed| placed.start.local().to_string());
        let before = slot_of(&shape).expect("a slot");
        shape.place(&Zone::utc(), &FixedZones);
        assert_eq!(slot_of(&shape), Some(before), "nothing changed, nothing moved");
        shape.toggle_due(day("2026-12-14"));
        shape.place(&Zone::utc(), &FixedZones);
        let placed = shape.todo.placed.clone().expect("a slot");
        assert_eq!((placed.start.date(), placed.length), (day("2026-12-14"), Duration::minutes(30)));
        shape.toggle_due(day("2026-12-14"));
        shape.place(&Zone::utc(), &FixedZones);
        assert_eq!(shape.todo.placed, None, "no day, no slot");
    }

    #[test]
    fn an_event_starts_when_the_words_say() {
        let now = friday().zoned_now().local();
        let form = EventForm::new(&said("Lunch with Ana tomorrow 12:30 for 45 min"), now);
        assert_eq!(
            (form.title.as_str(), form.date, form.start, form.minutes, form.all_day),
            ("Lunch with Ana", day("2026-12-12"), 12 * 60 + 30, 45, false)
        );
        let form = EventForm::new(&said("Rehearsal tomorrow 3-4pm"), now);
        assert_eq!((form.start, form.minutes), (15 * 60, 60));
    }

    #[test]
    fn a_repeat_in_the_words_repeats_the_event_until_it_is_taken_off() {
        let mut form = EventForm::new(&said("standup every monday at 9am"), friday().zoned_now().local());
        assert_eq!((form.date, form.start), (day("2026-12-14"), 9 * 60));
        assert_eq!(form.repeat.as_deref().map(repeats).as_deref(), Some("Repeats weekly"));
        assert!(form.event("e1", &Zone::utc(), &FixedZones).expect("an event").recurrence.is_some());
        form.repeat = None;
        assert!(form.event("e1", &Zone::utc(), &FixedZones).expect("an event").recurrence.is_none());
    }
}
