//! Two clients on a real Drive node: each sees the other's edits, live.
//!
//! Needs Drive's isolated dev stack, so it is `#[ignore]`d. Run it with
//! `just live-documents`, which starts the stack, runs this, and stops it.
//! It reads the node's port from `DRIVE_DEV_PORT`.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use document_items::{Document, DocumentSource};
use drive_documents::DriveDocuments;
use loro::LoroValue;

fn read(document: &Document, key: &str) -> Option<String> {
    match document.doc.get_map("m").get(key)?.into_value() {
        Ok(LoroValue::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

fn write(document: &Document, key: &str, value: &str) {
    document.doc.get_map("m").insert(key, value).expect("a map takes a string");
    document.commit();
}

/// Poll until `done`, and say how long it took.
fn within(what: &str, seconds: u64, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(seconds), "{what}: not within {seconds}s");
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("{what}: {:?}", start.elapsed());
}

#[test]
#[ignore = "needs Drive's dev stack: `just live-documents`"]
fn two_clients_see_each_others_edits_live() {
    let port = std::env::var("DRIVE_DEV_PORT").expect("DRIVE_DEV_PORT names the dev node's port");
    let url = format!("ws://127.0.0.1:{port}/sync");
    // This run's own copies, and its own names: the node keeps what it was
    // given, and a second run must not meet the first's.
    let copies = std::env::temp_dir().join(format!("drive-documents-live-{}", std::process::id()));
    std::fs::create_dir_all(&copies).expect("a temp folder can be made");
    drive_client::set_data_dir(&copies);
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_millis();
    let todo = format!("task:todo-live-{run}");
    let project = format!("project:live-{run}");

    let phone = DriveDocuments::connect("dev", Some(url.clone()), None);
    let laptop = DriveDocuments::connect("dev", Some(url), None);
    let _ = (phone.run_events(), laptop.run_events());
    within("both connected", 10, || phone.online() && laptop.online());

    // The laptop follows the projects before the phone makes one.
    let listed = Arc::new(AtomicUsize::new(0));
    let counted = listed.clone();
    laptop.watch_names(
        &format!("project:live-{run}"),
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    );

    let on_phone = phone.open(&todo);
    let on_laptop = laptop.open(&todo);
    assert!(phone.wait_synced(Duration::from_secs(10)) && laptop.wait_synced(Duration::from_secs(10)));

    let heard = Arc::new(AtomicUsize::new(0));
    let counted = heard.clone();
    let _subscription = on_laptop.doc.subscribe_root(Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    }));

    write(&on_phone, "milk", "buy milk");
    within("phone to laptop", 10, || read(&on_laptop, "milk").as_deref() == Some("buy milk"));
    assert!(heard.load(Ordering::SeqCst) >= 1, "the laptop's subscription fired");

    write(&on_laptop, "milk", "buy oat milk");
    within("laptop to phone", 10, || read(&on_phone, "milk").as_deref() == Some("buy oat milk"));

    let made = phone.open(&project);
    write(&made, "title", "Album");
    within("a project the laptop did not open is listed", 10, || {
        laptop.names(&project) == vec![project.clone()]
    });
    assert!(listed.load(Ordering::SeqCst) >= 1, "the name watcher was called");
    let opened = laptop.open(&project);
    within("and its content arrives", 10, || read(&opened, "title").as_deref() == Some("Album"));

    assert!(phone.flush(Duration::from_secs(10)), "the node has everything the phone wrote");
    assert!(laptop.flush(Duration::from_secs(10)), "and the laptop's");
    println!("live sync through the dev node: ok");
}
