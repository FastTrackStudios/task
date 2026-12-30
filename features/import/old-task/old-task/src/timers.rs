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
//! project, else nothing yet. A finished one is `Log`ged; the one still
//! running when the copy was made is `Start`ed, so it runs in the new timer
//! too (and the report says so), unless a timer already runs there. An
//! entry's id is the session's id, or `inline:<todo>:<start>` for a row that
//! never had one, so a re-run finds what it wrote.
//!
//! **No minute counts twice, and no forgotten clock counts as work.** Old
//! Task let both places run at once, and never closed a clock somebody
//! forgot. So, in this order, each named in the report:
//!
//! 1. of several running clocks each ends when the next one started, as the
//!    new timer has it;
//! 2. a stretch longer than [`LONGEST_HOURS`] is left out;
//! 3. where two overlap, the shorter keeps the shared minutes and the longer
//!    is cut around it (a timer session before an inline row, whatever their
//!    length: somebody started and stopped it by hand). One with nothing left
//!    is skipped.
//!
//! Rate, currency, billable and invoice have no place in the new timer
//! (it is not a billing system): each is a loss, named.

use std::collections::{BTreeMap, BTreeSet};

use time::{Duration, Instant, Interval};
use timer::{EntryId, For, TimerAction};

use crate::{
    org::Session,
    plan::Item,
    projects::ProjectIndex,
    report::{Kind, Note, Reason, Report},
    todos::{self, Row},
};

/// Longer than anyone works in one go: a stretch over this is a clock
/// somebody left running.
const LONGEST_HOURS: i64 = 16;

/// What the timer needs to know of the other kinds.
pub(crate) struct Targets<'a> {
    pub todos_by_path: &'a BTreeMap<String, String>,
    /// The project of each to-do that is in one.
    pub todo_projects: &'a BTreeMap<String, String>,
    pub projects: &'a ProjectIndex,
}

/// A stretch of time, from either place.
struct Stretch {
    kind: Kind,
    id: String,
    origin: String,
    /// Who tracked it; a row in a to-do names nobody.
    who: Option<String>,
    start: Instant,
    /// None while it runs.
    end: Option<Instant>,
    description: String,
    on: For,
    losses: Vec<&'static str>,
    notes: Vec<Note>,
}

impl Stretch {
    /// The time it covers, one still running up to `latest`.
    fn span(&self, latest: Instant) -> Interval {
        let end = self.end.unwrap_or(latest).max(self.start);
        Interval { start: self.start, end }
    }

    fn skip(&self, reason: Reason, report: &mut Report) {
        report.skip(self.kind, &self.id, &self.origin, reason);
    }
}

/// A piece of a stretch: when it starts, and when it ends unless it runs on.
pub(crate) type Piece = (Instant, Option<Instant>);

pub(crate) fn plan(sessions: &[Session], rows: &[Row], targets: &Targets<'_>, now: Instant, report: &mut Report) -> Vec<Item<TimerAction>> {
    let mut firsts: BTreeSet<String> = BTreeSet::new();
    let mut stretches = read_sessions(sessions, targets, &mut firsts, report);
    stretches.extend(read_rows(rows, &mut firsts, report));
    end_at_the_next(&mut stretches);
    let stretches = without_forgotten(stretches, now, report);
    let stretches = without_same_start(stretches, report);
    let mut kept = count_once(stretches, report);
    // Finished stretches first, then the running one, oldest first.
    kept.sort_by(|(a, _), (b, _)| (a.end.is_none(), a.start, &a.id).cmp(&(b.end.is_none(), b.start, &b.id)));
    kept.into_iter()
        .map(|(stretch, pieces)| item_of(stretch, &pieces, report))
        .collect()
}

/// The rows of `timer_work_sessions` that are a stretch of time.
fn read_sessions(sessions: &[Session], targets: &Targets<'_>, firsts: &mut BTreeSet<String>, report: &mut Report) -> Vec<Stretch> {
    let people: BTreeSet<&str> = sessions.iter().map(|session| session.user_id.as_str()).collect();
    let mut read = Vec::new();
    for session in sessions {
        report.read(Kind::TimerSession);
        let origin = "timer.sqlite";
        if session.id.trim().is_empty() {
            report.skip(Kind::TimerSession, "", origin, Reason::NoId);
            continue;
        }
        if !firsts.insert(session.id.clone()) {
            let first = session.id.clone();
            report.skip(Kind::TimerSession, &session.id, origin, Reason::DuplicateId { first });
            continue;
        }
        if session.end.is_some_and(|end| end < session.start) {
            report.skip(Kind::TimerSession, &session.id, origin, Reason::EndsBeforeStart);
            continue;
        }
        let (on, notes) = session_for(session, targets);
        read.push(Stretch {
            kind: Kind::TimerSession,
            id: session.id.clone(),
            origin: origin.to_string(),
            who: Some(session.user_id.clone()),
            start: session.start,
            end: session.end,
            description: session.description.clone(),
            on,
            losses: losses(session, people.len() > 1),
            notes,
        });
    }
    read
}

