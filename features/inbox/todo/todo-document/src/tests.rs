use std::collections::BTreeSet;

use document_items::{
    Document, Items,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use link::Link;
use people::Person;
use time::{Date, Instant};
use todo::{Anchor, Repeat, Status, Todo, TodoAction, TodoId, Todos};
use todo_conformance::random::{self, Dice, the_rules_hold};

use super::{ROOT, SETS, TodoDocument, held};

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

fn complete(name: &str) -> TodoAction {
    TodoAction::Complete {
        id: id(name),
        on: day("2026-12-11"),
    }
}

fn child(name: &str, parent: &str) -> Todo {
    Todo {
        parent: Some(id(parent)),
        ..todo(name)
    }
}

fn devices(count: u64) -> (Vec<TodoDocument>, Network) {
    devices_in(count, 23)
}

/// Devices whose network loses and holds back other messages for each `seed`.
fn devices_in(count: u64, seed: u64) -> (Vec<TodoDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), seed);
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
        assert_eq!(device.get(id("a")).unwrap().contexts, BTreeSet::from(["phone".to_string()]));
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

/// Both devices send what they did and hear of the other's.
fn sync(network: &mut Network) {
    network.send();
    network.deliver(Weather::STORMY);
    meet(network);
}

fn status(device: &TodoDocument, name: &str) -> Status {
    device.get(id(name)).expect("it's there").status
}

/// The devices read the same list, with the rules true of it.
fn agree(devices: &[TodoDocument]) {
    let first = devices[0].list();
    the_rules_hold(&first);
    for device in devices {
        assert_eq!(device.list(), first);
    }
}

#[test]
fn the_last_two_subtasks_done_on_two_devices_finish_the_parent_on_both() {
    let (devices, mut network) = shared(vec![add(todo("parent")), add(child("a", "parent")), add(child("b", "parent"))]);
    devices[0].execute(complete("a")).unwrap();
    devices[1].execute(complete("b")).unwrap();
    assert_eq!(
        status(&devices[0], "parent"),
        Status::Open,
        "one is still to do, as far as it knows"
    );
    sync(&mut network);
    agree(&devices);
    for device in &devices {
        let parent = device.get(id("parent")).unwrap();
        assert_eq!((parent.status, parent.completed_on), (Status::Done, Some(day("2026-12-11"))));
    }
}

#[test]
fn a_subtask_reopened_on_one_device_opens_the_parent_the_other_finished() {
    let (devices, mut network) = shared(vec![
        add(todo("parent")),
        add(child("a", "parent")),
        add(child("b", "parent")),
        complete("a"),
    ]);
    devices[0].execute(complete("b")).unwrap();
    assert_eq!(status(&devices[0], "parent"), Status::Done);
    devices[1].execute(TodoAction::Reopen { id: id("a") }).unwrap();
    sync(&mut network);
    agree(&devices);
    assert_eq!(
        status(&devices[0], "parent"),
        Status::Open,
        "so the open subtask is not left on its own"
    );
    // Finishing it finishes the parent, though nobody touched the parent since.
    devices[0].execute(complete("a")).unwrap();
    sync(&mut network);
    agree(&devices);
    assert_eq!(status(&devices[1], "parent"), Status::Done);
}

#[test]
fn a_parent_opened_by_hand_stays_open_whatever_the_other_device_edits() {
    let (devices, mut network) = shared(vec![add(todo("parent")), add(child("a", "parent")), add(child("b", "parent"))]);
    devices[0].execute(complete("a")).unwrap();
    devices[1].execute(complete("b")).unwrap();
    sync(&mut network);
    // Finished by both together; no device ever wrote that down.
    assert_eq!(status(&devices[1], "parent"), Status::Done);
    devices[1].execute(TodoAction::Reopen { id: id("parent") }).unwrap();
    for name in ["x", "y", "z"] {
        devices[0].execute(add(todo(name))).unwrap();
    }
    assert_eq!(
        held(&devices[0].items).get(&id("parent")).unwrap().status,
        Status::Open,
        "an edit elsewhere doesn't write what was only worked out"
    );
    sync(&mut network);
    agree(&devices);
    assert_eq!(status(&devices[0], "parent"), Status::Open);
}

