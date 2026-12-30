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

/// The same numbers every time, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % below
    }
}

/// Something a person does to one of the first weeks' meetings of a series
/// they can see on this device. It may be refused: people try things too.
fn anything(device: &EventDocument, dice: &mut Dice, unique: &str) {
    let calendar = device.calendar();
    let series: Vec<EventId> = calendar
        .iter()
        .filter(|event| event.is_recurring())
        .map(|event| event.id.clone())
        .collect();
    let Some(series) = (!series.is_empty()).then(|| series[dice.roll(series.len())].clone()) else {
        return;
    };
    let shown: Vec<_> = device
        .range(window())
        .into_iter()
        .filter(|meeting| meeting.series.as_ref() == Some(&series))
        .collect();
    let Some(meeting) = (!shown.is_empty()).then(|| shown[dice.roll(shown.len())].clone()) else {
        return;
    };
    let date = meeting.occurrence.expect("a meeting of a series has its date");
    let scope = [Scope::This, Scope::ThisAndFollowing, Scope::All][dice.roll(3)];
    let moved = date.plus_days(dice.roll(3) as i64 - 1).unwrap().to_string();
    let edit = |change| EventAction::Edit {
        id: series.clone(),
        scope,
        occurrence: Some(date),
        change,
        new_id: Some(id(&format!("later-{unique}"))),
    };
    let action = match dice.roll(6) {
        0 | 1 => edit(Change {
            when: Some(hour(&moved, ["08:00", "10:00", "18:00"][dice.roll(3)])),
            ..Change::default()
        }),
        2 => edit(retitle(&format!("title {unique}"))),
        3 | 4 => EventAction::Skip {
            id: series,
            date,
            on: true,
        },
        _ => EventAction::Delete {
            id: series,
            scope,
            occurrence: Some(date),
        },
    };
    let _ = device.execute(action);
}

#[test]
fn whatever_three_devices_do_to_a_series_offline_they_agree_on_it_afterwards() {
    for seed in 1..=60 {
        let mut dice = Dice(seed);
        let (devices, mut network) = devices(3);
        for name in ["service", "class"] {
            devices[0].execute(EventAction::Add { event: weekly(name) }).unwrap();
        }
        network.send();
        meet(&mut network);
        for round in 0..3 {
            for (who, device) in devices.iter().enumerate() {
                for step in 0..=dice.roll(3) {
                    anything(device, &mut dice, &format!("{round}-{who}-{step}"));
                }
            }
            network.send();
            network.deliver(Weather::STORMY);
        }
        meet(&mut network);
        let shown = devices[0].range(window());
        for device in &devices {
            assert_eq!(device.range(window()), shown, "seed {seed}");
        }
        // No meeting of a series is there twice, and none comes from a rule
        // on a date that was left out.
        let calendar = devices[0].calendar();
        let mut seen = BTreeSet::new();
        for meeting in &shown {
            let (Some(series), Some(date)) = (&meeting.series, meeting.occurrence) else {
                continue;
            };
            assert!(
                seen.insert((series.clone(), date)),
                "seed {seed}: {series} on {date} is there twice"
            );
            let left_out = calendar.get(series).is_some_and(|series| series.except.contains(&date));
            assert!(!(meeting.generated && left_out), "seed {seed}: {series} on {date} was left out");
        }
    }
}

#[test]
fn notes_written_on_two_devices_are_both_there() {
    let (devices, mut network) = with_service();
    for (device, line) in devices.iter().zip(["Bring the setlist", "Doors at seven"]) {
        device
            .execute(EventAction::Edit {
                id: id("service"),
                scope: Scope::All,
                occurrence: None,
                change: Change {
                    notes: Some(line.into()),
                    ..Change::default()
                },
                new_id: None,
            })
            .unwrap();
    }
    network.send();
    meet(&mut network);
    let notes = devices[0].get(id("service")).unwrap().notes;
    assert!(notes.contains("Bring the setlist") && notes.contains("Doors at seven"), "{notes}");
    assert_eq!(devices[1].get(id("service")).unwrap().notes, notes);
}

