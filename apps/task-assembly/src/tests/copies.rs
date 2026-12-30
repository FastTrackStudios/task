//! Offline copies are kept per server and account: two servers that both
//! have the same org, people signing in and out on one device, and a device
//! that has copies from before they were kept apart.

use drive_documents::fake::{settle_during, settle_until, token_for};
use sign_in::{Origin, Place, Register};

use super::*;
use crate::copies::{Question, account_in, add, enter, look, owner_of};

/// One device's sign-ins, one after the other.
struct Desk {
    register: Register,
}

/// What is open after one of them.
struct Open {
    live: Live,
    place: Place,
    node: FakeNode,
}

fn server(name: &str) -> (FakeNode, String) {
    let address = format!("https://{name}.example");
    (FakeNode::at(&address), address)
}

impl Desk {
    fn open(&mut self, (node, address): &(FakeNode, String), org: &str, who: Option<&str>) -> Open {
        keep_copies();
        let token = who.map(token_for);
        let account = token.as_deref().map(|token| account_in(token).expect("it says whose it is"));
        let place = enter(&mut self.register, account.as_ref(), address);
        let (_, transport) = node.device();
        let drive = DriveDocuments::connect_via_for(org, transport, token, owner_of(&place));
        Open {
            live: Live {
                services: build(Arc::new(drive.clone())),
                drive,
            },
            place,
            node: node.clone(),
        }
    }

    /// What the app does by itself: copy what belongs here for certain.
    fn copy_own(&mut self, open: &Open) {
        for origin in self.register.to_copy(&open.place) {
            open.run(add(&open.live, &origin, Which::Every)).expect("copied");
            self.register.copied(&origin);
        }
    }

    /// What it would ask.
    fn question(&self, open: &Open) -> Option<Question> {
        let unclear = self.register.to_ask(&open.place, open.live.drive.org());
        open.run(look(&open.live, unclear)).expect("it can be said").0
    }
}

impl Open {
    fn run<T>(&self, work: impl Future<Output = T>) -> T {
        settle_during(&self.node, &[&self.live.drive], work)
    }

    /// Read and exchange everything there is.
    fn settled(&self) {
        settle_until(&self.node, &[&self.live.drive], || self.live.synced());
        settle(&self.node, &[&self.live.drive]);
    }

    fn add(&self, id: &str) {
        let todo = Todo::new(id, id, at(0));
        self.live.services.todos.execute(TodoAction::Add { todo }).expect("added");
    }

    fn todos(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.live.services.todos.list().iter().map(|todo| todo.id.0.to_string()).collect();
        ids.sort();
        ids
    }

    /// Put away, with everything written down here.
    fn close(self) {
        self.live.retire();
    }
}

/// What `node` holds, as a new device with nothing of its own sees it.
fn held(server: &(FakeNode, String), org: &str, reader: &str) -> Vec<String> {
    let mut desk = Desk {
        register: Register::begin(&server.1, None, true, 1),
    };
    let open = desk.open(server, org, Some(reader));
    open.settled();
    open.todos()
}

/// An app from before copies were kept apart, offline.
fn before(org: &str, ids: &[&str]) {
    keep_copies();
    let node = FakeNode::new();
    let (_, transport) = node.device();
    let drive = DriveDocuments::connect_via(org, transport, None);
    let open = Open {
        live: Live {
            services: build(Arc::new(drive.clone())),
            drive,
        },
        place: Register::begin("", None, false, 1).place("", None),
        node: FakeNode::new(),
    };
    for id in ids {
        open.add(id);
    }
    open.close();
}

fn first(server: &(FakeNode, String), who: Option<&str>, kept: bool) -> Desk {
    let account = who.map(|who| account_in(&token_for(who)).expect("it says whose it is"));
    Desk {
        register: Register::begin(&server.1, account.as_ref(), kept, 1),
    }
}

#[test]
fn an_unsent_todo_stays_with_its_own_server() {
    let (one, two) = (server("one"), server("two"));
    let mut desk = first(&one, Some("ana"), true);
    // Written with no connection: the node never hears before it is closed.
    let open = desk.open(&one, "personal", Some("ana"));
    open.add("for one");
    open.close();

    let open = desk.open(&two, "personal", Some("ana"));
    open.settled();
    assert_eq!(open.todos(), Vec::<String>::new());
    assert_eq!(desk.question(&open), None, "two servers have nothing to do with each other");
    open.add("for two");
    open.settled();
    open.close();
    assert_eq!(held(&two, "personal", "reader-two"), ["for two"]);

    let open = desk.open(&one, "personal", Some("ana"));
    open.settled();
    assert_eq!(open.todos(), ["for one"]);
    open.close();
    assert_eq!(
        held(&one, "personal", "reader-one"),
        ["for one"],
        "it was sent when its server was back"
    );
}

#[test]
fn what_was_not_sent_at_one_address_is_offered_at_the_servers_other_one() {
    let home = server("lan");
    let outside = (home.0.also_at("https://public.example"), "https://public.example".to_string());
    let mut desk = first(&home, Some("ana"), true);
    let open = desk.open(&home, "addresses", Some("ana"));
    open.add("sent");
    open.settled();
    open.close();
    // Later, with no connection.
    let open = desk.open(&home, "addresses", Some("ana"));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while open.todos() != ["sent"] && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    open.add("not sent");
    open.close();

    let open = desk.open(&outside, "addresses", Some("ana"));
    open.settled();
    assert_eq!(open.todos(), ["sent"], "nothing comes over by itself");
    let question = desk.question(&open).expect("it asks");
    assert_eq!(question.items, 1);
    open.run(add(&open.live, &question.from[0], Which::ThisOrg)).expect("added");
    open.settled();
    assert_eq!(open.todos(), ["not sent", "sent"]);
    assert_eq!(desk.question(&open), None);
    open.close();
    assert_eq!(held(&outside, "addresses", "reader"), ["not sent", "sent"]);
}

