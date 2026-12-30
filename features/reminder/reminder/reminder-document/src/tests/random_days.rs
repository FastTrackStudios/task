//! Two random days on four devices: meetings and to-dos are made, moved,
//! skipped and finished, captures come back and are processed, timers are
//! forgotten; two of the devices are peers whose clocks look now and then;
//! each device hears of the rest only when it syncs, and may restart. After
//! every step nobody is shown a reminder twice, one they dismissed, or one
//! for something that isn't there.

use std::collections::BTreeSet;

use capture::{Capture, CaptureAction, CaptureId, CaptureList, Source};
use document_items::{Document, lossy::Network};
use event::{Calendar, Event, EventAction, EventId, Recurrence, Scope, Window};
use people::Creator;
use reminder::{About, Inputs, Reminder, ReminderAction, Reminders, Rules, day_of, standing, upkeep, window};
use time::{Date, Duration, FixedZones, Instant, When, Zone, Zoned};
use timer::{EntryId, For, TimerAction, TimerLog};
use todo::{Placed, Todo, TodoAction, TodoId, TodoList};

use crate::ReminderDocument;

/// 2026-12-14T09:00:00Z.
const START: i64 = 1_797_238_800;
const STEPS: i64 = 150;
/// The devices before this one are always-on peers.
const PEERS: usize = 2;
const DEVICES: usize = 4;

/// The same numbers on every machine, from a seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % (limit as u64)).expect("an index fits")
    }

    fn pick<T: Clone>(&mut self, from: impl IntoIterator<Item = T>) -> Option<T> {
        let all: Vec<T> = from.into_iter().collect();
        if all.is_empty() {
            None
        } else {
            Some(all[self.below(all.len())].clone())
        }
    }
}

fn rules() -> Rules {
    Rules {
        timer_limit: Duration::hours(1),
        ..Rules::default()
    }
}

/// What reminders are about, as one device knows it.
#[derive(Clone, Default)]
struct Things {
    captures: CaptureList,
    todos: TodoList,
    calendar: Calendar,
    timers: TimerLog,
}

fn timed(start: Instant) -> When {
    let start = Zoned::utc(start);
    When::Timed {
        end: start.plus(Duration::minutes(30)),
        start,
    }
}

impl Things {
    fn event(&mut self, action: &EventAction) {
        self.calendar = self.calendar.apply(&FixedZones, action).expect("the calendar allows it");
    }

    fn todo(&mut self, action: &TodoAction) {
        self.todos = self.todos.apply(action).expect("the to-dos allow it");
    }

    fn timer(&mut self, action: &TimerAction) {
        self.timers = self.timers.apply(action).expect("the timer allows it");
    }

    /// One thing a person does at `now`. A start is never one used before:
    /// `now` is on a ten minute line, and `step` is the seconds past it.
    fn change(&mut self, random: &mut Random, now: Instant, step: i64) {
        let in_minutes = i64::try_from(random.below(7)).expect("small") * 10;
        let start = now.plus(Duration(in_minutes * 60 + step));
        let today = now.utc().expect("a date").date;
        let any_event = random.pick(self.calendar.iter().cloned());
        let open_todo = random.pick(self.todos.iter().filter(|todo| todo.is_open()).cloned());
        let placed = Some(Placed {
            start: Zoned::utc(start),
            length: Duration::minutes(30),
        });
        match random.below(10) {
            0 | 1 => self.event(&EventAction::Add {
                event: Event::new(&format!("event{step}"), &format!("Meeting {step}"), timed(start)),
            }),
            2 => {
                let mut event = Event::new(&format!("daily{step}"), &format!("Daily {step}"), timed(start));
                event.recurrence = Some(Recurrence::new("FREQ=DAILY"));
                self.event(&EventAction::Add { event });
            }
            3 => {
                if let Some(mut event) = any_event {
                    event.when = timed(start);
                    self.event(&EventAction::Replace { event });
                }
            }
            4 => match any_event {
                Some(event) if event.is_recurring() => self.event(&EventAction::Skip {
                    id: event.id,
                    date: today,
                    on: true,
                }),
                Some(event) => self.event(&EventAction::Delete {
                    id: event.id,
                    scope: Scope::All,
                    occurrence: None,
                }),
                None => {}
            },
            5 => {
                let mut todo = Todo::new(&format!("todo{step}"), &format!("To-do {step}"), now);
                todo.placed = placed;
                self.todo(&TodoAction::Add { todo });
            }
            6 => {
                if let Some(todo) = open_todo {
                    self.todo(&TodoAction::Place { id: todo.id, placed });
                }
            }
            7 => {
                if let Some(todo) = open_todo {
                    self.todo(&TodoAction::Complete { id: todo.id, on: today });
                }
            }
            8 => {
                let mut capture = Capture::new(&format!("capture{step}"), "a thought", Source::Ui, now, Creator::nobody());
                capture.resurface_on = Some(today);
                self.captures = self.captures.apply(&CaptureAction::Put { capture }).expect("kept");
                if let Some(waiting) = random.pick(self.captures.iter().filter(|capture| capture.is_open()).cloned()) {
                    let process = CaptureAction::Process {
                        id: waiting.id,
                        into: None,
                    };
                    self.captures = self.captures.apply(&process).expect("processed");
                }
            }
            _ if self.timers.running().is_some() => self.timer(&TimerAction::Stop {
                at: now,
                id: None,
                on: None,
            }),
            _ => self.timer(&TimerAction::Start {
                id: EntryId(format!("entry{step}")),
                at: now,
                description: format!("Work {step}"),
                on: For::None,
            }),
        }
    }

