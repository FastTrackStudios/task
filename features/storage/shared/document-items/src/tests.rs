use std::collections::BTreeSet;

use futures_util::{FutureExt, StreamExt};
use loro::ExportMode;
use serde::{Deserialize, Serialize};

use super::*;
use crate::lossy::{Network, Weather};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Note {
    id: String,
    title: String,
    #[serde(default)]
    due: Option<String>,
    #[serde(default)]
    tags: BTreeSet<String>,
    #[serde(default)]
    slot: Option<(i64, i64)>,
}

fn note(id: &str, title: &str) -> Note {
    Note {
        id: id.into(),
        title: title.into(),
        due: None,
        tags: BTreeSet::new(),
        slot: None,
    }
}

fn items(document: &Document) -> Items {
    Items::new(document.clone(), "notes", &["tags"])
}

fn put(items: &Items, before: &[Note], after: &[Note]) {
    items.write(before, after, |note| note.id.clone());
}

fn sorted(mut notes: Vec<Note>) -> Vec<Note> {
    notes.sort_by(|a, b| a.id.cmp(&b.id));
    notes
}

fn exchange(a: &Document, b: &Document) {
    let to_b = a.doc.export(ExportMode::updates(&b.doc.oplog_vv())).unwrap();
    let to_a = b.doc.export(ExportMode::updates(&a.doc.oplog_vv())).unwrap();
    b.doc.import(&to_b).unwrap();
    a.doc.import(&to_a).unwrap();
}

#[test]
fn what_is_written_is_read_back() {
    let document = Document::local();
    let items = items(&document);
    let mut full = note("a", "Write");
    full.due = Some("2026-12-11".into());
    full.tags = ["x".to_string(), "y".to_string()].into();
    full.slot = Some((3, 4));
    put(&items, &[], &[full.clone(), note("b", "Read")]);
    assert_eq!(sorted(items.read()), vec![full, note("b", "Read")]);
}

#[test]
fn only_what_changed_is_written() {
    let document = Document::local();
    let items = items(&document);
    let first = note("a", "Write");
    put(&items, &[], std::slice::from_ref(&first));
    let version = document.doc.oplog_vv();
    let mut second = first.clone();
    second.due = Some("2026-12-12".into());
    put(&items, std::slice::from_ref(&first), std::slice::from_ref(&second));
    assert_ne!(document.doc.oplog_vv(), version, "the due date was written");
    // Nothing differs: nothing is written, not even an empty change.
    let version = document.doc.oplog_vv();
    assert!(!items.write(&[second.clone()], &[second], |note| note.id.clone()));
    assert_eq!(document.doc.oplog_vv(), version);
}

#[test]
fn a_removed_item_is_deleted() {
    let document = Document::local();
    let items = items(&document);
    let (a, b) = (note("a", "Write"), note("b", "Read"));
    put(&items, &[], &[a.clone(), b.clone()]);
    put(&items, &[a.clone(), b.clone()], std::slice::from_ref(&b));
    assert_eq!(items.read::<Note>(), vec![b]);
}

#[test]
fn two_devices_editing_different_fields_both_keep_their_edit() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    let base = note("a", "Write");
    put(&items(&phone), &[], std::slice::from_ref(&base));
    exchange(&phone, &laptop);

    let mut retitled = base.clone();
    retitled.title = "Write it".into();
    put(&items(&phone), std::slice::from_ref(&base), &[retitled]);
    let mut dated = base.clone();
    dated.due = Some("2026-12-14".into());
    put(&items(&laptop), std::slice::from_ref(&base), &[dated]);
    exchange(&phone, &laptop);

    let expected = Note {
        title: "Write it".into(),
        due: Some("2026-12-14".into()),
        ..base
    };
    assert_eq!(items(&phone).read::<Note>(), vec![expected.clone()]);
    assert_eq!(items(&laptop).read::<Note>(), vec![expected]);
}

#[test]
fn two_devices_adding_different_tags_both_keep_theirs() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    let base = note("a", "Write");
    put(&items(&phone), &[], std::slice::from_ref(&base));
    exchange(&phone, &laptop);

    let tagged = |tag: &str| Note {
        tags: [tag.to_string()].into(),
        ..base.clone()
    };
    put(&items(&phone), std::slice::from_ref(&base), &[tagged("home")]);
    put(&items(&laptop), std::slice::from_ref(&base), &[tagged("work")]);
    exchange(&phone, &laptop);

    let merged: BTreeSet<String> = ["home".to_string(), "work".to_string()].into();
    assert_eq!(items(&phone).read::<Note>()[0].tags, merged);
    assert_eq!(items(&laptop).read::<Note>()[0].tags, merged);

    // Taking one out takes out only that one.
    let now = items(&phone).read::<Note>();
    let without = Note {
        tags: ["work".to_string()].into(),
        ..now[0].clone()
    };
    put(&items(&phone), &now, &[without]);
    exchange(&phone, &laptop);
    assert_eq!(items(&laptop).read::<Note>()[0].tags, ["work".to_string()].into());
}

