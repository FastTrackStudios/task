//! Which reminders stand: what a person should be shown now, and what the
//! peer writes so the document says the same.
//!
//! What is written may be behind what it is about (the meeting moved after it
//! was raised) and what is due may not be written yet (no peer runs). So both
//! are checked against the captures, the calendar, the to-dos and the timer
//! each time, and nobody is shown a reminder for something that isn't there.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use capture::CaptureId;
use time::{Duration, Instant};
use todo::TodoId;

use crate::{
    About, Inputs, Reminder, ReminderAction, ReminderId, ReminderList, Rules,
    due::{capture_id, due, meeting_start, todo_start},
};

/// How long a dismissed reminder is kept before it is forgotten.
const KEPT: Duration = Duration(30 * 86_400);

/// How long after its start an unseen reminder for a meeting stays written.
/// Nobody is shown it by then; it is a day whatever [`Rules::event_grace`]
/// says, so two peers told different graces don't take turns writing and
/// withdrawing it.
pub(crate) const LONG_PAST: Duration = Duration(86_400);

/// How far ahead a written reminder is checked against the calendar.
const FURTHEST: Duration = Duration(7 * 86_400);

/// The stretch of the calendar to look at for the reminders in `list` and what
/// is due: ask the events for this, for [`Inputs::upcoming`]. It ends a second
/// after the last start that matters, because a range holds the events that
/// begin before its end.
pub fn window(now: Instant, rules: &Rules, list: &ReminderList) -> (Instant, Instant) {
    let furthest = now.plus(FURTHEST);
    let written = list
        .iter()
        .filter(|reminder| !reminder.is_seen())
        .filter_map(starts_at)
        .filter(|starts| *starts <= furthest);
    let last = written.fold(now.plus(rules.event_lead), Instant::max);
    (now.plus(Duration(-rules.event_grace.0)), last.plus(Duration(1)))
}

/// The reminders to show now, the latest due first: one per thing and moment,
/// written or not, that nobody dismissed and that is still so.
pub fn standing(list: &ReminderList, inputs: &Inputs<'_>, rules: &Rules) -> Vec<Reminder> {
    let due = due(inputs, rules);
    let written = list
        .iter()
        .filter(|reminder| still_so(reminder, inputs) && has_come(reminder, inputs) && !is_past(reminder, inputs.now, rules.event_grace))
        .cloned();
    // What is due here is said last: its words are the newer ones.
    let by_id: BTreeMap<ReminderId, Reminder> = written.chain(due).map(|reminder| (reminder.id.clone(), reminder)).collect();
    let mut standing: Vec<Reminder> = by_id
        .values()
        .filter(|reminder| !list.get(&reminder.id).is_some_and(Reminder::is_seen))
        .filter(|reminder| !by_id.values().chain(list.iter()).any(|other| outdoes(other, reminder)))
        .cloned()
        .collect();
    standing.sort_by(|a, b| b.due.cmp(&a.due).then_with(|| a.id.cmp(&b.id)));
    standing
}

/// What to do to `list` so it says what is so at `inputs.now`: raise what is
/// due and not written, withdraw what nobody has seen and is over, forget
/// what was dismissed long ago. Nothing to do is an empty list, so a
/// clock that looks again writes nothing.
pub fn upkeep(list: &ReminderList, inputs: &Inputs<'_>, rules: &Rules) -> Vec<ReminderAction> {
    let raised = due(inputs, rules)
        .into_iter()
        .filter(|reminder| list.get(&reminder.id).is_none())
        .map(|reminder| ReminderAction::Raise { reminder });
    let withdrawn = list
        .iter()
        .filter(|reminder| !reminder.is_seen() && is_over(reminder, inputs))
        .map(|reminder| ReminderAction::Withdraw { id: reminder.id.clone() });
    raised.chain(withdrawn).chain(forget(list, inputs)).collect()
}

