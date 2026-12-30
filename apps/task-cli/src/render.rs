//! A [`Reply`] in words, for a terminal.

use std::fmt::Write as _;

use commands::{CaptureRow, EntryRow, EventRow, ProjectRow, Reply, TodoRow};

/// The reply as lines of text.
pub fn render(reply: &Reply) -> String {
    let mut out = String::new();
    match reply {
        Reply::Done { id: Some(id) } => line(&mut out, format_args!("done: {id}")),
        Reply::Done { id: None } => line(&mut out, format_args!("done")),
        Reply::Inbox { captures } => {
            line(&mut out, format_args!("{} in the inbox", captures.len()));
            captures.iter().for_each(|capture| capture_line(&mut out, capture));
        }
        Reply::Todos { todos, total } => {
            line(&mut out, format_args!("{} to-dos", counted(todos.len(), *total)));
            todos.iter().for_each(|todo| todo_line(&mut out, todo));
        }
        Reply::Today {
            inbox,
            overdue,
            todos,
            waiting,
            running,
            events,
        } => {
            line(&mut out, format_args!("{inbox} to process, {overdue} late"));
            if let Some(running) = running {
                line(
                    &mut out,
                    format_args!("running: {} ({}s so far)", running.description, running.seconds),
                );
            }
            section(&mut out, "to do", todos.iter().map(todo_text));
            section(&mut out, "waiting", waiting.iter().map(todo_text));
            section(&mut out, "events", events.iter().map(event_text));
        }
        Reply::Events { events } => {
            line(&mut out, format_args!("{} events", events.len()));
            events
                .iter()
                .for_each(|event| line(&mut out, format_args!("  {}", event_text(event))));
        }
        Reply::Timers {
            running,
            entries,
            total,
            total_seconds,
        } => {
            if let Some(running) = running {
                line(&mut out, format_args!("running: {}", entry_text(running)));
            }
            line(
                &mut out,
                format_args!("{} entries, {} in all", counted(entries.len(), *total), hours(*total_seconds)),
            );
            entries
                .iter()
                .for_each(|entry| line(&mut out, format_args!("  {}", entry_text(entry))));
        }
        Reply::Report {
            total_seconds,
            by_day,
            by_project,
            by_person,
        } => {
            line(&mut out, format_args!("total {}", hours(*total_seconds)));
            by_day
                .iter()
                .for_each(|(day, seconds)| line(&mut out, format_args!("  {day}  {}", hours(*seconds))));
            by_project.iter().for_each(|(project, seconds)| {
                line(
                    &mut out,
                    format_args!("  {}  {}", project.as_deref().unwrap_or("(no project)"), hours(*seconds)),
                );
            });
            section(
                &mut out,
                "for",
                by_person.iter().map(|(person, seconds)| format!("{person}  {}", hours(*seconds))),
            );
        }
        Reply::Projects { projects } => {
            line(&mut out, format_args!("{} projects", projects.len()));
            projects
                .iter()
                .for_each(|project| line(&mut out, format_args!("  {}", project_text(project))));
        }
    }
    out
}

fn line(out: &mut String, text: std::fmt::Arguments<'_>) {
    // A write to a String cannot fail.
    let _ = writeln!(out, "{text}");
}

fn section(out: &mut String, title: &str, lines: impl Iterator<Item = String>) {
    let lines: Vec<String> = lines.collect();
    if lines.is_empty() {
        return;
    }
    line(out, format_args!("{title}:"));
    lines.iter().for_each(|text| line(out, format_args!("  {text}")));
}

fn capture_line(out: &mut String, capture: &CaptureRow) {
    line(out, format_args!("  {}  {}", capture.id, capture.words.replace('\n', " / ")));
}

fn todo_line(out: &mut String, todo: &TodoRow) {
    line(out, format_args!("  {}", todo_text(todo)));
}

/// `20`, or `20 of 312` when only some are given.
fn counted(given: usize, total: usize) -> String {
    if given == total {
        total.to_string()
    } else {
        format!("{given} of {total}")
    }
}

/// `  due 2026-12-14`, or nothing when there is none.
fn said(what: &str, value: Option<&str>) -> String {
    value.map(|value| format!("  {what} {value}")).unwrap_or_default()
}

fn todo_text(todo: &TodoRow) -> String {
    let marks: String = todo.contexts.iter().map(|context| format!(" {context}")).collect();
    let tags: String = todo.tags.iter().map(|tag| format!(" #{tag}")).collect();
    format!(
        "{}  [{}] {}{tags}{marks}{}{}{}{}{}{}",
        todo.id,
        todo.status,
        todo.title,
        said("in", todo.project.as_deref()),
        said("due", todo.due.as_deref()),
        said("planned", todo.scheduled.as_deref()),
        said("repeats", todo.repeat.as_deref()),
        said("on", todo.waiting_on.as_deref()),
        said("since", todo.asked_on.as_deref()),
    )
}

fn event_text(event: &EventRow) -> String {
    let when = match &event.end {
        Some(end) => format!("{} to {end}", event.start),
        None => event.start.clone(),
    };
    let place = Some(event.place.as_str()).filter(|place| !place.is_empty());
    let skipped = Some(event.skipped.join(", ")).filter(|dates| !dates.is_empty());
    format!(
        "{}  {when}  {}{}{}{}{}{}",
        event.id,
        event.title,
        said("at", place),
        said("repeats", event.repeat.as_deref()),
        said("without", skipped.as_deref()),
        said("is", event.reference.as_deref()),
        said("hidden", event.hidden.as_deref()),
    )
}

fn entry_text(entry: &EntryRow) -> String {
    format!(
        "{}  {} to {}  {}  {}{}",
        entry.id,
        entry.start,
        entry.end.as_deref().unwrap_or("now"),
        hours(entry.seconds),
        entry.description,
        said("in", entry.project.as_deref()),
    )
}

fn project_text(project: &ProjectRow) -> String {
    format!(
        "{}  [{}] {}{}{}",
        project.id,
        project.state,
        project.name,
        said("since", project.start.as_deref()),
        said("due", project.target.as_deref()),
    )
}

fn hours(seconds: i64) -> String {
    format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60)
}
