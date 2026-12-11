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
//! 1. **Recurrence first** (`daily`, `every other friday`, `every 3 days`,
//!    `every weekday`), so `every monday` swallows `monday` before a date
//!    rule reads it as a due date: a repeating to-do that silently became a
//!    one-off was the bug this ordering prevents.
//! 2. `next <day>`, then each token: `#tag`, `@context`, `[[Project]]`,
//!    `+project`, `!priority`, `~estimate`, a date word or `YYYY-MM-DD`.
//! 3. What is left is the title.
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
use time::{Date, Duration, Instant, Weekday};
use todo::{Anchor, Priority, Repeat, Todo};

/// Words that only introduce a date ("for Friday", "by tomorrow"), so they
/// leave the title along with the date they introduced.
const DATE_CONNECTORS: [&str; 6] = ["for", "on", "by", "due", "until", "before"];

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
}

/// A parsed recurrence phrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    /// An RFC 5545 rule body, `FREQ=WEEKLY;INTERVAL=2`.
    pub rule: String,
    /// Which "next" it means after one is finished, see [`parse`].
    pub anchor: Anchor,
    /// When the first one lands.
    pub first: Date,
}

/// Read `input` on `today`.
pub fn parse(input: &str, today: Date) -> Draft {
    let tokens = tokenize(input);
    let (tokens, phrase) = consume_recurrence_phrase(tokens, today);
    let (tokens, phrase_due) = consume_date_phrase(tokens, today);
    let mut draft = Draft::default();
    let mut title: Vec<String> = Vec::new();
    for token in tokens {
        if let Some(tag) = token
            .strip_prefix('#')
            .filter(|tag| !tag.is_empty() && !tag.chars().all(|c| c.is_ascii_digit()))
        {
            draft.tags.insert(tag.to_string());
        } else if let Some(context) = token.strip_prefix('@').filter(|context| !context.is_empty()) {
            draft.contexts.insert(context.to_string());
        } else if let Some(name) = token
            .strip_prefix("[[")
            .and_then(|rest| rest.strip_suffix("]]"))
            .filter(|name| !name.is_empty())
        {
            draft.projects.push(name.to_string());
        } else if let Some(name) = token
            .strip_prefix('+')
            .filter(|name| name.chars().next().is_some_and(char::is_alphabetic))
        {
            draft.projects.push(name.to_string());
        } else if let Some(priority) = token.strip_prefix('!').and_then(Priority::parse) {
            draft.priority = Some(priority);
        } else if let Some(estimate) = token.strip_prefix('~').and_then(estimate) {
            draft.estimate = Some(estimate);
        } else if let Some(date) = date_token(&token, today) {
            draft.due = Some(date);
            // "Book the booth for Friday" -> "Book the booth".
            if title
                .last()
                .is_some_and(|word| DATE_CONNECTORS.contains(&word.to_lowercase().as_str()))
            {
                title.pop();
            }
        } else {
            title.push(token);
        }
    }
    // A date typed always wins over the start a recurrence implies.
    draft.due = draft.due.or(phrase_due).or(phrase.as_ref().map(|phrase| phrase.first));
    draft.repeat = phrase;
    let title = title.join(" ");
    draft.title = if title.trim().is_empty() {
        "Untitled task".to_string()
    } else {
        title.trim().to_string()
    };
    draft
}

