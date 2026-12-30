//! Which reminders the frame shows, and where each goes. What stands is
//! `reminder::standing`'s to say, from what is on this device, so a line is
//! there with no peer running and gone when the thing is.

use capture::CaptureList;
use event::{Calendar, Window};
use reminder::{About, Inputs, Reminder, ReminderList, Rules, day_of};
use shell::nudges::Nudge;
use time::{Instant, Zone, Zones};
use timer::TimerLog;
use todo::TodoList;

use crate::routes::Route;

/// What a reminder is checked against.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub captures: &'a CaptureList,
    pub calendar: &'a Calendar,
    pub todos: &'a TodoList,
    pub timers: &'a TimerLog,
}

/// The reminders to show at `now` to a person in `zone`.
pub fn standing(list: &ReminderList, around: &Around<'_>, now: Instant, zone: &Zone, zones: &impl Zones) -> Vec<Reminder> {
    let rules = Rules::default();
    let Some((today, today_start)) = day_of(now, zone, zones) else {
        return Vec::new();
    };
    let (from, to) = reminder::window(now, &rules, list);
    let upcoming = around.calendar.range(zones, &Window::new(from, to, zone.clone()), &[]);
    let inputs = Inputs {
        now,
        today,
        today_start,
        captures: around.captures,
        todos: around.todos,
        upcoming: &upcoming,
        timers: around.timers,
    };
    reminder::standing(list, &inputs, &rules)
}

/// The lines, the soonest first: what is about to start. A timer left running
/// has its own bar in the frame and a thought that came back is counted on
/// the Inbox, so neither says itself twice.
pub fn lines(standing: &[Reminder]) -> Vec<Nudge> {
    let mut lines: Vec<Nudge> = standing.iter().filter_map(line).collect();
    lines.sort_by_key(|line| line.at);
    lines
}

fn line(reminder: &Reminder) -> Option<Nudge> {
    let (About::Event { starts, .. } | About::Todo { starts, .. }) = &reminder.about else {
        return None;
    };
    Some(Nudge {
        id: reminder.id.0.clone(),
        title: reminder.title.clone(),
        at: *starts,
    })
}

/// Where a tap on the line goes.
pub fn opens(reminder: &Reminder) -> Route {
    match &reminder.about {
        About::Event { .. } => Route::CalendarPage {},
        About::Todo { todo, .. } => Route::TodoPage { id: todo.clone() },
        About::Capture { .. } => Route::InboxPage {},
        About::Timer { .. } => Route::TimerPage {},
    }
}

#[cfg(test)]
mod tests {
    use event::Event;
    use reminder::ReminderAction;
    use time::{Duration, FixedZones, When, Zoned};
    use timer::{EntryId, For, TimerAction};
    use todo::{Placed, Todo};

    use super::*;

    const NOW: Instant = Instant(1_798_541_040);

    fn in_minutes(minutes: i64) -> Zoned {
        Zoned::utc(NOW.plus(Duration::minutes(minutes)))
    }

    fn event(id: &str, starts: i64) -> Event {
        let when = When::timed(in_minutes(starts), in_minutes(starts + 60)).expect("a span");
        Event::new(id, id, when)
    }

    #[test]
    fn a_line_needs_no_peer_and_goes_when_it_is_put_away_or_over() {
        let calendar = Calendar::from_events([event("soon", 9), event("sooner", 2), event("over", -45), event("later", 90)]);
        let mut placed = Todo::new("call", "Call the venue", NOW);
        placed.placed = Some(Placed {
            start: in_minutes(5),
            length: Duration::minutes(15),
        });
        let todos = TodoList::from_todos([placed]);
        let timers = TimerLog::new()
            .apply(&TimerAction::Switch {
                id: EntryId("t1".into()),
                at: NOW.plus(Duration::hours(-9)),
                description: "mixing".into(),
                on: For::None,
            })
            .expect("started");
        let around = Around {
            captures: &CaptureList::default(),
            calendar: &calendar,
            todos: &todos,
            timers: &timers,
        };
        let shown = |list: &ReminderList| standing(list, &around, NOW, &Zone::utc(), &FixedZones);
        let titles = |standing: &[Reminder]| -> Vec<String> { lines(standing).into_iter().map(|line| line.title).collect() };
        let list = ReminderList::default();
        let before = shown(&list);
        assert_eq!(titles(&before), ["sooner", "Call the venue", "soon"]);
        let sooner = before
            .iter()
            .find(|reminder| reminder.title == "sooner")
            .expect("it stands")
            .clone();
        assert_eq!(opens(&sooner), Route::CalendarPage {});
        let list = list
            .apply(&ReminderAction::DismissShown { reminder: sooner, at: NOW })
            .expect("put away");
        assert_eq!(titles(&shown(&list)), ["Call the venue", "soon"]);
    }
}