#[test]
fn a_parent_two_devices_finished_stays_finished_when_its_subtasks_are_deleted() {
    let (devices, mut network) = shared(vec![add(todo("parent")), add(child("a", "parent")), add(child("b", "parent"))]);
    devices[0].execute(complete("a")).unwrap();
    devices[1].execute(complete("b")).unwrap();
    sync(&mut network);
    for name in ["a", "b"] {
        devices[0].execute(TodoAction::Delete { id: id(name) }).unwrap();
        assert_eq!(status(&devices[0], "parent"), Status::Done);
    }
    sync(&mut network);
    agree(&devices);
}

#[test]
fn two_to_dos_put_under_each_other_on_two_devices_are_both_still_there() {
    let (devices, mut network) = shared(vec![add(todo("a")), add(todo("b"))]);
    let under = |name: &str, parent: &str| TodoAction::SetParent {
        id: id(name),
        parent: Some(id(parent)),
    };
    devices[0].execute(under("a", "b")).unwrap();
    devices[1].execute(under("b", "a")).unwrap();
    sync(&mut network);
    agree(&devices);
    let list = devices[0].list();
    assert_eq!(
        list.iter().filter(|todo| todo.parent.is_none()).count(),
        1,
        "one is on top, the other under it"
    );
}

#[test]
fn a_to_do_done_on_one_device_and_waited_on_from_another_no_longer_names_who() {
    let (devices, mut network) = shared(vec![add(todo("a"))]);
    devices[1]
        .execute(TodoAction::WaitOn {
            id: id("a"),
            person: Person::named("Sam").unwrap(),
            asked_on: day("2026-12-01"),
        })
        .unwrap();
    // The phone is well ahead, so its word is the last one.
    for name in ["x", "y", "z"] {
        devices[0].execute(add(todo(name))).unwrap();
    }
    devices[0].execute(complete("a")).unwrap();
    sync(&mut network);
    agree(&devices);
    let done = devices[1].get(id("a")).unwrap();
    assert_eq!((done.status, done.waiting.clone()), (Status::Done, None));
    // So a whole-row change of it is not refused.
    devices[1].execute(TodoAction::Replace { todo: done }).unwrap();
}

#[test]
fn a_repeating_to_do_done_twice_on_the_phone_is_not_asked_for_again_by_the_laptop() {
    let weekly = Todo {
        repeat: Some(Repeat::new("FREQ=WEEKLY", Anchor::Scheduled).unwrap()),
        due: Some(day("2026-12-07")),
        ..todo("weekly")
    };
    let done = |on: &str| TodoAction::Complete {
        id: id("weekly"),
        on: day(on),
    };
    let (devices, mut network) = shared(vec![add(weekly)]);
    devices[0].execute(done("2026-12-07")).unwrap();
    devices[0].execute(done("2026-12-14")).unwrap();
    // The laptop only did the first, after many other edits: its due date wins.
    for name in ["x", "y", "z"] {
        devices[1].execute(add(todo(name))).unwrap();
    }
    devices[1].execute(done("2026-12-07")).unwrap();
    sync(&mut network);
    let written = held(&devices[0].items);
    assert_eq!(
        written.get(&id("weekly")).unwrap().due,
        Some(day("2026-12-14")),
        "a week already done"
    );
    agree(&devices);
    assert_eq!(devices[0].get(id("weekly")).unwrap().due, Some(day("2026-12-21")));
}

#[test]
fn links_added_on_two_devices_are_both_kept_and_one_taken_off_stays_off() {
    let set = |target: &str, on: bool| TodoAction::SetLink {
        id: id("a"),
        link: Link::to(target).unwrap(),
        on,
    };
    let (devices, mut network) = shared(vec![
        add(Todo {
            links: vec![Link::to("doc:old").unwrap()],
            ..todo("a")
        }),
        set("doc:chart", true),
    ]);
    devices[0].execute(set("doc:venue", true)).unwrap();
    devices[0].execute(set("doc:old", false)).unwrap();
    devices[1].execute(set("doc:setlist", true)).unwrap();
    sync(&mut network);
    agree(&devices);
    let links = devices[1].get(id("a")).unwrap().links;
    let targets: BTreeSet<&str> = links.iter().map(Link::target).collect();
    assert_eq!(targets, BTreeSet::from(["doc:chart", "doc:setlist", "doc:venue"]));
}

