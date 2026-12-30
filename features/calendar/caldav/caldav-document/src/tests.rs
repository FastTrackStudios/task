use std::collections::BTreeMap;

use caldav::{Account, AccountId, Accounts, CalendarState, Synced};
use document_items::{
    Document, deep,
    lossy::{Network, Weather},
};
use time::Instant;

use super::{AccountDocument, NAME};

caldav_conformance::suite!(accounts: || AccountDocument::new(Document::local()));

fn account(id: &str, name: &str) -> Account {
    Account {
        id: AccountId(id.into()),
        name: name.into(),
        integration: "caldav".into(),
        server: "https://caldav.example.org/".into(),
        username: "me@example.org".into(),
        secret_ref: format!("caldav/{id}"),
        calendars: BTreeMap::new(),
    }
}

fn synced(account: &mut Account, href: &str, token: &str) {
    let mut state = CalendarState::new(href, "Work");
    state.enabled = true;
    state.sync_token = Some(token.into());
    state.last_synced = Some(Instant(1_800_000_000));
    state.synced.insert(
        format!("{href}u1.ics"),
        Synced {
            etag: "\"e1\"".into(),
            fingerprint: "00ff".into(),
            ..Synced::default()
        },
    );
    account.calendars.insert(href.into(), state);
}

#[test]
fn the_document_holds_where_an_account_is_and_how_far_it_is_synced_and_no_secret() {
    let document = Document::local();
    let accounts = AccountDocument::new(document.clone());
    let mut church = account("church", "Church (Nextcloud)");
    synced(&mut church, "/cal/work/", "tok-1");
    accounts.put(church).expect("kept");

    let kept = deep(&document.doc);
    let record = &kept["accounts"]["church"];
    let mut fields: Vec<&str> = record.as_object().expect("a map").keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["calendars", "id", "integration", "name", "secret_ref", "server", "username"],
        "exactly an account's fields: where it is, its calendars and their sync state, and the name of its credential"
    );
    assert_eq!(record["secret_ref"], "caldav/church", "the credential is named, not held");
    assert_eq!(record["calendars"]["/cal/work/"]["sync_token"], "tok-1");
    let everything = kept.to_string();
    for word in ["password", "Bearer", "\"secret\"", "\"token\""] {
        assert!(!everything.contains(word), "the document has no {word}");
    }
}

#[test]
fn the_document_is_named_for_the_org_to_carry() {
    assert_eq!(NAME, "task:caldav");
}

#[test]
fn what_the_peer_saved_comes_back_after_a_restart() {
    let document = Document::local();
    let mut church = account("church", "Church");
    synced(&mut church, "/cal/work/", "tok-1");
    AccountDocument::new(document.clone()).put(church.clone()).expect("kept");
    assert_eq!(AccountDocument::new(document).get(AccountId("church".into())), Some(church));
}

fn devices(count: u64) -> (Vec<AccountDocument>, Network) {
    let documents: Vec<Document> = (1..=count).map(Document::local_peer).collect();
    let network = Network::new(documents.iter().map(|document| document.doc.clone()), 17);
    (documents.into_iter().map(AccountDocument::new).collect(), network)
}

#[test]
fn accounts_added_on_two_devices_while_apart_are_both_kept_after_lost_messages() {
    let (devices, mut network) = devices(2);
    devices[0].put(account("church", "Church")).expect("kept");
    devices[1].put(account("band", "Band")).expect("kept");
    network.send();
    network.deliver(Weather::STORMY);
    network.catch_up();
    assert!(network.same(), "both hold the same document");
    for device in &devices {
        let ids: Vec<String> = device.list().into_iter().map(|account| account.id.0).collect();
        assert_eq!(ids, ["band", "church"]);
    }
}

#[test]
fn a_rename_on_one_device_and_a_sync_on_the_peer_both_stay() {
    let (devices, mut network) = devices(2);
    let (phone, peer) = (&devices[0], &devices[1]);
    phone.put(account("church", "Church")).expect("kept");
    network.send();
    network.catch_up();

    let mut saved = account("church", "Church");
    synced(&mut saved, "/cal/work/", "tok-9");
    peer.put(saved).expect("kept");
    let mut renamed = phone.get(AccountId("church".into())).expect("there");
    renamed.name = "Church calendar".into();
    phone.put(renamed).expect("kept");
    network.send();
    network.deliver(Weather::STORMY);
    network.catch_up();
    assert!(network.same());

    for device in &devices {
        let account = device.get(AccountId("church".into())).expect("there");
        assert_eq!(account.name, "Church calendar", "the rename stayed");
        assert_eq!(
            account.calendars["/cal/work/"].sync_token.as_deref(),
            Some("tok-9"),
            "the peer's sync state stayed"
        );
    }
}

#[test]
fn removing_an_account_leaves_the_others() {
    let accounts = AccountDocument::new(Document::local());
    accounts.put(account("a", "A")).expect("kept");
    accounts.put(account("b", "B")).expect("kept");
    accounts.remove(AccountId("a".into())).expect("removed");
    assert_eq!(accounts.list().len(), 1);
    assert!(accounts.get(AccountId("b".into())).is_some());
}