#[test]
fn notes_a_meeting_has_from_its_series_are_there_once_when_two_devices_change_it() {
    let (devices, mut network) = devices(2);
    let mut service = weekly("service");
    service.notes = "Bring the setlist".into();
    devices[0].execute(EventAction::Add { event: service }).unwrap();
    network.send();
    meet(&mut network);
    for (device, title) in devices.iter().zip(["Carols", "Carol service"]) {
        device
            .execute(EventAction::Edit {
                id: id("service"),
                scope: Scope::This,
                occurrence: Some(day("2026-12-20")),
                change: retitle(title),
                new_id: None,
            })
            .unwrap();
    }
    network.send();
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.get(id("service@2026-12-20")).unwrap().notes, "Bring the setlist");
    }
}

#[test]
fn a_note_for_one_meeting_stays_when_the_other_device_moves_that_meeting() {
    let (devices, mut network) = with_service();
    let changes = [
        Change {
            notes: Some("Bring candles".into()),
            ..Change::default()
        },
        Change {
            when: Some(hour("2026-12-20", "18:00")),
            ..Change::default()
        },
    ];
    for (device, change) in devices.iter().zip(changes) {
        device
            .execute(EventAction::Edit {
                id: id("service"),
                scope: Scope::This,
                occurrence: Some(day("2026-12-20")),
                change,
                new_id: None,
            })
            .unwrap();
    }
    network.send();
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.get(id("service@2026-12-20")).unwrap().notes, "Bring candles");
    }
}

#[test]
fn one_meeting_renamed_on_one_device_and_moved_on_the_other_is_renamed_and_moved() {
    let (devices, mut network) = with_service();
    let moved = Change {
        when: Some(hour("2026-12-20", "18:00")),
        ..Change::default()
    };
    for (device, change) in devices.iter().zip([retitle("Carols"), moved]) {
        device
            .execute(EventAction::Edit {
                id: id("service"),
                scope: Scope::This,
                occurrence: Some(day("2026-12-20")),
                change,
                new_id: None,
            })
            .unwrap();
    }
    network.send();
    meet(&mut network);
    for device in &devices {
        let meeting = device.get(id("service@2026-12-20")).unwrap();
        assert_eq!((meeting.title.as_str(), meeting.when), ("Carols", hour("2026-12-20", "18:00")));
    }
}

#[test]
fn a_series_moved_on_one_device_and_given_another_rule_on_the_other_is_one_of_the_two() {
    let (devices, mut network) = devices(2);
    let mut sundays = weekly("service");
    sundays.recurrence = Some(event::Recurrence::new("FREQ=WEEKLY;BYDAY=SU"));
    devices[0].execute(EventAction::Add { event: sundays }).unwrap();
    network.send();
    meet(&mut network);
    let all = |occurrence, change| EventAction::Edit {
        id: id("service"),
        scope: Scope::All,
        occurrence,
        change,
        new_id: None,
    };
    let monday = Change {
        when: Some(hour("2026-12-07", "10:00")),
        ..Change::default()
    };
    let fortnight = Change {
        recurrence: Some(Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU".into())),
        ..Change::default()
    };
    devices[0].execute(all(Some(day("2026-12-06")), monday)).unwrap();
    devices[1].execute(all(None, fortnight)).unwrap();
    let dates = |device: &EventDocument| -> Vec<Date> { device.range(window()).iter().filter_map(|meeting| meeting.occurrence).collect() };
    let (mondays, fortnights) = (dates(&devices[0]), dates(&devices[1]));
    network.send();
    meet(&mut network);
    let merged = dates(&devices[0]);
    assert_eq!(merged, dates(&devices[1]));
    assert!(merged == mondays || merged == fortnights, "{merged:?}");
}

#[test]
fn whatever_three_devices_do_to_a_series_offline_its_notes_are_there_once() {
    for seed in 1..=60 {
        let mut dice = Dice(seed);
        let (devices, mut network) = devices(3);
        let mut service = weekly("service");
        service.notes = "Bring the setlist".into();
        devices[0].execute(EventAction::Add { event: service }).unwrap();
        network.send();
        meet(&mut network);
        for round in 0..3 {
            for (who, device) in devices.iter().enumerate() {
                for step in 0..=dice.roll(3) {
                    anything(device, &mut dice, &format!("{round}-{who}-{step}"));
                }
            }
            network.send();
            network.deliver(Weather::STORMY);
        }
        meet(&mut network);
        for meeting in devices[0].range(window()) {
            assert_eq!(meeting.event.notes, "Bring the setlist", "seed {seed}: {}", meeting.id);
        }
    }
}