    /// Whether what a reminder says is so, worked out another way than the
    /// rule does.
    fn has(&self, about: &About) -> bool {
        match about {
            About::Capture { capture } => self
                .captures
                .get(&CaptureId(capture.clone()))
                .is_some_and(|capture| capture.is_open() && capture.resurface_on.is_some()),
            About::Event { event, starts } => self.has_meeting(event, *starts),
            About::Todo { todo, starts } => self
                .todos
                .get(&TodoId(todo.clone()))
                .is_some_and(|todo| todo.is_open() && todo.placed.as_ref().map(|placed| placed.start.instant) == Some(*starts)),
            About::Timer { entry } => self.timers.get(&EntryId(entry.clone())).is_some_and(|entry| entry.end.is_none()),
        }
    }

    fn has_meeting(&self, event: &str, starts: Instant) -> bool {
        let (stored, date) = match event.split_once('@') {
            Some((series, date)) => (series, Some(date.parse::<Date>().expect("a date"))),
            None => (event, None),
        };
        let Some(kept) = self.calendar.get(&EventId(stored.into())) else {
            return false;
        };
        let When::Timed { start, .. } = &kept.when else { return false };
        match date {
            None => start.instant == starts,
            Some(date) => !kept.except.contains(&date) && starts >= start.instant && (starts.0 - start.instant.0) % 86_400 == 0,
        }
    }

    /// The meetings that aren't repeated and the to-dos that start from
    /// fifteen minutes ago to ten minutes from now.
    fn about_to_start(&self, now: Instant) -> Vec<About> {
        let is_near = |starts: Instant| starts.0 >= now.0 - 900 && starts.0 <= now.0 + 600;
        let meetings = self.calendar.iter().filter(|event| !event.is_recurring()).filter_map(|event| {
            let When::Timed { start, .. } = &event.when else { return None };
            is_near(start.instant).then(|| About::Event {
                event: event.id.0.clone(),
                starts: start.instant,
            })
        });
        let todos = self.todos.iter().filter(|todo| todo.is_open()).filter_map(|todo| {
            let starts = todo.placed.as_ref()?.start.instant;
            is_near(starts).then(|| About::Todo {
                todo: todo.id.0.clone(),
                starts,
            })
        });
        meetings.chain(todos).collect()
    }
}

/// A device: its copy of the reminders, what it knows, and what it has heard
/// was dismissed.
struct Device {
    document: Document,
    reminders: ReminderDocument,
    known: Things,
    dismissed: Vec<Reminder>,
}

impl Device {
    fn new(peer: u64) -> Device {
        let document = Document::local_peer(peer);
        Device {
            reminders: ReminderDocument::new(document.clone()),
            document,
            known: Things::default(),
            dismissed: Vec::new(),
        }
    }

    fn restart(&mut self) {
        self.reminders = ReminderDocument::new(self.document.clone());
    }