/// The `timeEntries` rows that are a stretch of time.
fn read_rows(rows: &[Row], firsts: &mut BTreeSet<String>, report: &mut Report) -> Vec<Stretch> {
    let mut read = Vec::new();
    for row in rows {
        report.read(Kind::InlineTime);
        let origin = row.origin.as_str();
        let unreadable = |field: &str, why: &str| Reason::BadTime {
            field: field.into(),
            text: why.into(),
        };
        let start = match &row.start {
            Ok(start) => *start,
            Err(why) => {
                report.skip(Kind::InlineTime, &format!("{}:?", row.todo), origin, unreadable("startTime", why));
                continue;
            }
        };
        let id = format!("inline:{}:{}", row.todo, start.0);
        let end = match &row.end {
            Ok(end) => *end,
            Err(why) => {
                report.skip(Kind::InlineTime, &id, origin, unreadable("endTime", why));
                continue;
            }
        };
        if !firsts.insert(id.clone()) {
            report.skip(Kind::InlineTime, &id, origin, Reason::DuplicateId { first: id.clone() });
            continue;
        }
        if end.is_some_and(|end| end < start) {
            report.skip(Kind::InlineTime, &id, origin, Reason::EndsBeforeStart);
            continue;
        }
        if end.is_none() && row.todo_finished {
            report.skip(Kind::InlineTime, &id, origin, Reason::OpenOnFinishedTodo);
            continue;
        }
        read.push(Stretch {
            kind: Kind::InlineTime,
            id,
            origin: origin.to_string(),
            who: None,
            start,
            end,
            description: String::new(),
            on: For::Todo(row.todo.clone()),
            losses: Vec::new(),
            notes: Vec::new(),
        });
    }
    read
}

/// Of several clocks still running, only the last to start still is: each
/// other ended when the next one started, which is what the new timer does.
fn end_at_the_next(stretches: &mut [Stretch]) {
    let mut running: Vec<&mut Stretch> = stretches.iter_mut().filter(|stretch| stretch.end.is_none()).collect();
    running.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    let nexts: Vec<(Instant, String)> = running.iter().skip(1).map(|next| (next.start, next.id.clone())).collect();
    for (stretch, (start, next)) in running.into_iter().zip(nexts) {
        stretch.end = Some(start);
        stretch.notes.push(Note::EndedByNext(next));
    }
}

/// The stretches somebody could have worked. A clock still running is
/// measured to `now`, the moment of the import.
fn without_forgotten(stretches: Vec<Stretch>, now: Instant, report: &mut Report) -> Vec<Stretch> {
    let latest = stretches
        .iter()
        .map(|stretch| stretch.end.unwrap_or(stretch.start))
        .max()
        .unwrap_or_default()
        .max(now);
    let mut kept = Vec::new();
    for stretch in stretches {
        let length = stretch.span(latest).length();
        if length > Duration::hours(LONGEST_HOURS) {
            let hours = length.as_seconds() / 3600;
            let from = stretch.start.to_string();
            stretch.skip(Reason::LeftRunning { from, hours }, report);
        } else {
            kept.push(stretch);
        }
    }
    kept
}

/// "Do it now" and the timer screen can have written the same stretch: of
/// two that start together, the session is the one kept.
fn without_same_start(stretches: Vec<Stretch>, report: &mut Report) -> Vec<Stretch> {
    let mut starts: BTreeMap<Instant, String> = BTreeMap::new();
    for session in stretches.iter().filter(|stretch| stretch.kind == Kind::TimerSession) {
        starts.entry(session.start).or_insert_with(|| session.id.clone());
    }
    let mut kept = Vec::new();
    for stretch in stretches {
        match starts.get(&stretch.start).filter(|_| stretch.kind == Kind::InlineTime) {
            Some(session) => stretch.skip(Reason::DuplicateOfSession { session: session.clone() }, report),
            None => kept.push(stretch),
        }
    }
    kept
}

/// Each stretch with the pieces of it that no other one has: every minute is
/// counted once. Time two people tracked at once is not the same time.
fn count_once(mut stretches: Vec<Stretch>, report: &mut Report) -> Vec<(Stretch, Vec<Piece>)> {
    let latest = Instant(i64::MAX);
    stretches.sort_by(|a, b| rank(a).cmp(&rank(b)));
    let mut kept: Vec<(Stretch, Vec<Piece>)> = Vec::new();
    for mut stretch in stretches {
        let span = stretch.span(latest);
        let mut others: Vec<(Interval, String)> = kept
            .iter()
            .filter(|(other, _)| other.who.is_none() || stretch.who.is_none() || other.who == stretch.who)
            .flat_map(|(other, pieces)| pieces.iter().map(move |piece| (piece_span(*piece), other.id.clone())))
            .filter(|(other, _)| !other.is_empty() && other.overlaps(&span))
            .collect();
        others.sort_by_key(|(other, _)| other.start);
        if others.is_empty() {
            let whole = vec![(stretch.start, stretch.end)];
            kept.push((stretch, whole));
            continue;
        }
        let names: BTreeSet<String> = others.iter().map(|(_, id)| id.clone()).collect();
        let by = names.into_iter().collect::<Vec<_>>().join(", ");
        let taken: Vec<Interval> = others.iter().map(|(other, _)| *other).collect();
        let left = left_of((stretch.start, stretch.end), &taken);
        if left.is_empty() {
            stretch.skip(Reason::AlreadyCounted { by }, report);
        } else {
            stretch.notes.push(Note::SharedTimeCutOut(by));
            kept.push((stretch, left));
        }
    }
    kept
}

