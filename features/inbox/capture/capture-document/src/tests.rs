use capture::{Became, Capture, CaptureAction, CaptureId, Captures, Response, Source, Status};
use document_items::{
    Document,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use people::Creator;
use time::{Date, Instant};

use super::CaptureDocument;

capture_conformance::suite!(|| CaptureDocument::new(Document::local()));

fn id(text: &str) -> CaptureId {
    CaptureId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn capture(name: &str, words: &str, at: i64) -> Capture {
    Capture::new(name, words, Source::Ui, Instant(at), Creator::new("user:1", "Ana"))
}

fn add(capture: Capture) -> CaptureAction {
    CaptureAction::Add { capture }
}

/// `count` devices, each with its own copy of the one document.
fn devices(count: u64) -> (Vec<CaptureDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 11);
    (documents.into_iter().map(CaptureDocument::new).collect(), network)
}

/// Nothing is lost for good any more: what is late arrives, then each copy
/// asks the others for what it lacks.
fn meet(network: &mut Network) {
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "every device holds the same document");
}

#[test]
fn a_capture_on_the_phone_and_one_on_the_laptop_both_survive_a_lossy_network() {
    let (devices, mut network) = devices(3);
    let mut made = Vec::new();
    for round in 0..8 {
        for (who, device) in devices.iter().enumerate() {
            let name = format!("c{round}-{who}");
            device
                .execute(add(capture(&name, &format!("words of {name}"), round * 10 + who as i64)))
                .expect("added");
            made.push(name);
        }
        network.send();
        network.deliver(Weather::STORMY);
    }
    assert!(network.lost() > 0, "the network lost some messages");
    assert!(network.delivered() > 0);
    meet(&mut network);
    for device in &devices {
        let list = device.list();
        assert_eq!(list.len(), made.len());
        for name in &made {
            assert_eq!(
                list.get(&id(name)).map(|capture| capture.words.clone()),
                Some(format!("words of {name}"))
            );
        }
        assert_eq!(list, devices[0].list());
    }
}

#[test]
fn the_same_capture_processed_on_two_devices_ends_processed_the_same_way_everywhere() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(add(capture("a", "call the dentist", 1))).unwrap();
    network.send();
    meet(&mut network);

    phone
        .execute(CaptureAction::Process {
            id: id("a"),
            into: Some(Became::Todo("t-phone".into())),
        })
        .unwrap();
    laptop
        .execute(CaptureAction::Process {
            id: id("a"),
            into: Some(Became::Todo("t-laptop".into())),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    let (on_phone, on_laptop) = (phone.get(id("a")).unwrap(), laptop.get(id("a")).unwrap());
    assert_eq!(on_phone, on_laptop);
    assert_eq!(on_phone.status, Status::Processed);
    assert_eq!(on_phone.words, "call the dentist", "the words are kept whatever happened");
    assert!(matches!(on_phone.into, Some(Became::Todo(_))));
}

#[test]
fn a_capture_snoozed_on_one_device_and_edited_on_the_other_keeps_both() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(add(capture("a", "buy stamps", 1))).unwrap();
    network.send();
    meet(&mut network);

    phone
        .execute(CaptureAction::Later {
            id: id("a"),
            response: Response::Good,
            today: day("2026-12-11"),
        })
        .unwrap();
    laptop
        .execute(CaptureAction::Edit {
            id: id("a"),
            words: "buy stamps and envelopes".into(),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    let merged = phone.get(id("a")).unwrap();
    assert_eq!(merged, laptop.get(id("a")).unwrap());
    assert_eq!(merged.words, "buy stamps and envelopes");
    assert_eq!(merged.reviews, 1, "the snooze survived the edit");
    assert!(merged.resurface_on.is_some());
}

#[test]
fn a_subscriber_on_one_device_hears_what_another_device_captured() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    let mut on_laptop = laptop.changes();
    assert_eq!(on_laptop.next().now_or_never().flatten().map(|list| list.len()), Some(0));
    assert!(on_laptop.next().now_or_never().is_none());

    phone.execute(add(capture("a", "from the phone", 1))).unwrap();
    assert!(on_laptop.next().now_or_never().is_none(), "nothing has arrived yet");
    network.send();
    network.deliver(Weather::default());
    let heard = on_laptop.next().now_or_never().flatten().expect("the laptop is told");
    assert_eq!(heard.get(&id("a")).map(|capture| capture.words.as_str()), Some("from the phone"));
}

#[test]
fn a_capture_deleted_on_one_device_and_edited_on_another_ends_the_same_everywhere() {
    // One device deletes while the other edits: the edit's fields are written,
    // the delete removes the item; whichever is later is the same on both.
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(add(capture("a", "ephemeral", 1))).unwrap();
    network.send();
    meet(&mut network);
    phone.execute(CaptureAction::Delete { id: id("a") }).unwrap();
    laptop
        .execute(CaptureAction::Edit {
            id: id("a"),
            words: "kept".into(),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    assert_eq!(phone.list(), laptop.list());
}

#[test]
fn an_assistants_capture_is_still_the_assistants_on_every_device_after_a_lossy_network() {
    let (devices, mut network) = devices(3);
    let assistant = Creator::new("bot:helper", "Helper");
    devices[0]
        .execute(add(Capture::new(
            "a",
            "Renew the domain",
            Source::Mcp,
            Instant(1),
            assistant.clone(),
        )
        .suggested()))
        .unwrap();
    devices[1].execute(add(capture("b", "call the dentist", 2))).unwrap();
    network.send();
    meet(&mut network);

    // The person keeps it on one device and rewords it on another, at once.
    devices[1].execute(CaptureAction::Keep { id: id("a") }).unwrap();
    devices[2]
        .execute(CaptureAction::Edit {
            id: id("a"),
            words: "Renew the domain by friday".into(),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);

    for device in &devices {
        let suggested = device.get(id("a")).unwrap();
        assert_eq!(suggested.status, Status::Open, "kept: an ordinary capture now");
        assert_eq!((suggested.source, suggested.creator), (Source::Mcp, assistant.clone()));
        let own = device.get(id("b")).unwrap();
        assert_eq!((own.source, own.creator), (Source::Ui, Creator::new("user:1", "Ana")));
    }
}
