//! The outside calendar accounts as a Loro document, carried by Drive (or
//! kept in memory).
//!
//! **Layout.** One document per org, `<org>/task:caldav` ([`NAME`]). Its root
//! map `accounts` holds one mergeable map per account, under the account's
//! id, with a field for each field of [`Account`]: its `name`, `integration`,
//! `server`, `username`, the `secret_ref` that names its credential, and
//! `calendars` (which are chosen, and per calendar the `ctag`, the sync token
//! and each resource's `etag`, one value, replaced as a unit).
//!
//! **No credential is ever in it.** The record says *which* credential
//! (`secret_ref`); the password or token itself is in a file only the
//! always-on peer reads (`peer-config`). A document is synced to every device
//! of the org, so a secret here would be on all of them.
//!
//! **Who writes.** Only the peer: it alone talks to an outside server, and it
//! saves each calendar's sync state after each calendar. Two writers would
//! overwrite each other's `calendars`; the one the peer lost to is only
//! synced again (the sync is safe to repeat).
//!
//! **Writing.** [`Accounts::put`] replaces an account's record whole, as the
//! contract says, by writing only the fields that differ.

use std::sync::{Mutex, PoisonError};

use caldav::{Account, AccountError, AccountId, Accounts};
use document_items::{Document, Items};

/// The document's name within its org.
pub const NAME: &str = "task:caldav";

const ROOT: &str = "accounts";

/// The accounts, kept in one Loro document.
pub struct AccountDocument {
    items: Items,
    writing: Mutex<()>,
}

impl AccountDocument {
    /// The accounts in `document`, which may be empty or already hold some.
    pub fn new(document: Document) -> AccountDocument {
        AccountDocument {
            items: Items::new(document, ROOT, &[]),
            writing: Mutex::new(()),
        }
    }
}

impl Accounts for AccountDocument {
    fn list(&self) -> Vec<Account> {
        let mut accounts = self.items.read::<Account>();
        accounts.sort_by(|a, b| a.id.cmp(&b.id));
        accounts
    }

    fn get(&self, id: AccountId) -> Option<Account> {
        self.items.read::<Account>().into_iter().find(|account| account.id == id)
    }

    fn put(&self, account: Account) -> Result<(), AccountError> {
        account.check()?;
        // One writer at a time: what was read is what is written over.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.items.read::<Account>();
        let mut after: Vec<Account> = before.iter().filter(|kept| kept.id != account.id).cloned().collect();
        after.push(account);
        self.items.write(before.iter(), after.iter(), |account| account.id.0.clone());
        Ok(())
    }

    fn remove(&self, id: AccountId) -> Result<(), AccountError> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.items.read::<Account>();
        if !before.iter().any(|account| account.id == id) {
            return Err(AccountError::NoSuchAccount { id });
        }
        let after: Vec<Account> = before.iter().filter(|account| account.id != id).cloned().collect();
        self.items.write(before.iter(), after.iter(), |account| account.id.0.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
