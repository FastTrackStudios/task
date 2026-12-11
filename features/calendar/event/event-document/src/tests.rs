use std::collections::BTreeSet;

use document_items::{
    Document,
    lossy::{Network, Weather},
};
use event::{Change, Event, EventAction, EventId, Events, Scope, Window};
use futures_util::{FutureExt, StreamExt};
use time::{Date, Duration, Instant, Zone, Zoned};

use super::EventDocument;

event_conformance::suite!(|| EventDocument::new(Document::local()));

fn id(text: &str) -> EventId {
    EventId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("an instant")
}

fn hour(date: &str, clock: &str) -> time::When {
    let start = Zoned::utc(at(&format!("{date}T{clock}:00Z")));
    time::When::Timed {
        end: start.plus(Duration::hours(1)),
        start,
    }
}

fn weekly(name: &str) -> Event {
    let mut event = Event::new(name, name, hour("2026-12-06", "10:00"));
    event.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY"));
    event
}

fn window() -> Window {
    Window::new(at("2026-12-01T00:00:00Z"), at("2027-01-15T00:00:00Z"), Zone::utc())
}

fn retitle(title: &str) -> Change {
    Change {
        title: Some(title.into()),
        ..Change::default()
    }
}

fn devices(count: u64) -> (Vec<EventDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 41);
    (documents.into_iter().map(EventDocument::new).collect(), network)
}

fn meet(network: &mut Network) {
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "every device holds the same document");
}

/// Two devices that both have the weekly service before they go offline.
fn with_service() -> (Vec<EventDocument>, Network) {
    let (devices, mut network) = devices(2);
    devices[0].execute(EventAction::Add { event: weekly("service") }).unwrap();
    network.send();
    meet(&mut network);
    (devices, network)
}

#[test]
fn a_recurring_event_edited_on_two_devices_keeps_every_edit() {
    let (devices, mut network) = with_service();
    let (phone, laptop) = (&devices[0], &devices[1]);
    // The phone moves one meeting and skips another; the laptop skips a third
    // and retitles the whole series.
    phone
        .execute(EventAction::Edit {
            id: id("service"),
            scope: Scope::This,
            occurrence: Some(day("2026-12-20")),
            change: retitle("Carols"),
            new_id: None,
        })
        .unwrap();
    phone
        .execute(EventAction::Skip {
            id: id("service"),
            date: day("2026-12-13"),
            on: true,
        })
        .unwrap();
    laptop
        .execute(EventAction::Skip {
            id: id("service"),
            date: day("2026-12-27"),
            on: true,
        })
        .unwrap();
    laptop
        .execute(EventAction::Edit {
            id: id("service"),
            scope: Scope::All,
            occurrence: None,
            change: retitle("Sunday service"),
            new_id: None,
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    let calendar = phone.calendar();
    assert_eq!(calendar, laptop.calendar());
    let series = calendar.get(&id("service")).unwrap();
    assert_eq!(series.title, "Sunday service");
    assert_eq!(
        series.except,
        BTreeSet::from([day("2026-12-13"), day("2026-12-27")]),
        "both skipped dates are kept: the set merges"
    );
    let shown = phone.range(window());
    assert_eq!(shown, laptop.range(window()));
    assert!(
        shown.iter().any(|meeting| meeting.event.title == "Carols"),
        "the moved meeting is still moved"
    );
    assert!(
        !shown.iter().any(|meeting| meeting.id == id("service@2026-12-13")),
        "a skipped meeting is not shown"
    );
}

#[test]
fn the_same_meeting_changed_on_both_devices_is_one_meeting_that_both_agree_on() {
    let (devices, mut network) = with_service();
    for (who, device) in devices.iter().enumerate() {
        device
            .execute(EventAction::Edit {
                id: id("service"),
                scope: Scope::This,
                occurrence: Some(day("2026-12-20")),
                change: retitle(&format!("Carols {who}")),
                new_id: None,
            })
            .unwrap();
    }
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    let calendar = devices[0].calendar();
    assert_eq!(calendar, devices[1].calendar());
    let overrides = calendar.overrides_of(&id("service"));
    assert_eq!(overrides.len(), 1, "one meeting, one override, however many devices changed it");
    assert!(overrides[0].title.starts_with("Carols"));
}

#[test]
fn events_added_on_every_device_over_a_lossy_network_are_all_there_in_the_end() {
    let (devices, mut network) = devices(3);
    let mut made = BTreeSet::new();
    for round in 0..6 {
        for (who, device) in devices.iter().enumerate() {
            let name = format!("e{round}-{who}");
            let event = Event::new(&name, &format!("event {name}"), hour("2026-12-12", "09:00"));
            device.execute(EventAction::Add { event }).unwrap();
            made.insert(name);
        }
        network.send();
        network.deliver(Weather::STORMY);
    }
    assert!(network.lost() > 0);
    meet(&mut network);
    for device in &devices {
        let ids: BTreeSet<String> = device.calendar().iter().map(|event| event.id.0.clone()).collect();
        assert_eq!(ids, made);
        assert_eq!(device.calendar(), devices[0].calendar());
    }
}

#[test]
fn a_subscriber_on_one_device_hears_an_event_added_on_another() {
    let (devices, mut network) = devices(2);
    let mut on_laptop = devices[1].changes();
    assert!(
        on_laptop
            .next()
            .now_or_never()
            .flatten()
            .is_some_and(|calendar| calendar.is_empty())
    );
    devices[0]
        .execute(EventAction::Add {
            event: Event::new("a", "Dinner", hour("2026-12-12", "19:00")),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::default());
    let heard = on_laptop.next().now_or_never().flatten().expect("told");
    assert!(heard.get(&id("a")).is_some());
    assert!(on_laptop.next().now_or_never().is_none());
}
