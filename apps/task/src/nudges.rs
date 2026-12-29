//! Which reminders still matter, as the frame's lines. The always-on peer
//! writes a reminder once and never takes it back, so one is drawn only
//! while the thing it is about still stands: a meeting that has not long
//! begun, a thought still waiting, the timer that is still running.

use capture::CaptureList;
use reminder::{About, Reminder, ReminderList};
use shell::nudges::{Nudge, NudgeKind};
use time::{Date, Instant};
use timer::TimerLog;

use crate::routes::Route;

/// How long after its start a meeting is still worth saying.
const AFTER_START: i64 = 30 * 60;

/// The lines, a meeting first (the soonest at the top), then the timer, then
/// the thoughts that came back.
pub fn nudges(reminders: &ReminderList, captures: &CaptureList, timers: &TimerLog, now: Instant, today: Date) -> Vec<Nudge> {
    let mut nudges: Vec<Nudge> = reminders
        .unseen()
        .into_iter()
        .filter_map(|reminder| nudge(reminder, captures, timers, now, today))
        .collect();
    nudges.sort_by_key(|nudge| (rank(nudge.kind), nudge.at));
    nudges
}

fn rank(kind: NudgeKind) -> u8 {
    match kind {
        NudgeKind::Event => 0,
        NudgeKind::Timer => 1,
        NudgeKind::Capture => 2,
    }
}

fn nudge(reminder: &Reminder, captures: &CaptureList, timers: &TimerLog, now: Instant, today: Date) -> Option<Nudge> {
    let (kind, at) = match &reminder.about {
        About::Event { starts, .. } => (now.0 - starts.0 < AFTER_START).then_some((NudgeKind::Event, *starts))?,
        About::Capture { capture } => captures
            .due_queue(today)
            .into_iter()
            .any(|waiting| waiting.id.0 == *capture)
            .then_some((NudgeKind::Capture, reminder.due))?,
        About::Timer { entry } => {
            let running = timers.running().filter(|running| running.id.0 == *entry)?;
            (NudgeKind::Timer, running.start)
        }
    };
    Some(Nudge {
        id: reminder.id.0.clone(),
        kind,
        title: reminder.title.clone(),
        at,
    })
}

/// Where a tap on the line goes.
pub fn opens(reminder: &Reminder) -> Route {
    match reminder.about {
        About::Event { .. } => Route::CalendarPage {},
        About::Capture { .. } => Route::InboxPage {},
        About::Timer { .. } => Route::TimerPage {},
    }
}

#[cfg(test)]
mod tests {
    use capture::{Capture, CaptureAction, Source};
    use people::Creator;
    use reminder::ReminderId;
    use timer::{EntryId, For, TimerAction};

    use super::*;

    const NOW: Instant = Instant(1_798_541_040);

    fn today() -> Date {
        Date::new(2026, 12, 29).expect("a date")
    }

    fn reminder(id: &str, about: About) -> Reminder {
        Reminder {
            id: ReminderId(id.into()),
            about,
            title: id.into(),
            due: NOW,
            raised: NOW,
            seen: None,
        }
    }

    fn event(id: &str, starts: i64) -> Reminder {
        let starts = Instant(NOW.0 + starts * 60);
        reminder(id, About::Event { event: id.into(), starts })
    }

    #[test]
    fn a_reminder_is_drawn_while_the_thing_still_stands() {
        let list = ReminderList::from_reminders([
            event("soon", 10),
            event("sooner", 2),
            event("long over", -45),
            reminder("waiting", About::Capture { capture: "c1".into() }),
            reminder("processed", About::Capture { capture: "gone".into() }),
            reminder("running", About::Timer { entry: "t1".into() }),
            reminder("stopped", About::Timer { entry: "t0".into() }),
        ]);
        let capture = Capture::new("c1", "call the venue", Source::Ui, NOW, Creator::new("user:me", "Me"));
        let captures = CaptureList::default().apply(&CaptureAction::Add { capture }).expect("added");
        let timers = TimerLog::default()
            .apply(&TimerAction::Switch {
                id: EntryId("t1".into()),
                at: Instant(NOW.0 - 9 * 3600),
                description: "mixing".into(),
                on: For::None,
            })
            .expect("started");
        let titles: Vec<String> = nudges(&list, &captures, &timers, NOW, today())
            .into_iter()
            .map(|nudge| nudge.title)
            .collect();
        assert_eq!(titles, ["sooner", "soon", "running", "waiting"]);
    }
}