#[test]
fn a_device_knows_whose_copies_it_has_without_its_register() {
    let home = server("lost-register");
    let mut desk = first(&home, Some("ana"), true);
    let open = desk.open(&home, "lost", None);
    let place = open.place.clone();
    open.add("signed out");
    open.close();
    let found = settle_during(&FakeNode::new(), &[], crate::copies::places_here());
    assert!(found.contains(&place), "{found:?}");
}

#[test]
fn the_next_person_here_sees_nothing_of_the_last_ones() {
    let home = server("next-person");
    let mut desk = first(&home, Some("ana"), true);
    let open = desk.open(&home, "ana-and-ben", Some("ana"));
    open.add("ana's");
    open.close();

    // Signed out, with no answer from the node, and then somebody else.
    let out = desk.open(&home, "ana-and-ben", None);
    assert_eq!(out.todos(), Vec::<String>::new());
    out.close();
    let ben = desk.open(&home, "ana-and-ben", Some("ben"));
    ben.settled();
    assert_eq!(ben.todos(), Vec::<String>::new());
    assert_eq!(desk.question(&ben), None, "nothing was written in between");
    ben.close();

    let back = desk.open(&home, "ana-and-ben", Some("ana"));
    back.settled();
    assert_eq!(back.todos(), ["ana's"]);
}

#[test]
fn copies_from_before_come_over_whole_to_the_one_account_there_was() {
    let home = server("one-account");
    before("whole", &["a", "b"]);
    let mut desk = first(&home, Some("ana"), true);
    let open = desk.open(&home, "whole", Some("ana"));
    desk.copy_own(&open);
    open.settled();
    assert_eq!(open.todos(), ["a", "b"]);
    assert_eq!(desk.question(&open), None);
    open.close();
    assert_eq!(held(&home, "whole", "reader"), ["a", "b"], "what was never sent is sent");
}

#[test]
fn copies_that_could_be_anybodys_are_asked_about_and_never_sent_before_the_answer() {
    let home = server("unclear");
    before("unclear", &["a", "b", "c"]);
    let mut desk = first(&home, None, true);
    let open = desk.open(&home, "unclear", Some("ben"));
    desk.copy_own(&open);
    open.settled();
    let question = desk.question(&open).expect("it asks");
    assert_eq!((question.from.as_slice(), question.items), ([Origin::Single].as_slice(), 3));
    assert!(question.last.is_some(), "it says from when");
    assert_eq!(open.todos(), Vec::<String>::new());
    assert_eq!(held(&home, "unclear", "reader-before"), Vec::<String>::new());

    // Kept aside: not asked again, and still there when Ben changes his mind.
    desk.register.leave_aside(&Origin::Single, &open.place, "unclear");
    assert_eq!(desk.question(&open), None);
    desk.register.ask_again(&open.place, "unclear");
    assert_eq!(desk.question(&open), Some(question));

    open.run(add(&open.live, &Origin::Single, Which::ThisOrg)).expect("added");
    open.settled();
    assert_eq!(open.todos(), ["a", "b", "c"]);
    assert_eq!(desk.question(&open), None, "nothing in them is new now");
    open.close();
    assert_eq!(held(&home, "unclear", "reader-after"), ["a", "b", "c"]);

    // The old copies are as they were: an app from before still reads them.
    let node = FakeNode::new();
    let (_, transport) = node.device();
    let drive = DriveDocuments::connect_via("unclear", transport, None);
    let old = build(Arc::new(drive.clone()));
    settle_until(&node, &[&drive], || old.todos.list().len() == 3);
}

#[test]
fn an_edit_made_since_is_kept_beside_what_is_added() {
    let home = server("both");
    before("both", &["old"]);
    let mut desk = first(&home, None, true);
    let open = desk.open(&home, "both", Some("ben"));
    open.add("new");
    open.settled();
    assert_eq!(desk.question(&open).expect("it asks").items, 1, "only what is not here counts");
    open.run(add(&open.live, &Origin::Single, Which::ThisOrg)).expect("added");
    assert_eq!(open.todos(), ["new", "old"]);
}

#[test]
fn projects_are_known_by_name_after_a_restart_with_no_connection_and_only_to_their_own() {
    let (one, two) = (server("projects-one"), server("projects-two"));
    let mut desk = first(&one, Some("ana"), true);
    let open = desk.open(&one, "home", Some("ana"));
    open.live
        .services
        .projects
        .execute(
            App::Task,
            ProjectAction::Create {
                id: ProjectId("p1".into()),
                name: "Album".into(),
                kind: String::new(),
                created: 1_800_000_000,
            },
        )
        .expect("created");
    open.settled();
    open.close();

    let names = |open: &Open| -> Vec<String> {
        let portfolio = open.live.services.projects.portfolio();
        portfolio.current().iter().map(|project| project.core.name.clone()).collect()
    };
    // Its server is never heard from; the copies are read on a thread.
    let open = desk.open(&one, "home", Some("ana"));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while names(&open).is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(names(&open), ["Album"]);
    assert!(!open.live.synced(), "what else there is only the server can say");
    open.close();

    let other = desk.open(&two, "home", Some("ana"));
    other.settled();
    assert_eq!(names(&other), Vec::<String>::new());
}
