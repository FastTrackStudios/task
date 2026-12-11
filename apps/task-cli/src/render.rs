//! A [`Reply`] in words, for a terminal.

use std::fmt::Write as _;

use commands::{CaptureRow, EntryRow, EventRow, Reply, TodoRow};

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
        Reply::Todos { todos } => {
            line(&mut out, format_args!("{} to-dos", todos.len()));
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
        Reply::Timers { running, entries } => {
            if let Some(running) = running {
                line(&mut out, format_args!("running: {}", entry_text(running)));
            }
            line(&mut out, format_args!("{} entries", entries.len()));
            entries
                .iter()
                .for_each(|entry| line(&mut out, format_args!("  {}", entry_text(entry))));
        }
        Reply::Report {
            total_seconds,
            by_day,
            by_project,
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

fn todo_text(todo: &TodoRow) -> String {
    let due = todo.due.as_deref().map(|due| format!("  due {due}")).unwrap_or_default();
    format!("{}  [{}] {}{due}", todo.id, todo.status, todo.title)
}

fn event_text(event: &EventRow) -> String {
    match &event.end {
        Some(end) => format!("{}  {} to {end}  {}", event.id, event.start, event.title),
        None => format!("{}  {}  {}", event.id, event.start, event.title),
    }
}

fn entry_text(entry: &EntryRow) -> String {
    format!("{}  {}  {}", entry.id, hours(entry.seconds), entry.description)
}

fn hours(seconds: i64) -> String {
    format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60)
}
