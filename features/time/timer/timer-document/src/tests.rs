use document_items::{
    Document,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use time::Instant;
use timer::{EntryChange, EntryId, For, TimerAction, Timers};

use super::TimerDocument;

timer_conformance::suite!(|| TimerDocument::new(Document::local()));

fn id(text: &str) -> EntryId {
    EntryId(text.into())
}

fn at(seconds: i64) -> Instant {
    Instant(1_700_000_000 + seconds)
}

fn start(name: &str, seconds: i64, on: For) -> TimerAction {
    TimerAction::Start {
        id: id(name),
        at: at(seconds),
        description: format!("work {name}"),
        on,
    }
}

fn devices(count: u64) -> (Vec<TimerDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 31);
    (documents.into_iter().map(TimerDocument::new).collect(), network)
}

fn meet(network: &mut Network) {
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "every device holds the same document");
}

#[test]
fn two_timers_started_offline_leave_one_running_and_the_earlier_closed_at_the_later_start() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(start("phone", 100, For::Todo("a".into()))).unwrap();
    laptop.execute(start("laptop", 160, For::Project("p".into()))).unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    for device in &devices {
        let log = device.log();
        assert_eq!(log.len(), 2, "both entries survive");
        assert_eq!(
            log.running().map(|entry| entry.id),
            Some(id("laptop")),
            "the later start is the one running"
        );
        assert_eq!(
            log.get(&id("phone")).unwrap().end,
            Some(at(160)),
            "the earlier was closed where the later began"
        );
    }
    assert_eq!(phone.log(), laptop.log());
}

#[test]
fn the_settlement_is_written_by_the_next_action_and_two_devices_writing_it_agree() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(start("phone", 100, For::None)).unwrap();
    laptop.execute(start("laptop", 160, For::None)).unwrap();
    network.send();
    meet(&mut network);

    // Both stop what they see running: the laptop's entry, at different moments.
    phone.execute(TimerAction::Stop { at: at(300) }).unwrap();
    laptop.execute(TimerAction::Stop { at: at(310) }).unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    let log = phone.log();
    assert!(log.running().is_none(), "nothing runs");
    assert_eq!(log.get(&id("phone")).unwrap().end, Some(at(160)));
    assert!(matches!(log.get(&id("laptop")).unwrap().end, Some(end) if end == at(300) || end == at(310)));
    assert_eq!(log, laptop.log());
}

#[test]
fn a_stop_on_one_device_and_an_edited_description_on_another_both_stay() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(start("a", 100, For::None)).unwrap();
    network.send();
    meet(&mut network);

    phone.execute(TimerAction::Stop { at: at(400) }).unwrap();
    laptop
        .execute(TimerAction::Edit {
            id: id("a"),
            change: EntryChange {
                description: Some("write the chart".into()),
                on: Some(For::Todo("chart".into())),
                ..EntryChange::default()
            },
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    for device in &devices {
        let entry = device.get(id("a")).unwrap();
        assert_eq!(entry.end, Some(at(400)));
        assert_eq!(entry.description, "write the chart");
        assert_eq!(entry.on, For::Todo("chart".into()));
    }
}

#[test]
fn time_logged_on_each_device_while_offline_is_all_kept() {
    let (devices, mut network) = devices(3);
    for (who, device) in devices.iter().enumerate() {
        for entry in 0..4 {
            device
                .execute(TimerAction::Log {
                    id: id(&format!("e{who}-{entry}")),
                    start: at(1_000 * who as i64 + 100 * entry),
                    end: at(1_000 * who as i64 + 100 * entry + 50),
                    description: "logged later".into(),
                    on: For::None,
                })
                .unwrap();
        }
        network.send();
        network.deliver(Weather::STORMY);
    }
    assert!(network.lost() > 0);
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.log().len(), 12);
        assert_eq!(device.log(), devices[0].log());
    }
}

#[test]
fn a_subscriber_on_one_device_hears_a_timer_started_on_another() {
    let (devices, mut network) = devices(2);
    let mut on_laptop = devices[1].changes();
    assert!(on_laptop.next().now_or_never().flatten().is_some_and(|log| log.is_empty()));
    devices[0].execute(start("a", 10, For::None)).unwrap();
    network.send();
    network.deliver(Weather::default());
    let heard = on_laptop.next().now_or_never().flatten().expect("told");
    assert_eq!(heard.running().map(|entry| entry.id), Some(id("a")));
    assert!(on_laptop.next().now_or_never().is_none());
}