/// Who keeps the minutes two stretches share, first to last: a session
/// before a row, the shorter before the longer; what still runs has no
/// length yet and comes last.
fn rank(stretch: &Stretch) -> (bool, bool, Duration, Instant, &str) {
    let inline = stretch.kind == Kind::InlineTime;
    let length = stretch.span(stretch.start).length();
    (stretch.end.is_none(), inline, length, stretch.start, &stretch.id)
}

/// The time a piece covers; one that runs on covers all there is.
fn piece_span((start, end): Piece) -> Interval {
    Interval {
        start,
        end: end.unwrap_or(Instant(i64::MAX)),
    }
}

/// What is left of a stretch once `taken` is cut out of it: stretches that
/// overlap it, earliest first.
pub(crate) fn left_of((start, end): Piece, taken: &[Interval]) -> Vec<Piece> {
    let mut left = Vec::new();
    let mut from = start;
    for cut in taken {
        if cut.start > from {
            left.push((from, Some(cut.start)));
        }
        from = from.max(cut.end);
    }
    if end.is_none_or(|end| from < end) {
        left.push((from, end));
    }
    left
}

/// A stretch as its actions, one per piece. The first piece has the
/// stretch's own id, except when the last one still runs: then that one has
/// it, and goes first, so a refusal (a timer is running in the new Task)
/// leaves nothing half done.
fn item_of(stretch: Stretch, pieces: &[Piece], report: &mut Report) -> Item<TimerAction> {
    for field in &stretch.losses {
        report.lose(stretch.kind, &stretch.id, field);
    }
    for note in &stretch.notes {
        report.note(stretch.kind, &stretch.id, note.clone());
    }
    let running = pieces.last().filter(|(_, end)| end.is_none());
    if let Some((start, _)) = running {
        report.note(stretch.kind, &stretch.id, Note::RunningTimer(start.to_string()));
    }
    let main = if running.is_some() { pieces.len() - 1 } else { 0 };
    let rest = pieces.iter().enumerate().filter(|(at, _)| *at != main).map(|(_, piece)| *piece);
    let mut actions = vec![action_of(&stretch, stretch.id.clone(), pieces[main])];
    actions.extend(rest.map(|piece| action_of(&stretch, format!("{}:{}", stretch.id, piece.0.0), piece)));
    Item {
        kind: stretch.kind,
        id: stretch.id,
        origin: stretch.origin,
        actions,
    }
}

/// The action that writes one piece of a stretch as the entry `id`.
fn action_of(stretch: &Stretch, id: String, (start, end): Piece) -> TimerAction {
    let (id, description, on) = (EntryId(id), stretch.description.clone(), stretch.on.clone());
    match end {
        Some(end) => TimerAction::Log {
            id,
            start,
            end,
            description,
            on,
        },
        None => TimerAction::Start {
            id,
            at: start,
            description,
            on,
        },
    }
}

/// What a session was for: its to-do, else its project, else nothing yet;
/// and what the report has to say about that.
fn session_for(session: &Session, targets: &Targets<'_>) -> (For, Vec<Note>) {
    let mut notes = Vec::new();
    let named = session.project_id.as_deref().filter(|id| !id.trim().is_empty());
    let project = named.and_then(|id| targets.projects.resolve(id));
    if let (Some(id), None) = (named, &project) {
        notes.push(Note::ProjectMissing(id.to_string()));
    }
    let path = session.task_note_path.trim();
    if !path.is_empty() {
        if let Some(todo) = todos::find_by_path(targets.todos_by_path, path) {
            // The new timer has one place for what an entry is for, and
            // finds the project through the to-do.
            if let Some(project) = project.filter(|project| targets.todo_projects.get(todo) != Some(project)) {
                notes.push(Note::TimeProjectDropped(project));
            }
            return (For::Todo(todo.clone()), notes);
        }
        notes.push(Note::TimeTodoMissing { todo: path.to_string() });
    }
    (project.map_or(For::None, For::Project), notes)
}

/// Fields of a session the new timer has no place for.
fn losses(session: &Session, many_people: bool) -> Vec<&'static str> {
    let rated = session.rate_cents != 0;
    [
        ("billable", session.billable),
        ("rate_cents", rated),
        ("currency", rated && !session.currency.trim().is_empty()),
        ("invoice_id", session.invoice_id.is_some()),
        ("tags", !session.tags.is_empty()),
        ("user_id", many_people),
    ]
    .into_iter()
    .filter_map(|(field, held)| held.then_some(field))
    .collect()
}
