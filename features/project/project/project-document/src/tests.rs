use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

use futures_util::{FutureExt, StreamExt};
use loro::{ExportMode, LoroDoc, VersionVector};
use project::{App, Part, PartId, ProjectAction, ProjectError, ProjectId, Projects, State};

use super::*;

// ── a source of documents, and a network that loses messages ────────────

/// Project documents in memory: made when opened, listed once they exist.
/// Cloning gives another handle to the same documents.
type Watcher = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Replica {
    peer: u64,
    docs: Arc<Mutex<BTreeMap<ProjectId, LoroDoc>>>,
    watchers: Arc<Mutex<Vec<Watcher>>>,
}

impl Replica {
    fn new(peer: u64) -> Replica {
        Replica {
            peer,
            docs: Arc::default(),
            watchers: Arc::default(),
        }
    }

    fn doc(&self, id: &str) -> LoroDoc {
        self.docs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&ProjectId(id.into()))
            .cloned()
            .expect("opened")
    }
}

impl ProjectSource for Replica {
    fn ids(&self) -> Vec<ProjectId> {
        self.docs.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect()
    }

    fn open(&self, id: &ProjectId) -> Handle {
        let (doc, fresh) = {
            let mut docs = self.docs.lock().unwrap_or_else(PoisonError::into_inner);
            match docs.get(id) {
                Some(doc) => (doc.clone(), false),
                None => {
                    let doc = LoroDoc::new();
                    doc.set_peer_id(self.peer).expect("a new document takes a peer id");
                    docs.insert(id.clone(), doc.clone());
                    (doc, true)
                }
            }
        };
        if fresh {
            let told: Vec<_> = self.watchers.lock().unwrap_or_else(PoisonError::into_inner).clone();
            for told in told {
                told();
            }
        }
        {
            let committing = doc.clone();
            Handle::new(doc, Arc::new(move || committing.commit()))
        }
    }

    fn watch(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        self.watchers.lock().unwrap_or_else(PoisonError::into_inner).push(changed);
    }
}

/// A copy, the updates it has made and not yet sent, and its hold on them.
type Copy = (LoroDoc, Arc<Mutex<Vec<Vec<u8>>>>, loro::Subscription);

/// Copies of one document, and messages between them that are lost,
/// repeated and late. Each commit is one message; loss is made good by each
/// copy asking the others for what it lacks.
struct Network {
    copies: Vec<Copy>,
    flight: Vec<(usize, Vec<u8>)>,
    random: u64,
    lost: usize,
}

impl Network {
    fn new(docs: Vec<LoroDoc>, seed: u64) -> Network {
        let copies = docs
            .into_iter()
            .map(|doc| {
                let outbox = Arc::new(Mutex::new(Vec::new()));
                let writing = outbox.clone();
                let subscription = doc.subscribe_local_update(Box::new(move |bytes| {
                    writing.lock().unwrap_or_else(PoisonError::into_inner).push(bytes.clone());
                    true
                }));
                (doc, outbox, subscription)
            })
            .collect();
        Network {
            copies,
            flight: Vec::new(),
            random: seed | 1,
            lost: 0,
        }
    }

    fn next(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }

    fn send(&mut self) {
        for from in 0..self.copies.len() {
            let made = std::mem::take(&mut *self.copies[from].1.lock().unwrap_or_else(PoisonError::into_inner));
            for bytes in made {
                for to in (0..self.copies.len()).filter(|to| *to != from) {
                    self.flight.push((to, bytes.clone()));
                }
            }
        }
    }

    /// A quarter lost, a fifth late, a fifth twice, in a shuffled order.
    fn storm(&mut self) {
        let mut flight = std::mem::take(&mut self.flight);
        for at in (1..flight.len()).rev() {
            let other = usize::try_from(self.next() % (at as u64 + 1)).expect("an index");
            flight.swap(at, other);
        }
        for (to, bytes) in flight {
            match self.next() % 100 {
                0..25 => self.lost += 1,
                25..45 => self.flight.push((to, bytes)),
                45..65 => {
                    let _ = self.copies[to].0.import(&bytes);
                    let _ = self.copies[to].0.import(&bytes);
                }
                _ => {
                    let _ = self.copies[to].0.import(&bytes);
                }
            }
        }
    }

    fn calm(&mut self) {
        for (to, bytes) in std::mem::take(&mut self.flight) {
            let _ = self.copies[to].0.import(&bytes);
        }
    }