#[test]
fn a_context_an_older_app_stored_with_its_mark_is_the_same_context() {
    let document = Document::local();
    let older = Todo {
        contexts: BTreeSet::from(["@home".to_string()]),
        ..todo("a")
    };
    Items::new(document.clone(), ROOT, SETS).write([], [&older], |todo: &Todo| todo.id.0.clone());
    let todos = TodoDocument::new(document);
    assert_eq!(todos.get(id("a")).unwrap().contexts, BTreeSet::from(["home".to_string()]));
    todos
        .execute(TodoAction::SetContext {
            id: id("a"),
            context: "home".into(),
            on: false,
        })
        .unwrap();
    assert!(
        todos.get(id("a")).unwrap().contexts.is_empty(),
        "it is taken off, however it was stored"
    );
}

/// `count` devices, `rounds` times over: each does what it likes for some
/// days, hearing some of what the others did, and then they all meet.
fn days_apart(count: u64, rounds: u64) {
    for round in 0..rounds {
        let mut dice = Dice(round);
        let (devices, mut network) = devices_in(count, 2 * round + 1);
        for day in 0..4 {
            for (who, device) in devices.iter().enumerate() {
                for step in 0..dice.roll(7) {
                    do_something(&mut dice, device, &format!("t{day}-{who}-{step}"));
                }
            }
            network.send();
            network.deliver(Weather::STORMY);
            for device in &devices {
                the_rules_hold(&device.list());
            }
        }
        meet(&mut network);
        agree(&devices);
    }
}

/// One random action, which must do what the rule says; sometimes undone,
/// which must leave the list as it was.
fn do_something(dice: &mut Dice, device: &TodoDocument, fresh: &str) {
    let before = device.list();
    let action = random::action(dice, &before, fresh);
    let expected = before.apply(&action);
    assert_eq!(device.execute(action.clone()), expected.clone().map(drop), "{action:?}");
    assert_eq!(device.list(), expected.unwrap_or_else(|_| before.clone()), "{action:?}");
    if dice.roll(6) == 0
        && let Some(undo) = before.undo_of(&action)
    {
        device.execute(undo).expect("it can be taken back");
        assert_eq!(device.list(), before, "{action:?} taken back");
    }
}

#[test]
fn two_devices_that_did_anything_while_apart_read_the_same_sensible_list() {
    days_apart(2, 30);
}

#[test]
fn three_devices_that_did_anything_while_apart_read_the_same_sensible_list() {
    days_apart(3, 20);
}

