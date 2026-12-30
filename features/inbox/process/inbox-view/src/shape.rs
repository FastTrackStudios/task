//! Shaping what a capture becomes: the to-do (or the one waiting on
//! someone, or the event) the card fills in from the words, which the
//! person edits before it is made. All of it plain values.

use std::collections::BTreeSet;

use capture::Capture;
use capture_parser::Draft;
use event::Event;
use people::{Creator, Person};
use process::Outcome;
use project::ProjectId;
use time::{Date, DateTime, Duration, TimeOfDay, Weekday, When, Zone, Zoned, Zones};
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

/// The to-do a capture's words read as: the first line through the quick-add
/// parser (tags, contexts, `[[project]]`, dates, priority, repeat), the rest
/// of the words as notes, and the project resolved against `known` when the
/// line named one. A time in it is one in the zone of `now`.
pub fn draft_todo(words: &str, now: &Zoned, id: &str, creator: &Creator, known: &[(ProjectId, String)], zones: &impl Zones) -> Todo {
    let wall = now.local();
    let trimmed = words.trim();
    let (first, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
    let draft: Draft = capture_parser::parse_known(first, wall, known);
    let mut todo = draft.todo(id, now.instant, creator.clone(), known);
    draft.place(&mut todo, first, wall.date, &now.zone, zones);
    if draft.title == "Untitled task" && !first.trim().is_empty() {
        todo.title = first.trim().chars().take(120).collect();
    }
    todo.notes = rest.trim().to_string();
    todo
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

/// The form the card shows for a to-do, filled from the draft.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub todo: Todo,
    /// Who it waits on, for the waiting form.
    pub who: String,
}

impl Shape {
    pub fn new(todo: Todo) -> Shape {
        Shape { todo, who: String::new() }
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

    /// A due chip tapped: the same date again clears it. A time that was typed
    /// goes along to the new day, and with the day it goes as well.
    pub fn toggle_due(&mut self, date: Date, zones: &impl Zones) {
        let due = if self.todo.due == Some(date) { None } else { Some(date) };
        self.set_due(due, zones);
    }

    pub fn set_due(&mut self, due: Option<Date>, zones: &impl Zones) {
        self.todo.due = due;
        self.todo.placed = self.todo.placed.take().and_then(|placed| {
            let wall = DateTime::new(due?, placed.start.local().time);
            let start = zones.at_local(&placed.start.zone, wall)?;
            Some(Placed { start, ..placed })
        });
    }

    /// An estimate chip tapped: the same again clears it.
    pub fn toggle_estimate(&mut self, minutes: i64) {
        let chosen = Some(Duration::minutes(minutes));
        self.todo.estimate = if self.todo.estimate == chosen { None } else { chosen };
    }

    pub fn can_save(&self) -> bool {
        !self.todo.title.trim().is_empty()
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

/// The form the card shows for an event: a title, a day, and either all day
/// or a start and a length.
#[derive(Debug, Clone, PartialEq)]
pub struct EventForm {
    pub title: String,
    pub date: Date,
    pub all_day: bool,
    /// Minutes from midnight.
    pub start: u32,
    pub minutes: i64,
}

impl EventForm {
    /// Today at the next whole hour, an hour long.
    pub fn new(words: &str, today: Date, minute_of_day_now: u32) -> EventForm {
        let first = words.trim().lines().next().unwrap_or_default();
        EventForm {
            title: lift(first),
            date: today,
            all_day: false,
            start: ((minute_of_day_now / 60 + 1) * 60).min(23 * 60),
            minutes: 60,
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
        Some(Event::new(id, self.title.trim(), when))
    }
}

/// The words of a first line without the marks a to-do would read.
fn lift(line: &str) -> String {
    line.split_whitespace()
        .filter(|word| !word.starts_with('#') && !word.starts_with('@'))
        .collect::<Vec<_>>()
        .join(" ")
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
    use time::{FixedZones, Instant};

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn known() -> Vec<(ProjectId, String)> {
        vec![(ProjectId("house".into()), "House".into())]
    }

    fn noon(day: Date) -> Zoned {
        let wall = DateTime::new(day, TimeOfDay::new(12, 0, 0).unwrap());
        FixedZones.at_local(&Zone::utc(), wall).unwrap()
    }

    #[test]
    fn a_time_in_the_words_is_kept_and_goes_with_the_day() {
        let now = noon(day("2026-12-11"));
        let todo = draft_todo("Call Ana tomorrow at 3pm", &now, "t1", &Creator::nobody(), &[], &FixedZones);
        assert_eq!(todo.title, "Call Ana");
        let start = |todo: &Todo| todo.placed.as_ref().map(|placed| placed.start.local().to_string());
        assert_eq!(start(&todo).as_deref(), Some("2026-12-12T15:00"));
        let mut shape = Shape::new(todo);
        shape.toggle_due(day("2026-12-18"), &FixedZones);
        assert_eq!(start(&shape.todo).as_deref(), Some("2026-12-18T15:00"));
        shape.toggle_due(day("2026-12-18"), &FixedZones);
        assert_eq!((shape.todo.due, start(&shape.todo)), (None, None));
    }

    #[test]
    fn a_capture_drafts_the_task_quick_add_would_make() {
        let today = day("2026-12-11");
        let todo = draft_todo(
            "Return the library books @errands #chore [[House]] tomorrow\nThey're on the hall table.",
            &noon(today),
            "t1",
            &Creator::nobody(),
            &known(),
            &FixedZones,
        );
        assert_eq!(todo.title, "Return the library books");
        assert!(todo.contexts.contains("errands") || todo.contexts.contains("@errands"));
        assert!(todo.tags.contains("chore"));
        assert_eq!(todo.project, Some(ProjectId("house".into())));
        assert_eq!(todo.due, Some(day("2026-12-12")), "tomorrow parsed");
        assert_eq!(todo.notes, "They're on the hall table.");
    }

    #[test]
    fn a_bare_capture_keeps_its_words() {
        let todo = draft_todo(
            "   call mum   ",
            &noon(day("2026-12-11")),
            "t1",
            &Creator::nobody(),
            &[],
            &FixedZones,
        );
        assert_eq!(todo.title, "call mum");
        assert!(todo.contexts.is_empty() && todo.project.is_none() && todo.due.is_none());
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
        shape.toggle_due(tomorrow, &FixedZones);
        assert_eq!(shape.todo.due, Some(tomorrow));
        shape.toggle_due(tomorrow, &FixedZones);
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
        shape.who = "Sam".into();
        assert!(matches!(shape.waiting(day("2026-12-11")), Some(Outcome::Waiting { asked_on, .. }) if asked_on == day("2026-12-11")));
    }

    #[test]
    fn an_event_form_starts_at_the_next_hour_and_builds_a_timed_event() {
        let form = EventForm::new("Dentist #health", day("2026-12-11"), 9 * 60 + 20);
        assert_eq!((form.title.as_str(), form.start), ("Dentist", 10 * 60));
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
}
