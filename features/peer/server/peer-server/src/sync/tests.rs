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