#[test]
fn when_nobody_opens_anything_again_a_parent_is_finished_once_its_subtasks_are() {
    for round in 0..20 {
        let mut dice = Dice(round);
        let (devices, mut network) = devices_in(3, 2 * round + 1);
        for day in 0..4 {
            for (who, device) in devices.iter().enumerate() {
                for step in 0..dice.roll(6) {
                    let ids = device.list().ids();
                    let action = if ids.is_empty() || dice.roll(3) == 0 {
                        add(Todo {
                            parent: (!ids.is_empty()).then(|| dice.pick(&ids)),
                            ..todo(&format!("t{day}-{who}-{step}"))
                        })
                    } else {
                        complete(&dice.pick(&ids).0)
                    };
                    // Refused when it is already done.
                    let _ = device.execute(action);
                }
            }
            network.send();
            network.deliver(Weather::STORMY);
        }
        meet(&mut network);
        agree(&devices);
        let list = devices[0].list();
        for parent in list.iter() {
            let subtasks = list.children(&parent.id);
            if !subtasks.is_empty() && subtasks.iter().all(|subtask| !subtask.is_open()) {
                assert!(!parent.is_open(), "round {round}: {parent:?} is left open");
            }
        }
    }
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

#[test]
fn a_parent_opened_by_hand_stays_open_though_the_other_device_renames_it() {
    let (devices, mut network) = shared(vec![add(todo("parent")), add(child("a", "parent")), add(child("b", "parent"))]);
    devices[0].execute(complete("a")).unwrap();
    devices[1].execute(complete("b")).unwrap();
    sync(&mut network);
    assert_eq!(status(&devices[1], "parent"), Status::Done);
    devices[1].execute(TodoAction::Reopen { id: id("parent") }).unwrap();
    devices[0]
        .execute(TodoAction::SetTitle {
            id: id("parent"),
            title: "Renamed".into(),
        })
        .unwrap();
    sync(&mut network);
    agree(&devices);
    assert_eq!(status(&devices[0], "parent"), Status::Open);
}

#[test]
fn a_parent_opened_again_by_an_older_app_is_open_here_too() {
    let (devices, mut network) = shared(vec![add(todo("p")), add(child("a", "p")), complete("a")]);
    let was = held(&devices[1].items).get(&id("p")).unwrap().clone();
    // What origin/main's Reopen writes: no turn.
    let opened = Todo {
        status: Status::Open,
        completed_on: None,
        ..was.clone()
    };
    devices[1].items.write([&was], [&opened], |todo: &Todo| todo.id.0.clone());
    sync(&mut network);
    assert_eq!(status(&devices[0], "p"), Status::Open);
}

#[test]
fn a_week_already_done_on_one_device_is_not_asked_for_again_after_they_meet() {
    let weekly = Todo {
        repeat: Some(Repeat::new("FREQ=WEEKLY;BYDAY=MO", Anchor::Scheduled).unwrap()),
        due: Some(day("2026-12-07")),
        ..todo("weekly")
    };
    let (devices, mut network) = shared(vec![add(weekly)]);
    let complete = |device: &TodoDocument, on: &str| {
        device
            .execute(TodoAction::Complete {
                id: id("weekly"),
                on: day(on),
            })
            .unwrap();
    };
    complete(&devices[0], "2026-12-07");
    complete(&devices[0], "2026-12-14");
    devices[1].execute(add(todo("milk"))).unwrap();
    complete(&devices[1], "2026-12-08");
    network.send();
    meet(&mut network);
    for device in &devices {
        let merged = device.get(id("weekly")).unwrap();
        assert_eq!(merged.completed, BTreeSet::from([day("2026-12-07"), day("2026-12-14")]));
        assert_eq!(merged.due, Some(day("2026-12-21")));
    }
}

#[test]
fn a_to_do_done_on_one_device_waits_on_nobody_once_it_is_opened_again() {
    let (devices, mut network) = shared(vec![add(todo("a"))]);
    devices[0]
        .execute(TodoAction::WaitOn {
            id: id("a"),
            person: people::Person::named("Sam").unwrap(),
            asked_on: day("2026-12-10"),
        })
        .unwrap();
    devices[1]
        .execute(TodoAction::Complete {
            id: id("a"),
            on: day("2026-12-11"),
        })
        .unwrap();
    network.send();
    meet(&mut network);
    devices[0].execute(TodoAction::Reopen { id: id("a") }).unwrap();
    let again = devices[0].get(id("a")).unwrap();
    assert_eq!((again.status, again.waiting), (Status::Open, None));
}

#[test]
fn notes_that_arrive_while_others_are_being_typed_stay() {
    let noted = Todo {
        notes: "Bring the cable".into(),
        ..todo("a")
    };
    let (devices, mut network) = shared(vec![add(noted)]);
    let write = |device: &TodoDocument, notes: &str| {
        let notes = TodoAction::SetNotes {
            id: id("a"),
            notes: notes.into(),
            was: Some("Bring the cable".into()),
        };
        device.execute(notes).unwrap();
    };
    write(&devices[1], "Bring the cable\nbudget 200");
    sync(&mut network);
    write(&devices[0], "Bring the cable\ncall before five");
    sync(&mut network);
    agree(&devices);
    let notes = devices[0].get(id("a")).unwrap().notes;
    assert!(notes.contains("budget 200") && notes.contains("call before five"), "{notes}");
}
