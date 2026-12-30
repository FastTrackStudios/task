use std::sync::Arc;

use capture::{Capture, CaptureAction, CaptureId, Response, Source};
use capture_fake::MemoryCaptures;
use event::{Event, EventAction};
use event_fake::MemoryEvents;
use people::Creator;
use reminder::{About, ReminderAction, ReminderId, Reminders};
use reminder_fake::MemoryReminders;
use time::{Date, FixedZones, Instant, Offset, When, Zone, Zoned};
use timer::{EntryId, For, TimerAction};
use timer_fake::MemoryTimers;
use todo::{Placed, Todo, TodoAction, TodoId};
use todo_fake::MemoryTodos;

use super::*;

/// 2026-12-14T09:00:00Z, a Monday.
const MORNING: i64 = 1_797_238_800;

struct World {
    captures: MemoryCaptures,
    todos: MemoryTodos,
    events: MemoryEvents,
    timers: MemoryTimers,
    reminders: MemoryReminders,
    clock: Arc<ManualClock>,
}

impl World {
    fn new() -> World {
        World {
            captures: MemoryCaptures::new(),
            todos: MemoryTodos::new(),
            events: MemoryEvents::new(),
            timers: MemoryTimers::new(),
            reminders: MemoryReminders::new(),
            clock: Arc::new(ManualClock::at(MORNING - 86_400)),
        }
    }

    /// The clock looks, as the peer's loop does, at whatever time the clock says.
    fn look(&self) -> Tick {
        self.look_in(&Zone::utc(), self.clock.now())
    }

    fn look_in(&self, zone: &Zone, now: Instant) -> Tick {
        let watched = Watched {
            captures: &self.captures,
            todos: &self.todos,
            events: &self.events,
            timers: &self.timers,
            reminders: &self.reminders,
        };
        tick(&watched, now, zone, &FixedZones, &Rules::default())
    }

    fn dismiss(&self, id: &str) {
        self.reminders
            .execute(ReminderAction::Dismiss {
                id: ReminderId(id.into()),
                at: self.clock.now(),
            })
            .expect("dismissed");
    }