    fn catch_up(&mut self) {
        for asking in 0..self.copies.len() {
            for answering in (0..self.copies.len()).filter(|other| *other != asking) {
                let has: VersionVector = self.copies[asking].0.oplog_vv();
                let answer = self.copies[answering].0.export(ExportMode::updates(&has)).expect("history exports");
                let _ = self.copies[asking].0.import(&answer);
            }
        }
    }

    /// Whether every copy holds the same document. A root map nothing was
    /// ever written to (one copy read it, another didn't) is not a difference.
    fn same(&self) -> bool {
        let held = |doc: &LoroDoc| match Value::from(doc.get_deep_value()) {
            Value::Object(roots) => roots
                .into_iter()
                .filter(|(_, root)| root.as_object().is_none_or(|fields| !fields.is_empty()))
                .collect::<Map<_, _>>(),
            other => panic!("a document is an object, not {other}"),
        };
        let first = held(&self.copies[0].0);
        self.copies.iter().all(|(doc, ..)| held(doc) == first)
    }

    fn meet(&mut self) {
        self.calm();
        self.catch_up();
        assert!(self.same(), "every copy holds the same document");
    }
}

// ── helpers ─────────────────────────────────────────────────────────────

project_conformance::suite!(|| ProjectDocuments::new(Replica::new(1)));

fn id(text: &str) -> ProjectId {
    ProjectId(text.into())
}

fn create(name: &str) -> ProjectAction {
    ProjectAction::Create {
        id: id("p1"),
        name: name.into(),
        kind: "MusicRecording".into(),
        created: 1_700_000_000_000,
    }
}

fn part(name: &str, label: &str) -> Part {
    Part::new(name, label, "laptop", &format!("Songs/{label}"))
}

/// A Task device and a Drive device, each its own replica. Project `p1` was
/// made on Drive, and Task's copy of it is empty until they meet.
fn task_and_drive() -> (ProjectDocuments, ProjectDocuments, Replica, Replica, Network) {
    let (on_task, on_drive) = (Replica::new(1), Replica::new(2));
    let (task, drive) = (ProjectDocuments::new(on_task.clone()), ProjectDocuments::new(on_drive.clone()));
    drive.execute(App::Drive, create("Amazing Grace")).unwrap();
    // The Task device has not heard of it: an empty copy of its document is
    // all it has until the two meet.
    let task_doc = on_task.open(&id("p1")).doc;
    let network = Network::new(vec![on_drive.doc("p1"), task_doc], 5);
    (task, drive, on_task, on_drive, network)
}

// ── the layout ──────────────────────────────────────────────────────────

#[test]
fn a_project_is_three_maps_one_per_section() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    projects.execute(App::Task, create("Amazing Grace")).unwrap();
    projects
        .execute(
            App::Task,
            ProjectAction::AddPerson {
                id: id("p1"),
                person: "doc:ana".into(),
            },
        )
        .unwrap();
    projects
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("audio", "Audio"),
            },
        )
        .unwrap();
    projects
        .execute(
            App::Drive,
            ProjectAction::ShareWith {
                id: id("p1"),
                org: "church".into(),
                on: true,
            },
        )
        .unwrap();
    projects
        .execute(
            App::Task,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::OnHold,
            },
        )
        .unwrap();

    let deep = Value::from(replica.doc("p1").get_deep_value());
    assert_eq!(deep["core"]["id"], "p1");
    assert_eq!(deep["core"]["name"], "Amazing Grace");
    assert_eq!(deep["core"]["kind"], "MusicRecording");
    assert_eq!(
        deep["core"]["people"],
        json!({ "doc:ana": true }),
        "a set is a map of element to true"
    );
    assert_eq!(deep["work"]["state"], "on_hold");
    assert_eq!(deep["files"]["parts"]["audio"]["label"], "Audio");
    assert_eq!(deep["files"]["parts"]["audio"]["available"], false);
    assert_eq!(deep["files"]["shared_with"], json!({ "church": true }));
}

/// The five words the first apps knew. Any other loses them the whole
/// project.
const FIRST_WORDS: [&str; 5] = ["active", "on_hold", "done", "cancelled", "stale"];

fn set_state(state: State) -> ProjectAction {
    ProjectAction::SetState { id: id("p1"), state }
}