#[test]
fn an_edit_never_overwrites_a_field_it_did_not_touch() {
    // The laptop's retitle arrives after the phone read the list but before
    // the phone's due date is written: the title must survive.
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    let base = note("a", "Write");
    put(&items(&phone), &[], std::slice::from_ref(&base));
    exchange(&phone, &laptop);
    let read_by_phone = items(&phone).read::<Note>();

    let mut retitled = base.clone();
    retitled.title = "Laptop's title".into();
    put(&items(&laptop), std::slice::from_ref(&base), &[retitled]);
    exchange(&phone, &laptop);

    let dated = Note {
        due: Some("2026-12-14".into()),
        ..read_by_phone[0].clone()
    };
    put(&items(&phone), &read_by_phone, &[dated]);
    let both = items(&phone).read::<Note>();
    assert_eq!(both[0].title, "Laptop's title");
    assert_eq!(both[0].due.as_deref(), Some("2026-12-14"));
}

#[test]
fn the_same_item_created_on_two_devices_is_one_item() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&items(&phone), &[], &[note("a", "Write")]);
    let mut other = note("a", "Write");
    other.tags = ["laptop".to_string()].into();
    put(&items(&laptop), &[], &[other]);
    exchange(&phone, &laptop);
    let read = items(&phone).read::<Note>();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].tags, ["laptop".to_string()].into());
    assert_eq!(items(&phone).read::<Note>(), items(&laptop).read::<Note>());
}

#[test]
fn what_is_not_an_item_is_skipped_and_left_alone() {
    let document = Document::local();
    let root = document.doc.get_map("notes");
    root.insert("junk", 5).unwrap();
    let newer = root.ensure_mergeable_map("b").unwrap();
    newer.insert("title", "From a newer version").unwrap();
    newer.insert("id", "b").unwrap();
    newer.insert("colour", "red").unwrap();
    document.doc.commit();

    let items = items(&document);
    let read = items.read::<Note>();
    assert_eq!(read, vec![note("b", "From a newer version")], "the junk is skipped");

    let mut edited = read[0].clone();
    edited.due = Some("2026-12-14".into());
    put(&items, &read, &[edited]);
    let deep = deep(&document.doc);
    assert_eq!(deep["notes"]["b"]["colour"], "red", "a field this version doesn't know stays");
    assert_eq!(deep["notes"]["junk"], 5, "so does what isn't an item");
}

#[test]
fn the_feed_tells_the_list_then_every_change_and_nothing_else() {
    let document = Document::local();
    let items = items(&document);
    let feed = items.feed();
    let reader = items.clone();
    let mut changes = feed.stream(move || sorted(reader.read::<Note>()));

    assert_eq!(changes.next().now_or_never().flatten(), Some(Vec::new()), "how things stand");
    assert!(changes.next().now_or_never().is_none(), "then nothing until something changes");

    put(&items, &[], &[note("a", "Write")]);
    assert_eq!(changes.next().now_or_never().flatten(), Some(vec![note("a", "Write")]));
    assert!(changes.next().now_or_never().is_none());

    // An edit that changes nothing is not a change.
    assert!(!items.write(&[note("a", "Write")], &[note("a", "Write")], |note| note.id.clone()));
    assert!(changes.next().now_or_never().is_none());

    // What arrives from another device is heard the same way.
    let other = Document::local_peer(9);
    put(&self::items(&other), &[], &[note("z", "From afar")]);
    document.doc.import(&other.doc.export(ExportMode::all_updates()).unwrap()).unwrap();
    let heard = changes.next().now_or_never().flatten().expect("told of what arrived");
    assert_eq!(heard.len(), 2);
}

#[test]
fn memory_documents_hand_out_one_document_per_name_and_tell_of_new_ones() {
    let source = MemoryDocuments::new();
    let told = Arc::new(Mutex::new(0));
    let counting = told.clone();
    source.watch_names("project:", Arc::new(move || *counting.lock().unwrap() += 1));

    let first = source.open("project:a");
    first.doc.get_map("m").insert("k", 1).unwrap();
    assert_eq!(
        source.open("project:a").doc.get_deep_value(),
        first.doc.get_deep_value(),
        "the same name is the same document"
    );
    source.open("task:capture");
    source.open("project:b");
    assert_eq!(source.names("project:"), ["project:a", "project:b"]);
    assert_eq!(
        *told.lock().unwrap(),
        2,
        "told of each new project, not of other names or reopened ones"
    );
}