/// Forget what was dismissed 30 days ago, if there is any. One that is still
/// so (its capture still waits in the inbox) is kept: forgotten, it would be
/// raised again.
pub fn forget(list: &ReminderList, inputs: &Inputs<'_>) -> Option<ReminderAction> {
    let before = inputs.now.plus(Duration(-KEPT.0));
    let old = list.iter().filter(|reminder| reminder.seen.is_some_and(|seen| seen < before));
    let (kept, gone): (Vec<&Reminder>, Vec<&Reminder>) = old.partition(|reminder| still_so(reminder, inputs));
    let keep: BTreeSet<ReminderId> = kept.into_iter().map(|reminder| reminder.id.clone()).collect();
    (!gone.is_empty()).then_some(ReminderAction::Prune { before, keep })
}

/// When the thing a reminder is about starts, if it is one that starts.
fn starts_at(reminder: &Reminder) -> Option<Instant> {
    match &reminder.about {
        About::Event { starts, .. } | About::Todo { starts, .. } => Some(*starts),
        About::Capture { .. } | About::Timer { .. } => None,
    }
}

/// Whether what it is about started more than `grace` ago. A capture that came
/// back and a timer left running are never past: they stand until processed or
/// stopped.
fn is_past(reminder: &Reminder, now: Instant, grace: Duration) -> bool {
    starts_at(reminder).is_some_and(|starts| starts.plus(grace) < now)
}

/// Whether what it says is still so: the capture still waits since that day,
/// the meeting or to-do still starts then, the timer still runs.
fn still_so(reminder: &Reminder, inputs: &Inputs<'_>) -> bool {
    match &reminder.about {
        About::Capture { capture } => inputs
            .captures
            .get(&CaptureId(capture.clone()))
            .filter(|capture| capture.is_open())
            .and_then(|capture| Some(capture_id(&capture.id, capture.resurface_on?)))
            .is_some_and(|id| id == reminder.id),
        About::Event { event, starts } => inputs
            .upcoming
            .iter()
            .any(|shown| shown.id.0 == *event && meeting_start(shown) == Some(*starts)),
        About::Todo { todo, starts } => inputs.todos.get(&TodoId(todo.clone())).and_then(todo_start) == Some(*starts),
        About::Timer { entry } => inputs.timers.running().is_some_and(|running| running.id.0 == *entry),
    }
}

/// Whether the day a capture comes back on has come here: a peer may live in a
/// zone where it already has. Only what is shown asks this, not what is
/// written: two peers in two zones would write and withdraw it in turn.
fn has_come(reminder: &Reminder, inputs: &Inputs<'_>) -> bool {
    let About::Capture { capture } = &reminder.about else {
        return true;
    };
    let capture = inputs.captures.get(&CaptureId(capture.clone()));
    capture.is_some_and(|capture| capture.in_review_queue(inputs.today))
}

/// Whether an unseen one is over. One about something that starts waits until
/// that is long past, moved or not: nobody is shown it after a move
/// ([`standing`]), and taken back at once, a dismissal made meanwhile on a
/// device that had not heard of the move would go with it. A peer that was
/// told to look less far ahead leaves it alone too.
fn is_over(reminder: &Reminder, inputs: &Inputs<'_>) -> bool {
    match starts_at(reminder) {
        Some(_) => is_past(reminder, inputs.now, LONG_PAST),
        None => !still_so(reminder, inputs),
    }
}

/// Whether `other` makes `reminder` old news: both are about the same timer,
/// and `other` is for a longer run of it, or was dismissed at one as long.
fn outdoes(other: &Reminder, reminder: &Reminder) -> bool {
    let (About::Timer { entry: theirs }, About::Timer { entry: ours }) = (&other.about, &reminder.about) else {
        return false;
    };
    let is_later = (other.due, &other.id) > (reminder.due, &reminder.id);
    let was_dismissed_since = other.is_seen() && other.due >= reminder.due;
    theirs == ours && other.id != reminder.id && (is_later || was_dismissed_since)
}
