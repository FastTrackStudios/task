use std::collections::BTreeSet;

use document_items::{
    Document,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use time::{Date, Instant};
use todo::{Anchor, Repeat, Status, Todo, TodoAction, TodoId, Todos};

use super::TodoDocument;

todo_conformance::suite!(|| TodoDocument::new(Document::local()));

fn id(text: &str) -> TodoId {
    TodoId(text.into())
}

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn todo(name: &str) -> Todo {
    Todo::new(name, &format!("do {name}"), Instant(1_700_000_000))
}

fn add(todo: Todo) -> TodoAction {
    TodoAction::Add { todo }
}

fn devices(count: u64) -> (Vec<TodoDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 23);
    (documents.into_iter().map(TodoDocument::new).collect(), network)
}

fn meet(network: &mut Network) {
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "every device holds the same document");
}

/// Both devices have `first` before they go offline.
fn shared(first: Vec<TodoAction>) -> (Vec<TodoDocument>, Network) {
    let (devices, mut network) = devices(2);
    for action in first {
        devices[0].execute(action).expect("allowed");
    }
    network.send();
    meet(&mut network);
    (devices, network)
}

#[test]
fn the_same_to_do_completed_on_two_devices_is_done_everywhere() {
    let (devices, mut network) = shared(vec![add(todo("a"))]);
    for device in &devices {
        device
            .execute(TodoAction::Complete {
                id: id("a"),
                on: day("2026-12-11"),
            })
            .unwrap();
    }
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.get(id("a")).unwrap().status, Status::Done);
        assert_eq!(device.get(id("a")).unwrap().completed_on, Some(day("2026-12-11")));
    }
    assert_eq!(devices[0].list(), devices[1].list());
}