#[test]
fn replicas_over_a_network_that_loses_repeats_and_reorders_end_up_the_same() {
    let docs: Vec<Document> = (1..=3).map(Document::local_peer).collect();
    let mut network = Network::new(docs.iter().map(|document| document.doc.clone()), 7);
    let mut expected = BTreeSet::new();
    for round in 0..12 {
        for (who, document) in docs.iter().enumerate() {
            let id = format!("n{round}-{who}");
            let before = items(document).read::<Note>();
            let mut after = before.clone();
            after.push(note(&id, "made offline"));
            put(&items(document), &before, &after);
            expected.insert(id);
        }
        network.send();
        network.deliver(Weather::STORMY);
    }
    assert!(network.lost() > 0, "the weather lost some");
    assert!(!network.same(), "and so the replicas drifted apart");
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "after the repair every replica holds the same document");
    for document in &docs {
        let ids: BTreeSet<String> = items(document).read::<Note>().into_iter().map(|note| note.id).collect();
        assert_eq!(ids, expected, "and every edit ever made");
    }
}

// ── texts ───────────────────────────────────────────────────────────────

/// The same items, by a version of Task that merges what is written in `title`.
fn written(document: &Document) -> Items {
    items(document).with_texts(&["title"])
}

fn retitled(items: &Items, title: &str) {
    let before = items.read::<Note>();
    let after: Vec<Note> = before
        .iter()
        .cloned()
        .map(|note| Note {
            title: title.into(),
            ..note
        })
        .collect();
    put(items, &before, &after);
}

fn title(items: &Items) -> String {
    items.read::<Note>().remove(0).title
}

#[test]
fn two_devices_writing_in_the_same_text_both_keep_their_words() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&written(&phone), &[], &[note("a", "Bring the cable")]);
    exchange(&phone, &laptop);
    retitled(&written(&phone), "Bring the cable\ncall before five");
    retitled(&written(&laptop), "Bring the blue cable\nbudget 200");
    exchange(&phone, &laptop);
    let now = title(&written(&phone));
    assert_eq!(now, title(&written(&laptop)));
    assert!(now.starts_with("Bring the blue cable\n"), "{now}");
    assert!(now.contains("call before five") && now.contains("budget 200"), "{now}");
}

#[test]
fn two_devices_starting_the_same_empty_text_both_keep_their_words() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&written(&phone), &[], &[note("a", "")]);
    exchange(&phone, &laptop);
    retitled(&written(&phone), "call before five");
    retitled(&written(&laptop), "budget 200");
    exchange(&phone, &laptop);
    let now = title(&written(&phone));
    assert_eq!(now, title(&written(&laptop)));
    assert!(now.contains("call before five") && now.contains("budget 200"), "{now}");
}

#[test]
fn a_text_and_a_version_that_knows_only_strings_read_each_other() {
    let (new, old) = (Document::local_peer(1), Document::local_peer(2));
    // Written by the old version, read and edited by the new one…
    put(&items(&old), &[], &[note("a", "Bring the cable")]);
    exchange(&new, &old);
    retitled(&written(&new), "Bring the blue cable");
    exchange(&new, &old);
    assert_eq!(title(&items(&old)), "Bring the blue cable");
    // …edited by the old one, and by the new one again.
    retitled(&items(&old), "Bring both cables");
    exchange(&new, &old);
    assert_eq!(title(&written(&new)), "Bring both cables");
    retitled(&written(&new), "Bring both cables and tape");
    exchange(&new, &old);
    assert_eq!(title(&items(&old)), "Bring both cables and tape");
    assert_eq!(title(&written(&new)), "Bring both cables and tape");
    // …and back to the words it began with, then on from there.
    retitled(&items(&old), "Bring the cable");
    exchange(&new, &old);
    retitled(&written(&new), "Bring the cable é, too");
    exchange(&new, &old);
    assert_eq!(title(&written(&new)), "Bring the cable é, too");
    // …and emptied by the old one.
    retitled(&items(&old), "");
    exchange(&new, &old);
    retitled(&written(&new), "Nothing to bring");
    exchange(&new, &old);
    assert_eq!(title(&items(&old)), "Nothing to bring");
}

#[test]
fn two_devices_editing_what_an_older_version_wrote_over_a_text_have_its_words_once() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&written(&phone), &[], &[note("a", "Bring the cable")]);
    exchange(&phone, &laptop);
    retitled(&items(&laptop), "Budget 200");
    exchange(&phone, &laptop);
    retitled(&written(&phone), "Budget 200\ncall before five");
    retitled(&written(&laptop), "Budget 200\nask Ana");
    exchange(&phone, &laptop);
    let now = title(&written(&phone));
    assert_eq!(now, title(&written(&laptop)));
    assert_eq!(now.matches("Budget 200").count(), 1, "{now}");
    assert!(now.contains("call before five") && now.contains("ask Ana"), "{now}");
    assert!(!now.contains("cable"), "{now}");
}