    /// `answer` over what this device knows at `now`.
    fn ask<T>(&self, now: Instant, answer: impl FnOnce(&Inputs<'_>) -> T) -> T {
        let (today, today_start) = day_of(now, &Zone::utc(), &FixedZones).expect("UTC is known");
        let (from, to) = window(now, &rules(), &self.reminders.list());
        let upcoming = self.known.calendar.range(&FixedZones, &Window::new(from, to, Zone::utc()), &[]);
        answer(&Inputs {
            now,
            today,
            today_start,
            captures: &self.known.captures,
            todos: &self.known.todos,
            upcoming: &upcoming,
            timers: &self.known.timers,
        })
    }

    fn shown(&self, now: Instant) -> Vec<Reminder> {
        self.ask(now, |inputs| standing(&self.reminders.list(), inputs, &rules()))
    }

    /// The peer's clock looks, and says how much it had to do.
    fn look(&self, now: Instant) -> usize {
        let actions = self.ask(now, |inputs| upkeep(&self.reminders.list(), inputs, &rules()));
        let count = actions.len();
        for action in actions {
            self.reminders.execute(action).expect("the rule allows it");
        }
        count
    }

    fn dismiss(&mut self, reminder: Reminder, now: Instant) {
        self.reminders
            .execute(ReminderAction::DismissShown {
                reminder: reminder.clone(),
                at: now,
            })
            .expect("dismissed");
        self.dismissed.push(reminder);
    }

    /// Whether it was dismissed here or on a device this one heard from: this
    /// reminder, or one for the same timer that ran as long.
    fn heard_dismissed(&self, reminder: &Reminder) -> bool {
        self.dismissed.iter().any(|gone| {
            let same_timer = matches!(reminder.about, About::Timer { .. }) && gone.about == reminder.about;
            gone.id == reminder.id || (same_timer && gone.due >= reminder.due)
        })
    }

    /// What is wrong with what this device shows, if anything.
    fn check(&self, now: Instant) {
        let shown = self.shown(now);
        let abouts: BTreeSet<&About> = shown.iter().map(|reminder| &reminder.about).collect();
        assert_eq!(abouts.len(), shown.len(), "each thing once: {shown:?}");
        for reminder in &shown {
            assert!(self.known.has(&reminder.about), "it isn't there any more: {reminder:?}");
            assert!(!self.heard_dismissed(reminder), "dismissed, and back: {reminder:?}");
            if let About::Event { starts, .. } | About::Todo { starts, .. } = &reminder.about {
                assert!(starts.0 + 900 >= now.0, "long begun: {reminder:?}");
            }
        }
        for about in self.known.about_to_start(now) {
            let was_dismissed = self.dismissed.iter().any(|gone| gone.about == about);
            assert!(was_dismissed || abouts.contains(&about), "nobody is told of {about:?}");
        }
    }
}

/// `device` and the node tell each other everything.
fn sync(device: &mut Device, node: &mut Device) {
    Network::new([device.document.doc.clone(), node.document.doc.clone()], 1).catch_up();
    for gone in device.dismissed.drain(..) {
        if !node.dismissed.contains(&gone) {
            node.dismissed.push(gone);
        }
    }
    device.dismissed.clone_from(&node.dismissed);
    device.known.clone_from(&node.known);
}

fn two_days(seed: u64) {
    let mut random = Random(seed);
    // The node carries the documents; what it knows is what is so.
    let mut node = Device::new(100);
    let mut devices: Vec<Device> = (1..=DEVICES as u64).map(Device::new).collect();
    let mut now = Instant(START);
    for step in 1..=STEPS {
        now = now.plus(Duration::minutes(10 * i64::try_from(random.below(3)).expect("small")));
        node.known.change(&mut random, now, step);

        let at = random.below(DEVICES);
        let device = &mut devices[at];
        match random.below(8) {
            0..=3 => sync(device, &mut node),
            4 => device.restart(),
            _ => {
                let shown = device.shown(now);
                if let Some(reminder) = random.pick(shown) {
                    device.dismiss(reminder, now);
                }
            }
        }
        let peer = random.below(PEERS);
        devices[peer].look(now);
        for device in &devices {
            device.check(now);
        }
    }

    // Everybody meets. The peers put the document in order, one after the
    // other, and then there is nothing left to do.
    for device in &mut devices {
        sync(device, &mut node);
    }
    for peer in devices.iter_mut().take(PEERS) {
        sync(peer, &mut node);
        peer.look(now);
        sync(peer, &mut node);
    }
    for device in &mut devices {
        sync(device, &mut node);
        device.check(now);
        assert_eq!(device.look(now), 0, "a clock that looks again writes nothing");
    }
    let ids = |device: &Device| -> Vec<String> { device.shown(now).into_iter().map(|reminder| reminder.id.0).collect() };
    let first = ids(&devices[0]);
    assert!(devices.iter().all(|device| ids(device) == first), "every device shows the same");
}

#[test]
fn nobody_is_reminded_twice_or_of_something_that_is_gone_however_the_days_go() {
    for seed in 1..=6 {
        two_days(seed * 7_919);
    }
}
