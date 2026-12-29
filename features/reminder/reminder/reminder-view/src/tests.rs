//! The banners rendered against the fakes, and what dismissing one sends.

use std::sync::Arc;

use capture::{Capture, CaptureAction, Captures as _, Source};
use capture_fake::MemoryCaptures;
use event::{Event, EventAction, Events as _};
use event_fake::MemoryEvents;
use kit::{Device, KitProvider};
use people::Creator;
use reminder::Reminders as _;
use reminder_fake::MemoryReminders;
use time::{Duration, Instant, When, Zoned};
use timer::Timers as _;
use timer_fake::MemoryTimers;
use todo::Todos as _;
use todo_fake::MemoryTodos;

use super::*;

const NOW: &str = "2026-12-14T18:50:00Z";

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

/// Services with 'Band practice' at 19:00 and nothing else.
fn practice_tonight() -> ReminderServices {
    let events = MemoryEvents::new();
    let start = Zoned::utc(at("2026-12-14T19:00:00Z"));
    let when = When::Timed {
        end: start.plus(Duration::hours(2)),
        start,
    };
    events
        .execute(EventAction::Add {
            event: Event::new("band", "Band practice", when),
        })
        .expect("added");
    ReminderServices {
        reminders: Arc::new(MemoryReminders::new()),
        captures: Arc::new(MemoryCaptures::new()),
        todos: Arc::new(MemoryTodos::new()),
        events: Arc::new(events),
        timers: Arc::new(MemoryTimers::new()),
    }
}

fn capture_back_today(services: &ReminderServices, id: &str, words: &str) {
    let mut capture = Capture::new(id, words, Source::Ui, at("2026-12-10T09:00:00Z"), Creator::nobody());
    capture.resurface_on = Some("2026-12-14".parse().expect("a date"));
    services.captures.execute(CaptureAction::Put { capture }).expect("kept");
}

/// What the banners' session holds once it has heard from `services`.
fn session(services: &ReminderServices) -> Session {
    Session {
        reminders: services.reminders.list(),
        captures: services.captures.list(),
        todos: services.todos.list(),
        calendar: services.events.calendar(),
        timers: services.timers.log(),
    }
}

fn words(services: &ReminderServices, now: &str) -> Vec<String> {
    session(services)
        .banners(&Environment::fixed(at(now)))
        .into_iter()
        .map(|banner| banner.words)
        .collect()
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: ReminderServices,
}

fn harness(props: Harness) -> Element {
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            ReminderBanners { services: props.services.clone(), on_open: |_| {} }
        }
    }
}

fn render(services: &ReminderServices) -> String {
    let mut dom = VirtualDom::new_with_props(
        harness,
        Harness {
            services: services.clone(),
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn a_meeting_in_ten_minutes_has_a_banner_with_open_and_dismiss_and_no_peer_wrote_it() {
    let services = practice_tonight();
    let html = render(&services);
    assert!(html.contains("Band practice starts in 10 minutes"), "{html}");
    assert!(html.contains("Open") && html.contains("Dismiss"), "{html}");
}

#[test]
fn a_day_with_nothing_due_draws_no_banner() {
    let services = ReminderServices {
        events: Arc::new(MemoryEvents::new()),
        ..practice_tonight()
    };
    assert!(!render(&services).contains("Reminders"));
}

#[test]
fn dismissed_it_is_gone_and_stays_gone() {
    let services = practice_tonight();
    let shown = session(&services).banners(&Environment::fixed(at(NOW)));
    assert_eq!(shown.len(), 1);
    for action in session(&services).dismissal(&shown[0].id, &Environment::fixed(at(NOW))) {
        services.reminders.execute(action).expect("dismissed");
    }
    assert!(words(&services, NOW).is_empty());
    assert!(words(&services, "2026-12-14T19:05:00Z").is_empty());
    assert!(!render(&services).contains("Band practice"));
}

#[test]
fn a_banner_counts_down_and_goes_a_quarter_hour_after_the_start() {
    let services = practice_tonight();
    assert!(words(&services, "2026-12-14T18:49:00Z").is_empty());
    assert_eq!(words(&services, "2026-12-14T18:55:30Z"), ["Band practice starts in 5 minutes"]);
    assert_eq!(words(&services, "2026-12-14T19:00:00Z"), ["Band practice starts now"]);
    assert!(words(&services, "2026-12-14T19:16:00Z").is_empty());
}

#[test]
fn a_morning_of_captures_coming_back_is_counted_not_piled_up() {
    let services = practice_tonight();
    for (id, text) in [
        ("c1", "call the venue"),
        ("c2", "buy strings"),
        ("c3", "book the van"),
        ("c4", "a song idea"),
    ] {
        capture_back_today(&services, id, text);
    }
    assert_eq!(words(&services, NOW).len(), 5);
    let html = render(&services);
    assert_eq!(html.matches("Dismiss").count(), MOST, "{html}");
    assert!(html.contains("and 2 more"), "{html}");
}