#[test]
fn a_text_can_be_emptied_and_written_again() {
    let document = Document::local();
    let items = written(&document);
    put(&items, &[], &[note("a", "Bring the cable")]);
    retitled(&items, "");
    assert_eq!(title(&items), "");
    retitled(&items, "Nothing to bring");
    assert_eq!(title(&items), "Nothing to bring");
}

#[test]
fn the_same_text_created_on_two_devices_is_there_once() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    for device in [&phone, &laptop] {
        put(&written(device), &[], &[note("a", "Call before five")]);
    }
    exchange(&phone, &laptop);
    assert_eq!(title(&written(&phone)), "Call before five");
    assert_eq!(title(&written(&laptop)), "Call before five");
}

#[test]
fn a_time_corrected_on_two_devices_is_not_a_time_nobody_wrote() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&written(&phone), &[], &[note("a", "Call at 10:00")]);
    exchange(&phone, &laptop);
    retitled(&written(&phone), "Call at 11:30");
    retitled(&written(&laptop), "Call at 12:15");
    exchange(&phone, &laptop);
    let now = title(&written(&phone));
    assert_eq!(now, title(&written(&laptop)));
    assert!(now.contains("11:30") || now.contains("12:15"), "{now}");
}

#[test]
fn words_that_arrive_while_a_text_is_being_edited_stay() {
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    put(&written(&phone), &[], &[note("a", "Bring the cable")]);
    exchange(&phone, &laptop);
    let read_by_phone = written(&phone).read::<Note>();
    retitled(&written(&laptop), "Bring the cable\nbudget 200");
    exchange(&phone, &laptop);
    put(&written(&phone), &read_by_phone, &[note("a", "Bring the cable\ncall before five")]);
    let now = title(&written(&phone));
    assert!(now.contains("budget 200") && now.contains("call before five"), "{now}");
}

#[test]
fn an_item_deleted_and_added_again_has_only_the_tags_it_is_added_with() {
    let document = Document::local();
    let items = items(&document);
    let tagged = Note {
        tags: ["home".to_string()].into(),
        ..note("a", "Write")
    };
    put(&items, &[], std::slice::from_ref(&tagged));
    put(&items, std::slice::from_ref(&tagged), &[]);
    put(&items, &[], &[note("a", "Write")]);
    assert_eq!(items.read::<Note>(), vec![note("a", "Write")]);
}

#[test]
fn a_change_made_beside_a_document_is_handed_to_whatever_carries_it() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (phone, laptop) = (Document::local_peer(1), Document::local_peer(2));
    let (taking, sending) = (phone.doc.clone(), sent.clone());
    let carried = phone.clone().with_merge(Arc::new(move |change: &[u8]| {
        taking.import(change).unwrap();
        sending.lock().unwrap().push(change.to_vec());
    }));
    put(&written(&carried), &[], &[note("a", "Call before five")]);
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "all the texts of one write go as one change");
    // Without it the rest of the write would wait for something never sent.
    laptop.doc.import(&sent[0]).unwrap();
    exchange(&carried, &laptop);
    assert_eq!(title(&written(&laptop)), "Call before five");
}

#[test]
fn an_item_begun_as_the_same_copy_on_two_devices_keeps_what_each_changed() {
    let copy = note("a", "Service");
    for (one, other) in [(1, 2), (2, 1)] {
        let (phone, laptop) = (Document::local_peer(one), Document::local_peer(other));
        let changed = [
            Note {
                title: "Carols".into(),
                ..copy.clone()
            },
            Note {
                due: Some("2026-12-20".into()),
                ..copy.clone()
            },
        ];
        for (device, changed) in [&phone, &laptop].into_iter().zip(&changed) {
            assert!(written(device).begin("a", &copy));
            put(&written(device), std::slice::from_ref(&copy), std::slice::from_ref(changed));
        }
        exchange(&phone, &laptop);
        let both = Note {
            due: Some("2026-12-20".into()),
            ..changed[0].clone()
        };
        assert_eq!(written(&phone).read::<Note>(), vec![both.clone()]);
        assert_eq!(written(&laptop).read::<Note>(), vec![both]);
        assert!(!written(&phone).begin("a", &copy), "it is there");
        put(&written(&phone), &written(&phone).read::<Note>(), &[]);
        assert!(!written(&phone).begin("a", &copy), "and what it once held stays hidden");
    }
}