/// The state as an app from before `planned` reads it.
fn state_in_an_older_app(replica: &Replica) -> String {
    let deep = Value::from(replica.doc("p1").get_deep_value());
    let word = deep["work"]["state"].as_str().expect("a word").to_string();
    assert!(FIRST_WORDS.contains(&word.as_str()), "{word} would lose an older app the project");
    word
}

#[test]
fn a_planned_project_is_planned_here_and_on_hold_in_an_app_from_before_there_was_a_word_for_it() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    projects.execute(App::Task, create("Amazing Grace")).unwrap();
    projects.execute(App::Task, set_state(State::Planned)).unwrap();
    assert_eq!(projects.get(id("p1")).unwrap().work.state, State::Planned);
    assert_eq!(state_in_an_older_app(&replica), "on_hold");

    // Begun, paused, and finished: planned is over each time.
    for (state, older) in [
        (State::OnHold, "on_hold"),
        (State::Planned, "on_hold"),
        (State::Active, "active"),
        (State::Done, "done"),
    ] {
        projects.execute(App::Task, set_state(state)).unwrap();
        assert_eq!(projects.get(id("p1")).unwrap().work.state, state);
        assert_eq!(state_in_an_older_app(&replica), older);
    }
}

#[test]
fn an_older_app_that_starts_a_planned_project_has_started_it_here_too() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    projects.execute(App::Task, create("Amazing Grace")).unwrap();
    projects.execute(App::Task, set_state(State::Planned)).unwrap();
    // It knows nothing of `planned`, so it writes the state and leaves that.
    let doc = replica.doc("p1");
    doc.get_map("work").insert("state", "active").unwrap();
    doc.commit();
    assert_eq!(projects.get(id("p1")).unwrap().work.state, State::Active);
}

#[test]
fn a_project_from_a_document_kept_before_planned_reads_as_it_did() {
    for (word, state) in [
        ("active", State::Active),
        ("on_hold", State::OnHold),
        ("done", State::Done),
        ("cancelled", State::Cancelled),
        ("stale", State::Stale),
    ] {
        let doc = LoroDoc::new();
        write(&doc, None, Some(&Project::new(id("p1"), "Album", "", 1_000)));
        doc.get_map("work").insert("state", word).unwrap();
        doc.commit();
        assert_eq!(read(&doc).expect("still a project").work.state, state, "{word}");
    }
}

#[test]
fn a_project_in_a_state_only_a_newer_app_knows_is_still_listed() {
    let doc = LoroDoc::new();
    write(&doc, None, Some(&Project::new(id("p1"), "Album", "", 1_000)));
    doc.get_map("work").insert("state", "archived_for_good").unwrap();
    doc.commit();
    let project = read(&doc).expect("its name is not lost with the word");
    assert_eq!((project.core.name.as_str(), project.work.state), ("Album", State::Active));
}

#[test]
fn dates_moved_on_two_devices_at_once_never_start_after_they_are_due() {
    let (here, there) = (Replica::new(1), Replica::new(2));
    let (laptop, phone) = (ProjectDocuments::new(here.clone()), ProjectDocuments::new(there.clone()));
    let dates = |start: &str, target: &str| ProjectAction::SetDates {
        id: id("p1"),
        start: Some(start.parse().unwrap()),
        target: Some(target.parse().unwrap()),
    };
    laptop.execute(App::Task, create("Album")).unwrap();
    laptop.execute(App::Task, dates("2027-02-01", "2027-06-01")).unwrap();
    let phones = there.open(&id("p1")).doc;
    let mut network = Network::new(vec![here.doc("p1"), phones], 5);
    network.meet();

    // Apart: the laptop puts the start off, the phone brings the end forward.
    laptop.execute(App::Task, dates("2027-05-01", "2027-06-01")).unwrap();
    phone.execute(App::Task, dates("2027-02-01", "2027-03-01")).unwrap();
    network.meet();

    let day = Some("2027-03-01".parse().unwrap());
    for device in [&laptop, &phone] {
        let work = device.get(id("p1")).unwrap().work;
        assert_eq!((work.start, work.target), (day, day));
    }

    // Keep the start as shown, and put the due day off.
    laptop.execute(App::Task, dates("2027-03-01", "2027-06-01")).unwrap();
    assert_eq!(laptop.get(id("p1")).unwrap().work.start, day);
}

