use document_items::{
    Document,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use reminder::{About, Reminder, ReminderAction, ReminderId, Reminders};
use time::Instant;

use super::ReminderDocument;

mod random_days;

reminder_conformance::suite!(|| ReminderDocument::new(Document::local()));

fn id(text: &str) -> ReminderId {
    ReminderId(text.into())
}

fn at(seconds: i64) -> Instant {
    Instant(1_800_000_000 + seconds)
}

fn reminder(name: &str, raised: i64) -> Reminder {
    Reminder {
        id: id(name),
        about: About::Event {
            event: "band".into(),
            starts: at(1_000),
        },
        title: "Band practice".into(),
        due: at(1_000),
        raised: at(raised),
        seen: None,
    }
}

fn raise(name: &str, raised: i64) -> ReminderAction {
    ReminderAction::Raise {
        reminder: reminder(name, raised),
    }
}

fn devices(count: u64) -> (Vec<ReminderDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 23);
    (documents.into_iter().map(ReminderDocument::new).collect(), network)
}

fn meet(network: &mut Network) {
    network.deliver(Weather::default());
    network.catch_up();
    assert!(network.same(), "every device holds the same document");
}

#[test]
fn two_peers_raising_the_same_meeting_leave_one_reminder() {
    let (devices, mut network) = devices(2);
    devices[0].execute(raise("event:band:1", 400)).expect("raised");
    devices[1].execute(raise("event:band:1", 401)).expect("raised");
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.list().len(), 1, "one reminder for one meeting");
    }
    assert_eq!(devices[0].list(), devices[1].list());
}

#[test]
fn a_dismissal_on_the_phone_and_a_raise_of_another_on_the_peer_both_stay_after_lost_messages() {
    let (devices, mut network) = devices(2);
    let (phone, peer) = (&devices[0], &devices[1]);
    peer.execute(raise("a", 10)).expect("raised");
    network.send();
    meet(&mut network);

    phone
        .execute(ReminderAction::Dismiss { id: id("a"), at: at(50) })
        .expect("dismissed");
    peer.execute(raise("b", 60)).expect("raised");
    network.send();
    network.deliver(Weather::STORMY);
    assert!(network.lost() > 0 || network.delivered() > 0);
    meet(&mut network);

    for device in &devices {
        let list = device.list();
        assert_eq!(list.get(&id("a")).and_then(|reminder| reminder.seen), Some(at(50)));
        assert_eq!(list.unseen().len(), 1, "b is waiting to be seen");
    }
}

#[test]
fn a_screen_hears_a_reminder_the_peer_raises() {
    let (devices, mut network) = devices(2);
    let mut on_phone = devices[0].changes();
    assert!(on_phone.next().now_or_never().flatten().is_some_and(|list| list.is_empty()));
    devices[1].execute(raise("a", 10)).expect("raised");
    network.send();
    network.deliver(Weather::default());
    let heard = on_phone.next().now_or_never().flatten().expect("told");
    assert_eq!(heard.unseen().len(), 1);
    assert!(on_phone.next().now_or_never().is_none());
}

#[test]
fn a_raise_that_had_not_heard_of_the_dismissal_does_not_bring_the_reminder_back() {
    let (devices, mut network) = devices(3);
    let (peer, phone, other_peer) = (&devices[0], &devices[1], &devices[2]);
    peer.execute(raise("a", 10)).expect("raised");
    network.send();
    // The phone has heard of it; the other peer has not.
    network.deliver(Weather::default());
    phone
        .execute(ReminderAction::Dismiss { id: id("a"), at: at(50) })
        .expect("dismissed");
    other_peer.execute(raise("a", 20)).expect("raised");
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    for device in &devices {
        assert!(device.list().unseen().is_empty(), "it stays dismissed");
    }
}

#[test]
fn dismissed_on_the_phone_before_the_peer_raised_it_it_stays_dismissed_when_they_meet() {
    let (devices, mut network) = devices(3);
    let (phone, laptop, peer) = (&devices[0], &devices[1], &devices[2]);
    // The phone worked it out itself and it was dismissed there; the peer, not
    // having heard, writes the same one.
    phone
        .execute(ReminderAction::DismissShown {
            reminder: reminder("event:band:1", 400),
            at: at(410),
        })
        .expect("dismissed");
    peer.execute(raise("event:band:1", 420)).expect("raised");
    network.send();
    network.deliver(Weather::STORMY);
    meet(&mut network);
    for device in [phone, laptop, peer] {
        assert_eq!(device.list().len(), 1, "one reminder, whoever made it");
        assert!(device.list().unseen().is_empty(), "and it is dismissed");
    }
}

#[test]
fn one_taken_back_on_the_peer_is_gone_on_the_phone() {
    let (devices, mut network) = devices(2);
    let (phone, peer) = (&devices[0], &devices[1]);
    peer.execute(raise("event:band:1", 400)).expect("raised");
    network.send();
    meet(&mut network);
    assert_eq!(phone.list().unseen().len(), 1);
    peer.execute(ReminderAction::Withdraw { id: id("event:band:1") })
        .expect("withdrawn");
    network.send();
    meet(&mut network);
    assert!(phone.list().is_empty());
}
