//! Time: the two places old Task kept it, into [`TimerAction`]s.
//!
//! Old Task: `features/timer/timer-proto/src/session.rs:7-80` and
//! `timer/src/migrations.rs:100-175` (the `timer_work_sessions` table: the
//! timer screen's time), `features/task/task-proto/src/model.rs:200-215,
//! 420-433, 505-540` (`timeEntries` in a to-do: "do it now", written when a
//! to-do entered in-progress).
//!
//! Each stretch becomes one entry, **for** the to-do it was on (a session
//! names it by `task_note_path`; an inline row is inside it), else the
//! project, else nothing yet. A finished one is `Log`ged; one still running
//! when the copy was made is `Switch`ed to, so it runs in the new timer too
//! (and the report says so). An entry's id is the session's id, or
//! `inline:<todo>:<start>` for a row that never had one, so a re-run finds
//! what it wrote.
//!
//! Rate, currency, billable and invoice have no place in the new timer
//! (it is not a billing system): each is a loss, named.

use std::collections::{BTreeMap, BTreeSet};

use time::Instant;
use timer::{EntryId, For, TimerAction};

use crate::{
    org::Session,
    plan::Item,
    projects::ProjectIndex,
    report::{Kind, Note, Reason, Report},
    todos::{self, Row},
};

/// What the timer needs to know of the other kinds.
pub(crate) struct Targets<'a> {
    pub todos_by_path: &'a BTreeMap<String, String>,
    pub projects: &'a ProjectIndex,
}

pub(crate) fn plan(sessions: &[Session], rows: &[Row], targets: &Targets<'_>, report: &mut Report) -> Vec<Item<TimerAction>> {
    let mut finished: Vec<(Instant, Item<TimerAction>)> = Vec::new();
    let mut running: Vec<(Instant, Item<TimerAction>)> = Vec::new();
    let mut starts: BTreeMap<Instant, String> = BTreeMap::new();
    let mut firsts: BTreeSet<String> = BTreeSet::new();
    let people: BTreeSet<&str> = sessions.iter().map(|session| session.user_id.as_str()).collect();

    for session in sessions {
        report.read(Kind::TimerSession);
        let origin = "timer.sqlite";
        if session.id.trim().is_empty() {
            report.skip(Kind::TimerSession, "", origin, Reason::NoId);
            continue;
        }
        if !firsts.insert(session.id.clone()) {
            report.skip(
                Kind::TimerSession,
                &session.id,
                origin,
                Reason::DuplicateId { first: session.id.clone() },
            );
            continue;
        }
        if session.end.is_some_and(|end| end < session.start) {
            report.skip(Kind::TimerSession, &session.id, origin, Reason::EndsBeforeStart);
            continue;
        }
        losses(session, people.len() > 1, report);
        let on = session_for(session, targets, report);
        starts.entry(session.start).or_insert_with(|| session.id.clone());
        let id = EntryId(session.id.clone());
        let (action, bucket) = match session.end {
            Some(end) => (
                TimerAction::Log {
                    id,
                    start: session.start,
                    end,
                    description: session.description.clone(),
                    on,
                },
                &mut finished,
            ),
            None => {
                report.note(Kind::TimerSession, &session.id, Note::RunningTimer(session.start.to_string()));
                (
                    TimerAction::Switch {
                        id,
                        at: session.start,
                        description: session.description.clone(),
                        on,
                    },
                    &mut running,
                )
            }
        };
        bucket.push((
            session.start,
            Item {
                kind: Kind::TimerSession,
                id: session.id.clone(),
                origin: origin.to_string(),
                actions: vec![action],
            },
        ));
    }

    for row in rows {
        report.read(Kind::InlineTime);
        let origin = row.origin.as_str();
        let start = match &row.start {
            Ok(start) => *start,
            Err(why) => {
                report.skip(
                    Kind::InlineTime,
                    &format!("{}:?", row.todo),
                    origin,
                    Reason::BadTime {
                        field: "startTime".into(),
                        text: why.clone(),
                    },
                );
                continue;
            }
        };
        let id = format!("inline:{}:{}", row.todo, start.0);
        if !firsts.insert(id.clone()) {
            report.skip(Kind::InlineTime, &id, origin, Reason::DuplicateId { first: id.clone() });
            continue;
        }
        if row.end.is_some_and(|end| end < start) {
            report.skip(Kind::InlineTime, &id, origin, Reason::EndsBeforeStart);
            continue;
        }
        if row.end.is_none() && row.todo_finished {
            report.skip(Kind::InlineTime, &id, origin, Reason::OpenOnFinishedTodo);
            continue;
        }
        // "Do it now" and the timer screen can have written the same stretch.
        if let Some(session) = starts.get(&start) {
            report.skip(
                Kind::InlineTime,
                &id,
                origin,
                Reason::DuplicateOfSession { session: session.clone() },
            );
            continue;
        }
        let on = For::Todo(row.todo.clone());
        let (action, bucket) = match row.end {
            Some(end) => (
                TimerAction::Log {
                    id: EntryId(id.clone()),
                    start,
                    end,
                    description: String::new(),
                    on,
                },
                &mut finished,
            ),
            None => {
                report.note(Kind::InlineTime, &id, Note::RunningTimer(start.to_string()));
                (
                    TimerAction::Switch {
                        id: EntryId(id.clone()),
                        at: start,
                        description: String::new(),
                        on,
                    },
                    &mut running,
                )
            }
        };
        bucket.push((
            start,
            Item {
                kind: Kind::InlineTime,
                id,
                origin: origin.to_string(),
                actions: vec![action],
            },
        ));
    }

    // Finished stretches first, then the running ones oldest first: each
    // `Switch` closes the one before it at its own start, as the timer's
    // rule says two open entries settle.
    finished.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    running.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    finished.into_iter().chain(running).map(|(_, item)| item).collect()
}

/// What a session was for: its to-do, else its project, else nothing yet.
fn session_for(session: &Session, targets: &Targets<'_>, report: &mut Report) -> For {
    let path = session.task_note_path.trim();
    if !path.is_empty() {
        if let Some(todo) = todos::find_by_path(targets.todos_by_path, path) {
            return For::Todo(todo.clone());
        }
        report.note(Kind::TimerSession, &session.id, Note::TimeTodoMissing { todo: path.to_string() });
    }
    match session.project_id.as_deref().filter(|id| !id.trim().is_empty()) {
        Some(id) => match targets.projects.resolve(id) {
            Some(project) => For::Project(project),
            None => {
                report.note(Kind::TimerSession, &session.id, Note::ProjectMissing(id.to_string()));
                For::None
            }
        },
        None => For::None,
    }
}

/// Fields of a session the new timer has no place for.
fn losses(session: &Session, many_people: bool, report: &mut Report) {
    let id = &session.id;
    if session.billable {
        report.lose(Kind::TimerSession, id, "billable");
    }
    if session.rate_cents != 0 {
        report.lose(Kind::TimerSession, id, "rate_cents");
        if !session.currency.trim().is_empty() {
            report.lose(Kind::TimerSession, id, "currency");
        }
    }
    if session.invoice_id.is_some() {
        report.lose(Kind::TimerSession, id, "invoice_id");
    }
    if !session.tags.is_empty() {
        report.lose(Kind::TimerSession, id, "tags");
    }
    if many_people {
        report.lose(Kind::TimerSession, id, "user_id");
    }
}