#[test]
fn a_planned_project_started_by_an_older_app_and_paused_here_is_on_hold() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    projects.execute(App::Task, create("Amazing Grace")).unwrap();
    projects.execute(App::Task, set_state(State::Planned)).unwrap();
    let doc = replica.doc("p1");
    doc.get_map("work").insert("state", "active").unwrap();
    doc.commit();
    projects.execute(App::Task, set_state(State::OnHold)).unwrap();
    assert_eq!(projects.get(id("p1")).unwrap().work.state, State::OnHold);
}

#[test]
fn each_app_writes_only_its_own_section() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    projects.execute(App::Drive, create("Amazing Grace")).unwrap();
    let sections = |replica: &Replica| {
        let deep = Value::from(replica.doc("p1").get_deep_value());
        (deep["core"].clone(), deep["work"].clone(), deep["files"].clone())
    };

    let before = sections(&replica);
    assert!(
        before.1.as_object().is_none_or(Map::is_empty),
        "a project Drive made has no work section: Task adds it"
    );
    projects
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("audio", "Audio"),
            },
        )
        .unwrap();
    let after = sections(&replica);
    assert_eq!(
        (&before.0, &before.1),
        (&after.0, &after.1),
        "Drive's write left core and work as they were"
    );
    assert_ne!(before.2, after.2);

    projects
        .execute(
            App::Task,
            ProjectAction::SetDates {
                id: id("p1"),
                start: Some("2026-12-01".parse().unwrap()),
                target: None,
            },
        )
        .unwrap();
    let last = sections(&replica);
    assert_eq!(
        (&after.0, &after.2),
        (&last.0, &last.2),
        "Task's write left core and files as they were"
    );
    assert_ne!(after.1, last.1);

    assert_eq!(
        projects.execute(
            App::Task,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("video", "Video")
            }
        ),
        Err(ProjectError::NotYourSection {
            app: App::Task,
            section: project::Section::Files
        }),
        "the contract refuses Task writing Drive's section, and nothing is written"
    );
    assert_eq!(sections(&replica), last);
}

#[test]
fn a_project_removed_is_gone_and_can_be_made_again_clean() {
    let projects = ProjectDocuments::new(Replica::new(1));
    projects.execute(App::Drive, create("Old")).unwrap();
    projects
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("audio", "Audio"),
            },
        )
        .unwrap();
    projects
        .execute(
            App::Task,
            ProjectAction::AddPerson {
                id: id("p1"),
                person: "Ana".into(),
            },
        )
        .unwrap();
    projects
        .execute(
            App::Task,
            ProjectAction::SetState {
                id: id("p1"),
                state: State::Done,
            },
        )
        .unwrap();
    projects.execute(App::Task, ProjectAction::Remove { id: id("p1") }).unwrap();
    assert!(projects.get(id("p1")).is_none());
    assert!(projects.portfolio().is_empty());

    projects.execute(App::Task, create("New")).unwrap();
    let again = projects.get(id("p1")).expect("made again");
    assert_eq!(again.core.name, "New");
    assert!(again.core.people.is_empty(), "nothing of the old project is left");
    assert!(again.files.parts.is_empty());
    assert_eq!(again.work.state, State::Active);
}

// ── two apps, many devices ──────────────────────────────────────────────

#[test]
fn a_project_drive_made_is_seen_by_task_and_task_adds_its_work() {
    let (task, drive, _on_task, _on_drive, mut network) = task_and_drive();
    drive
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("audio", "Audio"),
            },
        )
        .unwrap();
    network.send();
    network.meet();

    let seen = task.get(id("p1")).expect("Task finds the project Drive made");
    assert_eq!(seen.core.name, "Amazing Grace");
    assert_eq!(seen.files.parts.len(), 1);
    assert_eq!(seen.work.state, State::Active, "no work yet: the default");

    task.execute(
        App::Task,
        ProjectAction::SetState {
            id: id("p1"),
            state: State::OnHold,
        },
    )
    .unwrap();
    network.send();
    network.meet();
    let on_drive = drive.get(id("p1")).unwrap();
    assert_eq!(on_drive.work.state, State::OnHold);
    assert_eq!(on_drive.files.parts.len(), 1, "and Drive's files are as they were");
}