#[test]
fn a_weekly_to_do_completed_on_both_devices_rolls_forward_once() {
    let weekly = Todo {
        repeat: Some(Repeat::new("FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled).unwrap()),
        due: Some(day("2026-12-07")),
        ..todo("weekly")
    };
    let (devices, mut network) = shared(vec![add(weekly)]);
    for device in &devices {
        device
            .execute(TodoAction::Complete {
                id: id("weekly"),
                on: day("2026-12-07"),
            })
            .unwrap();
    }
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    let (phone, laptop) = (devices[0].get(id("weekly")).unwrap(), devices[1].get(id("weekly")).unwrap());
    assert_eq!(phone, laptop);
    assert_eq!(phone.status, Status::Open, "a repeating to-do is not finished, it rolls on");
    assert_eq!(phone.due, Some(day("2026-12-14")), "to the next Monday, once");
    assert_eq!(
        phone.completed,
        BTreeSet::from([day("2026-12-07")]),
        "the occurrence is recorded once"
    );
}

#[test]
fn a_title_edited_on_one_device_and_a_due_date_on_another_both_stay() {
    let (devices, mut network) = shared(vec![add(todo("a"))]);
    devices[0]
        .execute(TodoAction::SetTitle {
            id: id("a"),
            title: "Sharper title".into(),
        })
        .unwrap();
    devices[1]
        .execute(TodoAction::SetDue {
            id: id("a"),
            due: Some(day("2026-12-20")),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    for device in &devices {
        let merged = device.get(id("a")).unwrap();
        assert_eq!(merged.title, "Sharper title");
        assert_eq!(merged.due, Some(day("2026-12-20")));
    }
}

#[test]
fn tags_added_on_two_devices_are_both_kept_and_one_removed_is_only_that_one() {
    let (devices, mut network) = shared(vec![add(todo("a"))]);
    devices[0]
        .execute(TodoAction::SetTag {
            id: id("a"),
            tag: "home".into(),
            on: true,
        })
        .unwrap();
    devices[1]
        .execute(TodoAction::SetTag {
            id: id("a"),
            tag: "errand".into(),
            on: true,
        })
        .unwrap();
    devices[1]
        .execute(TodoAction::SetContext {
            id: id("a"),
            context: "@phone".into(),
            on: true,
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    let tags: BTreeSet<String> = ["home".to_string(), "errand".to_string()].into();
    for device in &devices {
        assert_eq!(device.get(id("a")).unwrap().tags, tags);
        assert_eq!(device.get(id("a")).unwrap().contexts, BTreeSet::from(["@phone".to_string()]));
    }

    devices[0]
        .execute(TodoAction::SetTag {
            id: id("a"),
            tag: "home".into(),
            on: false,
        })
        .unwrap();
    network.send();
    meet(&mut network);
    assert_eq!(devices[1].get(id("a")).unwrap().tags, BTreeSet::from(["errand".to_string()]));
}

#[test]
fn the_last_two_subtasks_done_on_two_devices_leave_the_same_list_on_both() {
    // The rule that completes a parent runs when someone acts; a merge does
    // not run it. Each device completed one child while the other was still
    // open, so neither completed the parent: after they meet both children
    // are done and the parent is open, the same on every device.
    let (devices, mut network) = shared(vec![
        add(todo("parent")),
        add(Todo {
            parent: Some(id("parent")),
            ..todo("a")
        }),
        add(Todo {
            parent: Some(id("parent")),
            ..todo("b")
        }),
    ]);
    devices[0]
        .execute(TodoAction::Complete {
            id: id("a"),
            on: day("2026-12-11"),
        })
        .unwrap();
    devices[1]
        .execute(TodoAction::Complete {
            id: id("b"),
            on: day("2026-12-11"),
        })
        .unwrap();
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    assert_eq!(devices[0].list(), devices[1].list());
    assert_eq!(devices[0].get(id("a")).unwrap().status, Status::Done);
    assert_eq!(devices[0].get(id("b")).unwrap().status, Status::Done);
    assert_eq!(devices[0].get(id("parent")).unwrap().status, Status::Open);
    // The next time someone acts on a child the rule sees both done.
    devices[0].execute(TodoAction::Reopen { id: id("a") }).unwrap();
    devices[0]
        .execute(TodoAction::Complete {
            id: id("a"),
            on: day("2026-12-12"),
        })
        .unwrap();
    assert_eq!(devices[0].get(id("parent")).unwrap().status, Status::Done);
}

#[test]
fn three_devices_adding_completing_and_reopening_over_a_lossy_network_agree_in_the_end() {
    let (devices, mut network) = devices(3);
    let mut made = BTreeSet::new();
    for round in 0..6 {
        for (who, device) in devices.iter().enumerate() {
            let name = format!("t{round}-{who}");
            device.execute(add(todo(&name))).unwrap();
            made.insert(name);
            // Also touch what is already there, which may not be here yet.
            let known: Vec<TodoId> = device.list().iter().map(|todo| todo.id.clone()).collect();
            if let Some(target) = known.get((round as usize + who) % known.len().max(1)) {
                let action = if round % 2 == 0 {
                    TodoAction::Complete {
                        id: target.clone(),
                        on: day("2026-12-11"),
                    }
                } else {
                    TodoAction::Reopen { id: target.clone() }
                };
                // A refusal is the rule's (already finished, not finished).
                let _ = device.execute(action);
            }
        }
        network.send();
        network.deliver(Weather::STORMY);
    }
    assert!(network.lost() > 0);
    meet(&mut network);
    let first = devices[0].list();
    let ids: BTreeSet<String> = first.iter().map(|todo| todo.id.0.clone()).collect();
    assert_eq!(ids, made, "every to-do ever added is there");
    for device in &devices {
        assert_eq!(device.list(), first);
    }
}

#[test]
fn a_subscriber_on_one_device_hears_what_another_device_added() {
    let (devices, mut network) = devices(2);
    let mut on_laptop = devices[1].changes();
    assert!(on_laptop.next().now_or_never().flatten().is_some_and(|list| list.is_empty()));
    devices[0].execute(add(todo("a"))).unwrap();
    network.send();
    network.deliver(Weather::default());
    let heard = on_laptop.next().now_or_never().flatten().expect("told");
    assert!(heard.get(&id("a")).is_some());
    assert!(on_laptop.next().now_or_never().is_none());
}
