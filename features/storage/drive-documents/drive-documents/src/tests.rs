use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use document_items::{Document, DocumentSource};
use loro::LoroValue;

use crate::{
    DriveDocuments,
    fake::{FakeNode, settle},
};

/// Where the clients here keep their copies: one folder, since the client's
/// is process-wide; every test uses an org of its own, so none finds
/// another's.
fn copies() {
    let dir = std::env::temp_dir().join(format!("drive-documents-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp folder can be made");
    drive_client::set_data_dir(dir);
}

/// Two devices of one org on one node, nothing opened yet.
struct Pair {
    node: FakeNode,
    phone: DriveDocuments,
    laptop: DriveDocuments,
    laptop_device: usize,
}

impl Pair {
    fn new(org: &str) -> Pair {
        copies();
        let node = FakeNode::new();
        let (_, phone) = node.device();
        let (laptop_device, laptop) = node.device();
        let phone = DriveDocuments::connect_via(org, phone, None);
        let laptop = DriveDocuments::connect_via(org, laptop, None);
        Pair {
            node,
            phone,
            laptop,
            laptop_device,
        }
    }

    fn settle(&self) {
        settle(&self.node, &[&self.phone, &self.laptop]);
    }
}

fn write(document: &Document, key: &str, value: &str) {
    document.doc.get_map("m").insert(key, value).expect("a map takes a string");
    document.commit();
}

fn read(document: &Document, key: &str) -> Option<String> {
    match document.doc.get_map("m").get(key)?.into_value() {
        Ok(LoroValue::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

fn counting(document: &Document) -> (Arc<AtomicUsize>, loro::Subscription) {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let subscription = document.doc.subscribe_root(Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    (count, subscription)
}

#[test]
fn an_edit_on_one_device_arrives_on_the_other_and_is_heard() {
    let pair = Pair::new("live");
    let phone = pair.phone.open("task:capture");
    let laptop = pair.laptop.open("task:capture");
    pair.settle();
    assert!(pair.phone.online() && pair.laptop.online());

    let (heard, _subscription) = counting(&laptop);
    write(&phone, "milk", "buy milk");
    pair.settle();
    assert_eq!(read(&laptop, "milk").as_deref(), Some("buy milk"));
    assert_eq!(heard.load(Ordering::SeqCst), 1, "the laptop heard one change");

    write(&laptop, "milk", "buy oat milk");
    pair.settle();
    assert_eq!(read(&phone, "milk").as_deref(), Some("buy oat milk"), "and the other way");
}

#[test]
fn an_edit_made_before_the_connection_opened_is_sent_when_it_does() {
    let pair = Pair::new("early");
    let phone = pair.phone.open("task:todo");
    let laptop = pair.laptop.open("task:todo");
    write(&phone, "a", "written offline");
    assert!(!pair.phone.online());
    pair.settle();
    assert_eq!(read(&laptop, "a").as_deref(), Some("written offline"));
}

#[test]
fn documents_of_different_names_do_not_meet() {
    let pair = Pair::new("apart");
    let todos = pair.phone.open("task:todo");
    let events = pair.laptop.open("task:event");
    pair.settle();
    write(&todos, "a", "one");
    pair.settle();
    assert_eq!(read(&events, "a"), None);
    assert_eq!(pair.node.documents(), vec!["apart/task:todo".to_string()], "named under the org");
}

#[test]
fn an_update_the_node_loses_comes_back_when_the_device_reconnects() {
    let pair = Pair::new("lost");
    let phone = pair.phone.open("task:timer");
    let laptop = pair.laptop.open("task:timer");
    pair.settle();

    pair.node.lose_next(1);
    write(&phone, "start", "09:00");
    pair.settle();
    assert_eq!(read(&laptop, "start"), None, "the update was lost on its way");

    // Its connection drops; the client connects again by itself (after its
    // own wait), and joining says what it lacks.
    pair.node.cut(pair.laptop_device);
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while read(&laptop, "start").is_none() {
        assert!(std::time::Instant::now() < end, "the laptop never caught up");
        std::thread::sleep(Duration::from_millis(20));
        pair.settle();
    }
    assert_eq!(read(&laptop, "start").as_deref(), Some("09:00"));
}

#[test]
fn the_documents_under_a_prefix_are_listed_and_followed() {
    let pair = Pair::new("names");
    let heard = Arc::new(AtomicUsize::new(0));
    let counted = heard.clone();
    pair.laptop.watch_names(
        "project:",
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    );
    pair.settle();
    assert!(pair.laptop.names("project:").is_empty());

    // Another device makes a project: the laptop is told, and lists it.
    let project = pair.phone.open("project:p1");
    write(&project, "title", "Album");
    pair.settle();
    assert_eq!(pair.laptop.names("project:"), vec!["project:p1".to_string()]);
    assert!(heard.load(Ordering::SeqCst) >= 1, "the watcher was called");

    // One opened here is listed at once, and the watcher hears of it.
    let before = heard.load(Ordering::SeqCst);
    pair.laptop.open("project:p2");
    assert_eq!(
        pair.laptop.names("project:"),
        vec!["project:p1".to_string(), "project:p2".to_string()]
    );
    assert_eq!(heard.load(Ordering::SeqCst), before + 1);
    // And names outside the prefix are not.
    pair.laptop.open("task:todo");
    assert_eq!(pair.laptop.names("project:").len(), 2);
}

#[test]
fn flush_waits_until_the_node_has_every_change() {
    let pair = Pair::new("flush");
    let phone = pair.phone.open("task:capture");
    pair.settle();
    assert!(pair.phone.wait_synced(Duration::from_secs(5)), "the node answered the join");
    write(&phone, "a", "one");

    // Something has to deliver while `flush` waits: another thread pumps.
    let stop = std::sync::atomic::AtomicBool::new(false);
    let saved = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                pair.node.pump();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let saved = pair.phone.flush(Duration::from_secs(5));
        stop.store(true, Ordering::SeqCst);
        saved
    });
    assert!(saved, "the node said it has the change");
}

#[test]
fn flush_gives_up_when_there_is_no_node_to_say_so() {
    let pair = Pair::new("quiet");
    let phone = pair.phone.open("task:capture");
    write(&phone, "a", "one");
    // Never pumped: the connection never opens.
    assert!(!pair.phone.flush(Duration::from_millis(50)));
}
