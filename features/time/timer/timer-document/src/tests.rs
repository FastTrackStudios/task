use document_items::{
    Document,
    lossy::{Network, Weather},
};
use futures_util::{FutureExt, StreamExt};
use time::Instant;
use timer::{Entry, EntryChange, EntryId, For, TimerAction, TimerLog, Timers};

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

fn stop(seconds: i64) -> TimerAction {
    TimerAction::Stop {
        at: at(seconds),
        id: None,
        on: None,
    }
}

fn finish(todo: &str, seconds: i64) -> TimerAction {
    TimerAction::Finish {
        on: For::Todo(todo.into()),
        at: at(seconds),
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
    phone.execute(stop(300)).unwrap();
    laptop.execute(stop(310)).unwrap();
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

    phone.execute(stop(400)).unwrap();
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

#[test]
fn a_clock_started_and_stopped_offline_closes_the_one_the_other_device_was_running() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    phone.execute(start("mix", 0, For::Todo("mix".into()))).unwrap();
    laptop.execute(start("email", 3600, For::None)).unwrap();
    laptop.execute(stop(5400)).unwrap();
    network.send();
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.get(id("mix")).unwrap().end, Some(at(3600)));
        assert_eq!(device.get(id("email")).unwrap().end, Some(at(5400)));
        assert!(device.log().running().is_none());
    }
}

#[test]
fn a_todo_finished_on_the_phone_ends_the_clock_the_laptop_had_on_it() {
    let (devices, mut network) = devices(2);
    let (phone, laptop) = (&devices[0], &devices[1]);
    laptop.execute(start("a", 0, For::Todo("mix".into()))).unwrap();
    phone.execute(finish("mix", 1800)).unwrap();
    assert!(laptop.log().running().is_some(), "the laptop hasn't heard");
    network.send();
    meet(&mut network);
    for device in &devices {
        let log = device.log();
        assert!(log.running().is_none());
        assert_eq!(
            log.get(&id("a")).unwrap().end,
            Some(at(1800)),
            "half an hour, however late they met"
        );
    }
    // The next action writes it down, and it still reads the same.
    laptop.execute(start("b", 36_000, For::None)).unwrap();
    network.send();
    meet(&mut network);
    assert_eq!(phone.get(id("a")).unwrap().end, Some(at(1800)));
}

#[test]
fn a_todo_finished_on_both_devices_ends_the_clock_at_the_first_of_the_two() {
    let (devices, mut network) = devices(3);
    devices[2].execute(start("a", 0, For::Todo("mix".into()))).unwrap();
    devices[0].execute(finish("mix", 1800)).unwrap();
    devices[1].execute(finish("mix", 3600)).unwrap();
    network.send();
    meet(&mut network);
    for device in &devices {
        assert_eq!(device.get(id("a")).unwrap().end, Some(at(1800)));
    }
}

#[test]
fn an_older_version_still_finds_every_field_it_knows_where_it_was() {
    let document = Document::local();
    let timers = TimerDocument::new(document.clone());
    timers.execute(start("a", 0, For::Todo("mix".into()))).unwrap();
    timers.execute(finish("mix", 60)).unwrap();
    let kept = document_items::deep(&document.doc);
    let entry = &kept["entries"]["a"];
    assert_eq!(entry["start"].as_i64(), Some(at(0).0));
    assert_eq!(entry["end"].as_i64(), Some(at(60).0), "the stop is written, not only read");
    assert_eq!(entry["for"].as_str(), Some("todo:mix"));
}

// ── any day, any order ──────────────────────────────────────────────────

/// Numbers that look random and are the same on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// A day of `devices` starting, stopping, switching, logging and finishing
/// at random, `minutes_fast` saying how far each one's clock is ahead, with a
/// network that loses and reorders what they tell each other. Returns them
/// once they have all met, and the stretches logged by hand.
fn a_day(minutes_fast: &[i64], seed: u64) -> (Vec<TimerDocument>, Vec<(EntryId, i64, i64)>) {
    let (devices, mut network) = devices(minutes_fast.len() as u64);
    let mut dice = Dice(seed * 2 + 1);
    let mut by_hand = Vec::new();
    let mut now = 0;
    for step in 0..60 {
        now += 1 + dice.roll(900) as i64;
        let who = dice.roll(devices.len() as u64) as usize;
        let here = now + minutes_fast[who] * 60;
        let name = format!("e{step}");
        let todo = For::Todo(format!("t{}", dice.roll(3)));
        let action = match dice.roll(9) {
            0 | 1 => start(&name, here, todo),
            2 | 3 => TimerAction::Switch {
                id: id(&name),
                at: at(here),
                description: String::new(),
                on: todo,
            },
            4 => stop(here),
            5 => TimerAction::Stop {
                at: at(here),
                id: None,
                on: Some(todo),
            },
            6 => TimerAction::Finish { on: todo, at: at(here) },
            7 => {
                let from = here - dice.roll(4000) as i64;
                by_hand.push((id(&name), from, here));
                TimerAction::Log {
                    id: id(&name),
                    start: at(from),
                    end: at(here),
                    description: String::new(),
                    on: todo,
                }
            }
            _ => {
                network.send();
                network.deliver(Weather::STORMY);
                continue;
            }
        };
        // Refused is fine: a second start, a stop with nothing running.
        let _ = devices[who].execute(action);
    }
    network.send();
    meet(&mut network);
    (devices, by_hand)
}

fn every_device_reads_one_settled_log(devices: &[TimerDocument]) -> TimerLog {
    let log = devices[0].log();
    for device in devices {
        assert_eq!(device.log(), log, "every device reads the same");
    }
    assert_eq!(log.settled(), log, "settling again changes nothing");
    let open: Vec<&Entry> = log.iter().filter(|entry| entry.is_running()).collect();
    assert!(open.len() <= 1, "at most one runs: {open:?}");
    assert_eq!(log.running().as_ref(), open.first().copied());
    log
}

#[test]
fn whatever_two_or_three_devices_do_apart_no_clock_lies_over_another() {
    for seed in 1..=25 {
        for minutes_fast in [&[0, 0][..], &[0, 0, 0]] {
            let (devices, by_hand) = a_day(minutes_fast, seed);
            let log = every_device_reads_one_settled_log(&devices);

            let mut clocks: Vec<&Entry> = log.iter().filter(|entry| entry.clocked.is_some()).collect();
            clocks.sort_by_key(|entry| entry.start);
            for pair in clocks.windows(2) {
                let end = pair[0].end.expect("only the last can run");
                assert!(end <= pair[1].start, "seed {seed}: {:?} lies over {:?}", pair[0], pair[1]);
            }
            for finished in log.finished() {
                for entry in clocks.iter().filter(|entry| entry.on == finished.on) {
                    let after = finished.at.range(entry.start..).next();
                    assert!(
                        after.is_none_or(|at| entry.end.is_some_and(|end| end <= *at)),
                        "seed {seed}: {entry:?} runs past when it was finished"
                    );
                }
            }
            for (name, from, to) in by_hand {
                let entry = log.get(&name).expect("time logged by hand is kept");
                assert_eq!((entry.start, entry.end), (at(from), Some(at(to))), "as it was logged");
            }
        }
    }
}

#[test]
fn devices_whose_clocks_disagree_still_read_the_same_log_with_one_running() {
    for seed in 1..=25 {
        for minutes_fast in [&[0, 7][..], &[0, 45, -20]] {
            let (devices, _) = a_day(minutes_fast, seed);
            every_device_reads_one_settled_log(&devices);
        }
    }
}
