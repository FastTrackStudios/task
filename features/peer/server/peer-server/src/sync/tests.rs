use std::sync::Mutex;

use futures_executor::block_on;

use super::*;
use crate::clock::ManualClock;

/// Three accounts: the second can't be signed in to.
struct Fake {
    synced_at: Mutex<Vec<(String, i64)>>,
}

impl Syncer for Fake {
    fn accounts(&self) -> Vec<AccountId> {
        ["church", "band", "family"].iter().map(|id| AccountId((*id).into())).collect()
    }

    async fn sync(&self, id: &AccountId, now: Instant) -> Result<Summary, String> {
        self.synced_at.lock().expect("a list").push((id.0.clone(), now.0));
        if id.0 == "band" {
            return Err("the server refused the sign-in".into());
        }
        Ok(Summary {
            calendars: 1,
            created: 2,
            ..Summary::default()
        })
    }
}

#[test]
fn a_round_syncs_every_account_and_one_that_fails_does_not_stop_the_others() {
    let fake = Fake {
        synced_at: Mutex::new(Vec::new()),
    };
    let clock = ManualClock::at(1_800_000_000);
    let done = block_on(round(&fake, &clock));
    let ids: Vec<&str> = done.iter().map(|(id, _)| id.0.as_str()).collect();
    assert_eq!(ids, ["church", "band", "family"], "in order, all of them");
    assert_eq!(done[0].1.as_ref().map(|summary| summary.created), Ok(2));
    assert_eq!(done[1].1, Err("the server refused the sign-in".into()));
    assert!(done[2].1.is_ok());
    assert!(
        fake.synced_at.lock().expect("a list").iter().all(|(_, at)| *at == 1_800_000_000),
        "each is synced at the clock's time"
    );
}

#[test]
fn a_round_is_told_a_line_to_an_account_and_the_failed_one_says_why() {
    let done = vec![
        (
            AccountId("church".into()),
            Ok(Summary {
                calendars: 2,
                created: 3,
                stopped: Some("the server refused the sign-in".into()),
                ..Summary::default()
            }),
        ),
        (AccountId("band".into()), Err("no credential is kept".into())),
    ];
    assert_eq!(
        describe(&done),
        "church: 2 calendars, 3 new, 0 changed, 0 sent, 0 removed, 0 conflicts, 0 problems; stopped: the server refused the sign-in\n\
         band: not synced: no credential is kept\n"
    );
    assert_eq!(describe(&[]), "no outside calendar accounts\n");
}

#[test]
fn what_a_sync_left_alone_is_told_in_words_to_who_asked_for_it() {
    let done = vec![(
        AccountId("church".into()),
        Ok(Summary {
            calendars: 1,
            problems: 1,
            said: vec!["6 of 8 events were deleted here".into()],
            ..Summary::default()
        }),
    )];
    let told = describe(&done);
    assert!(told.ends_with("1 problems\n  6 of 8 events were deleted here\n"), "{told}");
}
