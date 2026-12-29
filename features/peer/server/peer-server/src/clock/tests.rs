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

use super::*;

/// 2026-12-14T09:00:00Z, a Monday.
const MORNING: i64 = 1_797_238_800;

struct World {
    captures: MemoryCaptures,
    events: MemoryEvents,
    timers: MemoryTimers,
    reminders: MemoryReminders,
    clock: Arc<ManualClock>,
}

impl World {
    fn new() -> World {
        World {
            captures: MemoryCaptures::new(),
            events: MemoryEvents::new(),
            timers: MemoryTimers::new(),
            reminders: MemoryReminders::new(),
            clock: Arc::new(ManualClock::at(MORNING - 86_400)),
        }
    }

    /// The clock looks, as the peer's loop does, at whatever time the clock says.
    fn look(&self) -> Tick {
        let watched = Watched {
            captures: &self.captures,
            events: &self.events,
            timers: &self.timers,
            reminders: &self.reminders,
        };
        tick(&watched, self.clock.now(), &Zone::utc(), &FixedZones, &Rules::default())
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
    assert_eq!(world.look().raised, 1, "a new day is a new reminder");
    assert_eq!(world.reminders.list().len(), 2);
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
fn dismissed_reminders_are_forgotten_after_thirty_days_and_unseen_ones_never() {
    let world = World::new();
    later_capture(&world, "seen long ago", "2026-12-14");
    world.clock.set(MORNING);
    world.look();
    world
        .reminders
        .execute(ReminderAction::Dismiss {
            id: ReminderId("capture:c1:2026-12-14".into()),
            at: Instant(MORNING),
        })
        .expect("dismissed");
    // A second reminder nobody has seen.
    meeting(&world, "Never opened", MORNING + 86_400);
    world.clock.set(MORNING + 86_400 - 300);
    world.look();
    assert_eq!(world.reminders.list().len(), 2);

    world.clock.set(MORNING + 31 * 86_400);
    let done = world.look();
    assert_eq!(done.pruned, 1);
    assert_eq!(world.unseen(), ["Never opened"], "the one nobody saw is still there");
}

#[test]
fn a_zone_the_database_does_not_know_raises_nothing_and_says_so() {
    let world = World::new();
    later_capture(&world, "x", "2026-12-14");
    world.clock.set(MORNING);
    let watched = Watched {
        captures: &world.captures,
        events: &world.events,
        timers: &world.timers,
        reminders: &world.reminders,
    };
    let done = tick(
        &watched,
        world.clock.now(),
        &Zone::new("Mars/Olympus"),
        &FixedZones,
        &Rules::default(),
    );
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
    let at = |seconds: i64| {
        let watched = Watched {
            captures: &world.captures,
            events: &world.events,
            timers: &world.timers,
            reminders: &world.reminders,
        };
        tick(&watched, Instant(seconds), &zone, &FixedZones, &Rules::default())
    };
    let midnight_utc = MORNING - 9 * 3600;
    assert_eq!(at(midnight_utc + 3600).raised, 0, "the 13th, in the owner's zone");
    assert_eq!(at(midnight_utc + 5 * 3600).raised, 1, "the 14th began at 05:00 UTC");
}