    fn unseen(&self) -> Vec<String> {
        self.reminders
            .list()
            .unseen()
            .iter()
            .map(|reminder| reminder.title.clone())
            .collect()
    }
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn later_capture(world: &World, words: &str, until: &str) {
    let capture = Capture::new(
        "c1",
        words,
        Source::Ui,
        Instant(MORNING - 3 * 86_400),
        Creator::new("user:ana", "Ana"),
    );
    world.captures.execute(CaptureAction::Add { capture }).expect("added");
    // Put off to a day: a review on the day before with a good answer is a day or more later;
    // a capture whose day is exact is written with Put.
    let mut put = world.captures.get(CaptureId("c1".into())).expect("there");
    put.resurface_on = Some(day(until));
    world.captures.execute(CaptureAction::Put { capture: put }).expect("kept");
}

fn meeting(world: &World, title: &str, start: i64) {
    let zoned = Zoned::new(Instant(start), Zone::utc(), Offset::UTC);
    let when = When::Timed {
        end: zoned.plus(time::Duration::hours(1)),
        start: zoned,
    };
    world
        .events
        .execute(EventAction::Add {
            event: Event::new("band", title, when),
        })
        .expect("added");
}

#[test]
fn a_later_capture_comes_due_when_its_day_arrives_and_is_raised_once() {
    let world = World::new();
    later_capture(&world, "ask the venue about the 29th", "2026-12-14");

    // The day before: nothing.
    assert_eq!(world.look(), Tick::default());
    assert!(world.unseen().is_empty());

    // The clock moves to the day.
    world.clock.set(MORNING);
    let first = world.look();
    assert_eq!((first.raised, first.refused.len()), (1, 0));
    assert_eq!(world.unseen(), ["ask the venue about the 29th"]);

    // Looking again, and later in the day, raises nothing more.
    world.clock.set(MORNING + 3 * 3600);
    assert_eq!(world.look().raised, 0);
    assert_eq!(world.reminders.list().len(), 1);
}

#[test]
fn a_dismissed_reminder_stays_dismissed_however_often_the_clock_looks() {
    let world = World::new();
    later_capture(&world, "call the venue", "2026-12-14");
    world.clock.set(MORNING);
    world.look();
    world
        .reminders
        .execute(ReminderAction::Dismiss {
            id: ReminderId("capture:c1:2026-12-14".into()),
            at: Instant(MORNING + 60),
        })
        .expect("dismissed");
    for later in [MORNING + 120, MORNING + 3600, MORNING + 20_000] {
        world.clock.set(later);
        assert_eq!(world.look().raised, 0);
    }
    assert!(world.unseen().is_empty());
}

#[test]
fn a_capture_snoozed_again_is_raised_again_on_its_new_day() {
    let world = World::new();
    later_capture(&world, "renew the domain", "2026-12-14");
    world.clock.set(MORNING);
    world.look();
    world
        .captures
        .execute(CaptureAction::Later {
            id: CaptureId("c1".into()),
            response: Response::Good,
            today: day("2026-12-14"),
        })
        .expect("snoozed");
    let next = world
        .captures
        .get(CaptureId("c1".into()))
        .and_then(|capture| capture.resurface_on)
        .expect("a new day");
    assert!(next > day("2026-12-14"));
    world.clock.set(MORNING + 86_400 * next.days_after(day("2026-12-14")));
    let done = world.look();
    assert_eq!(
        (done.raised, done.withdrawn),
        (1, 1),
        "a new day is a new reminder, and the old day's is taken back"
    );
    assert_eq!(world.reminders.list().len(), 1);
}

#[test]
fn an_event_is_raised_ten_minutes_before_it_starts_and_not_before() {
    let world = World::new();
    let start = MORNING + 10 * 3600;
    meeting(&world, "Band practice", start);
    world.clock.set(start - 11 * 60);
    assert_eq!(world.look().raised, 0, "eleven minutes out");
    world.clock.set(start - 10 * 60);
    assert_eq!(world.look().raised, 1);
    assert_eq!(world.unseen(), ["Band practice"]);
    let reminder = world.reminders.list().iter().next().cloned().expect("one");
    assert_eq!(reminder.due, Instant(start), "due when it starts");
    assert_eq!(
        reminder.about,
        About::Event {
            event: "band".into(),
            starts: Instant(start)
        }
    );
    world.clock.set(start + 60);
    assert_eq!(world.look().raised, 0, "once");
}

#[test]
fn a_peer_that_was_down_when_a_meeting_began_still_raises_it_for_a_quarter_hour_and_not_for_last_week() {
    let world = World::new();
    meeting(&world, "Stand-up", MORNING);
    world.clock.set(MORNING + 14 * 60);
    assert_eq!(world.look().raised, 1);
    let late = World::new();
    meeting(&late, "Stand-up", MORNING);
    late.clock.set(MORNING + 7 * 86_400);
    assert_eq!(late.look().raised, 0);
}

#[test]
fn a_timer_left_running_is_raised_at_eight_hours_and_again_at_sixteen() {
    let world = World::new();
    world
        .timers
        .execute(TimerAction::Start {
            id: EntryId("e1".into()),
            at: Instant(MORNING),
            description: "Mixing the single".into(),
            on: For::None,
        })
        .expect("started");
    world.clock.set(MORNING + 8 * 3600 - 1);
    assert_eq!(world.look().raised, 0);
    world.clock.set(MORNING + 8 * 3600);
    assert_eq!(world.look().raised, 1);
    assert_eq!(world.unseen(), ["Mixing the single"]);
    world.clock.set(MORNING + 16 * 3600);
    assert_eq!(world.look().raised, 1, "the next multiple is a new reminder");
    world
        .timers
        .execute(TimerAction::Stop {
            at: Instant(MORNING + 17 * 3600),
            id: None,
            on: None,
        })
        .expect("stopped");
    world.clock.set(MORNING + 24 * 3600);
    assert_eq!(world.look().raised, 0, "a stopped timer is nothing to remind");
}

#[test]
fn a_dismissed_reminder_is_forgotten_after_thirty_days_once_its_capture_is_processed() {
    let world = World::new();
    later_capture(&world, "seen long ago", "2026-12-14");
    world.clock.set(MORNING);
    world.look();
    world.dismiss("capture:c1:2026-12-14");

    // Left in the inbox: it is still due, so forgetting it would raise it
    // again. The clock looks every 30 seconds and writes nothing.
    for look in 0..20 {
        world.clock.set(MORNING + 31 * 86_400 + look * 30);
        assert_eq!(world.look(), Tick::default());
        assert!(world.unseen().is_empty());
    }

    world
        .captures
        .execute(CaptureAction::Process {
            id: CaptureId("c1".into()),
            into: None,
        })
        .expect("processed");
    assert_eq!(world.look().pruned, 1);
    assert!(world.reminders.list().is_empty());
}

#[test]
fn a_meeting_moved_after_it_was_raised_is_reminded_once_at_the_new_time() {
    let world = World::new();
    let start = MORNING + 3600;
    meeting(&world, "Dentist", start);
    world.clock.set(start - 600);
    assert_eq!(world.look().raised, 1);

    let mut moved = world.events.get(event::EventId("band".into())).expect("there");
    let later = Zoned::new(Instant(start + 5 * 3600), Zone::utc(), Offset::UTC);
    moved.when = When::Timed {
        end: later.plus(time::Duration::hours(1)),
        start: later,
    };
    world.events.execute(EventAction::Replace { event: moved }).expect("moved");
    world.clock.set(start - 480);
    // Nobody is shown it any more, and it stays written: a dismissal made
    // meanwhile on a device that had not heard of the move has to land on it.
    assert_eq!(world.look(), Tick::default());

    world.clock.set(start + 5 * 3600 - 600);
    assert_eq!(world.look().raised, 1);
    world.clock.set(start + 5 * 3600 + 86_401);
    assert_eq!(world.look().withdrawn, 2, "both go when they are long past");
}

#[test]
fn stopping_a_forgotten_timer_takes_its_reminder_back() {
    let world = World::new();
    world
        .timers
        .execute(TimerAction::Start {
            id: EntryId("e1".into()),
            at: Instant(MORNING),
            description: "Mixing the single".into(),
            on: For::None,
        })
        .expect("started");
    world.clock.set(MORNING + 8 * 3600);
    world.look();
    world
        .timers
        .execute(TimerAction::Stop {
            at: Instant(MORNING + 8 * 3600 + 300),
            id: None,
            on: None,
        })
        .expect("stopped");
    world.clock.set(MORNING + 8 * 3600 + 330);
    assert_eq!(world.look().withdrawn, 1);
    assert!(world.unseen().is_empty());
}

#[test]
fn a_to_do_placed_at_two_is_raised_ten_minutes_before_and_forgotten_once_it_is_done() {
    let world = World::new();
    let start = MORNING + 5 * 3600;
    let mut todo = Todo::new("t1", "Call the bank", Instant(MORNING));
    todo.placed = Some(Placed {
        start: Zoned::utc(Instant(start)),
        length: time::Duration::minutes(30),
    });
    world.todos.execute(TodoAction::Add { todo }).expect("added");
    world.clock.set(start - 601);
    assert_eq!(world.look().raised, 0);
    world.clock.set(start - 600);
    assert_eq!(world.look().raised, 1);
    assert_eq!(world.unseen(), ["Call the bank"]);
    world
        .todos
        .execute(TodoAction::Complete {
            id: TodoId("t1".into()),
            on: day("2026-12-14"),
        })
        .expect("completed");
    assert_eq!(
        world.look(),
        Tick::default(),
        "not shown any more, and written until it is long past"
    );
    world.clock.set(start + 86_401);
    assert_eq!(world.look().withdrawn, 1);
}

#[test]
fn a_peer_back_from_a_night_off_raises_no_meeting_of_the_night_and_the_capture_that_came_back() {
    let world = World::new();
    later_capture(&world, "ask the venue about the 29th", "2026-12-14");
    meeting(&world, "Late call", MORNING - 8 * 3600);
    world.clock.set(MORNING);
    assert_eq!(world.look().raised, 1);
    assert_eq!(world.unseen(), ["ask the venue about the 29th"]);
}

#[test]
fn a_reminder_nobody_saw_is_not_kept_for_ever() {
    let world = World::new();
    meeting(&world, "Never opened", MORNING);
    world.clock.set(MORNING - 300);
    world.look();
    world.clock.set(MORNING + 2 * 86_400);
    assert_eq!(world.look().withdrawn, 1);
    assert!(world.reminders.list().is_empty());
}

#[test]
fn the_first_look_waits_until_the_peer_has_caught_up() {
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let caught_up = || asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    runtime.block_on(ready(StdDuration::from_millis(1), caught_up));
    assert_eq!(asked.into_inner(), 3, "it went on asking until the answer was yes");
}

#[test]
fn a_zone_the_database_does_not_know_raises_nothing_and_says_so() {
    let world = World::new();
    later_capture(&world, "x", "2026-12-14");
    world.clock.set(MORNING);
    let done = world.look_in(&Zone::new("Mars/Olympus"), world.clock.now());
    assert_eq!(done.raised, 0);
    assert_eq!(done.refused.len(), 1);
    assert!(done.refused[0].contains("Mars/Olympus"));
}

#[test]
fn the_owners_day_is_where_they_are_not_where_the_server_is() {
    // 2026-12-14T01:00:00Z is still the 13th in -05:00.
    let world = World::new();
    later_capture(&world, "on the 14th", "2026-12-14");
    let zone = Zone::fixed(Offset::hours_minutes(-5, 0));
    let at = |seconds: i64| world.look_in(&zone, Instant(seconds));
    let midnight_utc = MORNING - 9 * 3600;
    assert_eq!(at(midnight_utc + 3600).raised, 0, "the 13th, in the owner's zone");
    assert_eq!(at(midnight_utc + 5 * 3600).raised, 1, "the 14th began at 05:00 UTC");
}