#[test]
fn task_and_drive_working_offline_at_once_both_keep_their_work_over_a_lossy_network() {
    let (task, drive, _on_task, _on_drive, mut network) = task_and_drive();
    network.meet();
    // Task: state, dates, a person. Drive: parts, sharing, availability, a
    // person. Both: rename.
    task.execute(
        App::Task,
        ProjectAction::SetState {
            id: id("p1"),
            state: State::OnHold,
        },
    )
    .unwrap();
    task.execute(
        App::Task,
        ProjectAction::SetDates {
            id: id("p1"),
            start: Some("2026-12-01".parse().unwrap()),
            target: Some("2027-02-01".parse().unwrap()),
        },
    )
    .unwrap();
    task.execute(
        App::Task,
        ProjectAction::AddPerson {
            id: id("p1"),
            person: "Ana".into(),
        },
    )
    .unwrap();
    task.execute(
        App::Task,
        ProjectAction::Rename {
            id: id("p1"),
            name: "Amazing Grace (Task)".into(),
        },
    )
    .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("audio", "Audio"),
            },
        )
        .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::AddPart {
                id: id("p1"),
                part: part("video", "Video"),
            },
        )
        .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::SetPartAvailable {
                id: id("p1"),
                part: PartId("audio".into()),
                on: true,
            },
        )
        .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::ShareWith {
                id: id("p1"),
                org: "church".into(),
                on: true,
            },
        )
        .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::AddPerson {
                id: id("p1"),
                person: "Ben".into(),
            },
        )
        .unwrap();
    drive
        .execute(
            App::Drive,
            ProjectAction::Rename {
                id: id("p1"),
                name: "Amazing Grace (Drive)".into(),
            },
        )
        .unwrap();
    network.send();
    network.storm();
    assert!(network.lost > 0, "the weather lost some messages");
    network.meet();

    let (on_task, on_drive) = (task.get(id("p1")).unwrap(), drive.get(id("p1")).unwrap());
    assert_eq!(on_task, on_drive);
    assert_eq!(on_task.work.state, State::OnHold);
    assert_eq!(on_task.work.target, Some("2027-02-01".parse().unwrap()));
    assert_eq!(
        on_task.core.people,
        BTreeSet::from(["Ana".to_string(), "Ben".to_string()]),
        "both people stay"
    );
    assert_eq!(on_task.files.parts.len(), 2);
    assert!(on_task.files.parts[&PartId("audio".into())].available);
    assert!(!on_task.files.parts[&PartId("video".into())].available);
    assert_eq!(on_task.files.shared_with, BTreeSet::from(["church".to_string()]));
    assert!(
        on_task.core.name.starts_with("Amazing Grace ("),
        "one of the two renames won, the same on both"
    );
}

#[test]
fn a_project_removed_on_one_device_and_renamed_on_another_ends_the_same_on_both() {
    let (task, drive, _on_task, _on_drive, mut network) = task_and_drive();
    network.meet();
    drive.execute(App::Task, ProjectAction::Remove { id: id("p1") }).unwrap();
    task.execute(
        App::Task,
        ProjectAction::Rename {
            id: id("p1"),
            name: "Renamed".into(),
        },
    )
    .unwrap();
    network.send();
    network.storm();
    network.meet();
    assert_eq!(task.portfolio(), drive.portfolio());
    assert!(task.get(id("p1")).is_none(), "removed is removed, whatever was renamed meanwhile");
}

#[test]
fn a_subscriber_hears_a_project_that_arrives_from_another_device() {
    let (task, _drive, _on_task, _on_drive, mut network) = task_and_drive();
    let mut changes = task.changes();
    let first = changes.next().now_or_never().flatten().expect("how things stand");
    assert!(first.is_empty(), "nothing has arrived yet");
    assert!(changes.next().now_or_never().is_none());

    network.calm();
    network.catch_up();
    let heard = changes.next().now_or_never().flatten().expect("told of the project that arrived");
    assert_eq!(
        heard.get(&id("p1")).map(|project| project.core.name.as_str()),
        Some("Amazing Grace")
    );
}

#[test]
fn a_project_document_nobody_has_opened_is_found_when_the_source_tells_of_it() {
    let replica = Replica::new(1);
    let projects = ProjectDocuments::new(replica.clone());
    assert!(projects.portfolio().is_empty());
    // A document appears from outside (Drive listed it): it is opened by itself.
    let handle = replica.open(&id("p9"));
    write(&handle.doc, None, Some(&Project::new(id("p9"), "Found", "", 0)));
    handle.doc.commit();
    assert_eq!(projects.get(id("p9")).map(|project| project.core.name), Some("Found".to_string()));
    assert_eq!(project_of(&document_name(&id("p9"))), Some(id("p9")));
    assert_eq!(project_of("task:todo"), None);
}