impl Draft {
    /// The to-do these words describe: open, with what was read. The project
    /// is the first named one `known` has (case-insensitive), see
    /// [`infer_project`].
    pub fn todo(&self, id: &str, created: Instant, creator: Creator, known: &[(ProjectId, String)]) -> Todo {
        let mut todo = Todo::new(id, &self.title, created);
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

    /// Whether the words say anything a to-do has that a capture doesn't: a
    /// date, a priority, a project, a context, an estimate or a repeat. Plain
    /// text stays a capture (`process.capture.as`).
    pub fn is_more_than_words(&self) -> bool {
        self.due.is_some()
            || self.priority.is_some()
            || !self.projects.is_empty()
            || !self.contexts.is_empty()
            || self.estimate.is_some()
            || self.repeat.is_some()
    }
}

/// The first named project that `known` has, by name, ignoring case.
pub fn infer_project(names: &[String], known: &[(ProjectId, String)]) -> Option<ProjectId> {
    names.iter().find_map(|name| {
        known
            .iter()
            .find(|(_, title)| title.eq_ignore_ascii_case(name.trim()))
            .map(|(id, _)| id.clone())
    })
}

/// `30m`, `1h`, `1h30m`, `2d`.
fn estimate(text: &str) -> Option<Duration> {
    let mut seconds = 0_i64;
    let mut number = String::new();
    let mut any = false;
    for character in text.chars() {
        if character.is_ascii_digit() {
            number.push(character);
            continue;
        }
        let amount: i64 = number.parse().ok()?;
        number.clear();
        seconds += amount
            * match character.to_ascii_lowercase() {
                'm' => 60,
                'h' => 3600,
                'd' => 86_400,
                _ => return None,
            };
        any = true;
    }
    (any && number.is_empty() && seconds > 0).then(|| Duration::seconds(seconds))
}

/// Whitespace-separated, but `[[Multi Word]]` is one token.
fn tokenize(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_link = false;
    for character in source.chars() {
        if in_link {
            current.push(character);
            if current.ends_with("]]") {
                out.push(core::mem::take(&mut current));
                in_link = false;
            }
            continue;
        }
        if character == '[' && current.is_empty() {
            current.push(character);
            in_link = true;
            continue;
        }
        if character.is_whitespace() {
            if !current.is_empty() {
                out.push(core::mem::take(&mut current));
            }
            continue;
        }
        current.push(character);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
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

/// `next monday`: both words leave the title.
fn consume_date_phrase(tokens: Vec<String>, today: Date) -> (Vec<String>, Option<Date>) {
    let mut out = Vec::with_capacity(tokens.len());
    let mut due = None;
    let mut index = 0;
    while index < tokens.len() {
        if due.is_none()
            && tokens[index].eq_ignore_ascii_case("next")
            && let Some(date) = tokens.get(index + 1).and_then(|token| date_token(token, today))
        {
            due = Some(date);
            index += 2;
            continue;
        }
        out.push(tokens[index].clone());
        index += 1;
    }
    (out, due)
}

fn freq(word: &str) -> Option<&'static str> {
    match word.to_ascii_lowercase().as_str() {
        "day" | "days" => Some("DAILY"),
        "week" | "weeks" => Some("WEEKLY"),
        "month" | "months" => Some("MONTHLY"),
        "year" | "years" => Some("YEARLY"),
        _ => None,
    }
}

/// Pull one recurrence phrase out of the tokens: `daily` `weekly` `monthly`
/// `yearly` `annually`, `every <unit>`, `every <n> <units>`, `every other
/// <unit>`, `every <weekday>`, `every other <weekday>`, `every weekday`.
///
/// ## Which anchor, and why it matters
///
/// - **A phrase naming a weekday is `Scheduled`.** `every monday` means the
///   calendar decides: a standup happens Monday whether or not you made
///   last Monday's.
/// - **A bare interval is `Completion`.** `every 2 weeks` means two weeks
///   after you did it. Anchoring a habit to the calendar generates a pile of
///   overdue copies the first week you miss.
///
/// Only the first phrase is consumed; a second stays in the title.
fn consume_recurrence_phrase(tokens: Vec<String>, today: Date) -> (Vec<String>, Option<Phrase>) {
    let mut out = Vec::with_capacity(tokens.len());
    let mut found: Option<Phrase> = None;
    let mut index = 0;
    while index < tokens.len() {
        if found.is_some() {
            out.push(tokens[index].clone());
            index += 1;
            continue;
        }
        let bare = match tokens[index].to_ascii_lowercase().as_str() {
            "daily" => Some("DAILY"),
            "weekly" => Some("WEEKLY"),
            "monthly" => Some("MONTHLY"),
            "yearly" | "annually" => Some("YEARLY"),
            _ => None,
        };
        if let Some(freq) = bare {
            found = Some(Phrase {
                rule: format!("FREQ={freq}"),
                anchor: Anchor::Completion,
                first: today,
            });
            index += 1;
            continue;
        }
        if !tokens[index].eq_ignore_ascii_case("every") {
            out.push(tokens[index].clone());
            index += 1;
            continue;
        }
        let mut next = index + 1;
        let mut interval = 1_u32;
        if let Some(word) = tokens.get(next) {
            if word.eq_ignore_ascii_case("other") {
                interval = 2;
                next += 1;
            } else if let Ok(count) = word.parse::<u32>()
                && count > 0
            {
                interval = count;
                next += 1;
            }
        }
        let parsed = tokens.get(next).and_then(|unit| {
            if unit.eq_ignore_ascii_case("weekday") || unit.eq_ignore_ascii_case("weekdays") {
                Some((
                    "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_string(),
                    Anchor::Scheduled,
                    next_weekday_or_today(today),
                ))
            } else if let Some(day) = Weekday::from_word(unit) {
                Some((
                    format!("FREQ=WEEKLY;BYDAY={}", day.code()),
                    Anchor::Scheduled,
                    next_weekday(today, day),
                ))
            } else {
                freq(unit).map(|freq| (format!("FREQ={freq}"), Anchor::Completion, today))
            }
        });
        let Some((base, anchor, first)) = parsed else {
            // `every` is an ordinary word: only consumed when a cadence follows.
            out.push(tokens[index].clone());
            index += 1;
            continue;
        };
        let rule = if interval > 1 {
            format!("{base};INTERVAL={interval}")
        } else {
            base
        };
        found = Some(Phrase { rule, anchor, first });
        index = next + 1;
    }
    (out, found)
}

/// Today if it is a weekday, else the next Monday.
fn next_weekday_or_today(today: Date) -> Date {
    if today.weekday().number() >= 5 {
        next_weekday(today, Weekday::Monday)
    } else {
        today
    }
}

/// The next `target`, never today: on a Monday, `monday` is seven days out.
fn next_weekday(today: Date, target: Weekday) -> Date {
    let delta = (i64::from(target.number()) - i64::from(today.weekday().number())).rem_euclid(7);
    let delta = if delta == 0 { 7 } else { delta };
    today.plus_days(delta).unwrap_or(today)
}

#[cfg(test)]
mod tests;
