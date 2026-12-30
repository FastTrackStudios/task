//! Whose the copies on this device are.
//!
//! Offline copies are kept per server and account ([`Place`]). The
//! [`Register`] is what the device remembers about that: which accounts it
//! has known, and the [earlier copies](Origin) that belong to a place of
//! their own before they can be shown and sent: those from before copies were
//! kept apart, what was written while nobody was signed in, and the same
//! account's under another address, which may be the same server's.
//!
//! Earlier copies are only ever copied, and by themselves only where it is
//! certain whose they are. Otherwise the person is asked, and says where they
//! go. The rules are here, with no storage and no network; the app keeps the
//! register and does the copying.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// An account, by the issuer's own id for it (a token's `iss` and `sub`),
/// never by a name or an address, which can change.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AccountId {
    pub issuer: String,
    pub subject: String,
}

/// Whose copies are.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Account(AccountId),
    /// Written while nobody was signed in. A new spell begins each time
    /// somebody has signed in, so the next person starts with an empty one.
    Nobody(u32),
}

/// Where a set of copies belongs: a server, and an account on it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    /// The server's address, written one way.
    pub server: String,
    pub whose: Whose,
}

/// Where earlier copies are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The one set a device had before copies were kept apart.
    Single,
    /// A place nobody was signed in at, or the same account's at another
    /// address.
    Place(Place),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Earlier {
    from: Origin,
    /// The place they belong to for certain. `None`: a person says.
    belongs: Option<Place>,
    /// Copied, whole.
    #[serde(default)]
    done: bool,
    /// The orgs whose documents a person has added somewhere.
    #[serde(default)]
    added: BTreeSet<String>,
    /// Who chose to leave which org's aside.
    #[serde(default)]
    aside: BTreeSet<(Place, String)>,
}

/// What a device remembers about whose copies it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Register {
    /// Every account that has been signed in here, with its server.
    accounts: BTreeSet<Place>,
    /// Somebody was signed in before this register began, and nothing says
    /// who.
    somebody_before: bool,
    /// Which spell of nobody being signed in is the current one.
    spell: u32,
    /// The servers opened in this spell.
    servers: BTreeSet<String>,
    earlier: Vec<Earlier>,
}

impl Register {
    /// A device's first register. `kept` is whether it has a sign-in on
    /// record (one that ended, too), `account` the one signed in now.
    ///
    /// The single set of copies is the signed-in account's. With no sign-in
    /// ever on record it is this device's own. After one that ended it could
    /// be anybody's.
    ///
    /// `spell` is the first number for nobody being signed in: one no lost
    /// register can have used (the time, say).
    pub fn begin(server: &str, account: Option<&AccountId>, kept: bool, spell: u32) -> Register {
        let mut register = Register {
            accounts: BTreeSet::new(),
            somebody_before: kept && account.is_none(),
            spell,
            servers: BTreeSet::new(),
            earlier: Vec::new(),
        };
        let belongs = (!register.somebody_before).then(|| register.place(server, account));
        register.earlier.push(Earlier::new(Origin::Single, belongs));
        register
    }

    /// The place of `account` (or of nobody, now) on `server`.
    pub fn place(&self, server: &str, account: Option<&AccountId>) -> Place {
        Place {
            server: server.to_string(),
            whose: account.map_or(Whose::Nobody(self.spell), |account| Whose::Account(account.clone())),
        }
    }

    /// `place` is about to be opened: call it, and keep the register, first.
    ///
    /// Signing in ends a spell. What was written in it is this account's if
    /// it was written for the same server and no other account was ever
    /// signed in on this device.
    pub fn enter(&mut self, place: &Place) {
        let Whose::Account(_) = place.whose else {
            self.servers.insert(place.server.clone());
            return;
        };
        let only_one = !self.somebody_before && self.accounts.iter().all(|known| known == place);
        let servers = std::mem::take(&mut self.servers);
        let spell = self.spell;
        if !servers.is_empty() {
            self.spell += 1;
        }
        for server in servers {
            let left = Place {
                server,
                whose: Whose::Nobody(spell),
            };
            let belongs = (only_one && left.server == place.server).then(|| place.clone());
            // What was still on its way there goes where that goes.
            for earlier in &mut self.earlier {
                if !earlier.done && earlier.belongs.as_ref() == Some(&left) {
                    earlier.belongs.clone_from(&belongs);
                }
            }
            self.earlier.push(Earlier::new(Origin::Place(left), belongs));
        }
        self.accounts.insert(place.clone());
        self.look_again_elsewhere(place);
    }

    /// These places have copies on this device. Those this register does not
    /// know of (it was lost, or can't be read) are earlier copies from now
    /// on, while `place` is open. Whether there were any.
    pub fn found(&mut self, places: &[Place], place: &Place) -> bool {
        let mut any = false;
        for found in places {
            any |= match found.whose {
                Whose::Account(_) => self.accounts.insert(found.clone()),
                Whose::Nobody(spell) => {
                    let from = Origin::Place(found.clone());
                    let unknown = spell != self.spell && self.find(&from).is_none();
                    if unknown {
                        self.earlier.push(Earlier::new(from, None));
                    }
                    unknown
                }
            };
        }
        if any {
            // There was more here than it knew, so the single set could be
            // any of theirs.
            if let Some(single) = self.find(&Origin::Single).filter(|single| !single.done) {
                single.belongs = None;
            }
            self.look_again_elsewhere(place);
        }
        any
    }

    /// One server can have several addresses (at home, on the way). What the
    /// account of `place` has at others is looked at again: it may have been
    /// written there since.
    fn look_again_elsewhere(&mut self, place: &Place) {
        let elsewhere = |known: &&Place| known.whose == place.whose && known.server != place.server;
        let others: Vec<Place> = self.accounts.iter().filter(elsewhere).cloned().collect();
        for other in others {
            let from = Origin::Place(other);
            match self.find(&from) {
                Some(earlier) => earlier.added.clear(),
                None => self.earlier.push(Earlier::new(from, None)),
            }
        }
    }

    /// The earlier copies that belong at `place` for certain and are not
    /// there yet.
    pub fn to_copy(&self, place: &Place) -> Vec<Origin> {
        self.earlier
            .iter()
            .filter(|earlier| !earlier.done && earlier.belongs.as_ref() == Some(place))
            .map(|earlier| earlier.from.clone())
            .collect()
    }

    /// `from` has been copied to where it belongs.
    pub fn copied(&mut self, from: &Origin) {
        if let Some(earlier) = self.find(from) {
            earlier.done = true;
        }
    }

    /// The earlier copies to ask whoever is at `place` about, for `org`.
    pub fn to_ask(&self, place: &Place, org: &str) -> Vec<Origin> {
        let by = (place.clone(), org.to_string());
        self.earlier
            .iter()
            .filter(|earlier| earlier.concerns(place) && !earlier.added.contains(org) && !earlier.aside.contains(&by))
            .map(|earlier| earlier.from.clone())
            .collect()
    }

    /// `org`'s documents of `from` are where a person wanted them (or had
    /// nothing in them that was not there already).
    pub fn added(&mut self, from: &Origin, org: &str) {
        if let Some(earlier) = self.find(from) {
            earlier.added.insert(org.to_string());
        }
    }

    /// Whoever is at `place` leaves `org`'s documents of `from` aside: they
    /// stay where they are, and somebody else is still asked.
    pub fn leave_aside(&mut self, from: &Origin, place: &Place, org: &str) {
        if let Some(earlier) = self.find(from) {
            earlier.aside.insert((place.clone(), org.to_string()));
        }
    }

    /// Whether whoever is at `place` left something of `org` aside.
    pub fn has_aside(&self, place: &Place, org: &str) -> bool {
        let by = (place.clone(), org.to_string());
        self.earlier
            .iter()
            .any(|earlier| earlier.concerns(place) && !earlier.added.contains(org) && earlier.aside.contains(&by))
    }

    /// Ask whoever is at `place` again about what they left aside.
    pub fn ask_again(&mut self, place: &Place, org: &str) {
        let by = (place.clone(), org.to_string());
        for earlier in &mut self.earlier {
            earlier.aside.remove(&by);
        }
    }

    fn find(&mut self, from: &Origin) -> Option<&mut Earlier> {
        self.earlier.iter_mut().find(|earlier| earlier.from == *from)
    }
}

impl Earlier {
    fn new(from: Origin, belongs: Option<Place>) -> Earlier {
        Earlier {
            from,
            belongs,
            done: false,
            added: BTreeSet::new(),
            aside: BTreeSet::new(),
        }
    }

    /// Whether whoever is at `place` is asked: it is not clear whose they
    /// are, or they are the same account's at another address.
    fn concerns(&self, place: &Place) -> bool {
        self.belongs.is_none()
            && !self.done
            && match &self.from {
                Origin::Place(from) if matches!(from.whose, Whose::Account(_)) => from.whose == place.whose && from.server != place.server,
                _ => true,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://home.example";
    const WORK: &str = "https://work.example";

    fn account(subject: &str) -> AccountId {
        AccountId {
            issuer: "https://issuer.example".into(),
            subject: subject.into(),
        }
    }

    fn enter(register: &mut Register, server: &str, subject: Option<&str>) -> Place {
        let place = register.place(server, subject.map(account).as_ref());
        register.enter(&place);
        place
    }

    /// The last place of nobody on `server`, once somebody signed in.
    fn spell(server: &str, spell: u32) -> Origin {
        Origin::Place(Place {
            server: server.into(),
            whose: Whose::Nobody(spell),
        })
    }

    #[test]
    fn the_single_set_is_the_signed_in_accounts() {
        let mut register = Register::begin(HOME, Some(&account("ana")), true, 1);
        let ana = enter(&mut register, HOME, Some("ana"));
        assert_eq!(register.to_copy(&ana), [Origin::Single]);
        assert!(register.to_ask(&ana, "personal").is_empty());
        register.copied(&Origin::Single);
        assert!(register.to_copy(&ana).is_empty());
    }

    #[test]
    fn an_account_that_signs_in_before_it_is_copied_does_not_get_it() {
        let mut register = Register::begin(HOME, Some(&account("ana")), true, 1);
        let ben = enter(&mut register, HOME, Some("ben"));
        assert!(register.to_copy(&ben).is_empty() && register.to_ask(&ben, "personal").is_empty());
        let ana = enter(&mut register, HOME, Some("ana"));
        assert_eq!(register.to_copy(&ana), [Origin::Single], "it waits for its own");
    }

    #[test]
    fn with_no_sign_in_ever_it_is_this_devices_own_and_then_the_first_accounts() {
        let mut register = Register::begin(HOME, None, false, 1);
        let nobody = enter(&mut register, HOME, None);
        assert_eq!(register.to_copy(&nobody), [Origin::Single]);
        // Signed in before that was done: both go to the account.
        let ana = enter(&mut register, HOME, Some("ana"));
        assert_eq!(register.to_copy(&ana), [Origin::Single, spell(HOME, 1)]);
    }

    #[test]
    fn after_a_sign_in_that_ended_the_person_is_asked() {
        let mut register = Register::begin(HOME, None, true, 1);
        let ben = enter(&mut register, HOME, Some("ben"));
        assert!(register.to_copy(&ben).is_empty());
        assert_eq!(register.to_ask(&ben, "personal"), [Origin::Single]);
        // Left aside, Ben is not asked again, and Ana is.
        register.leave_aside(&Origin::Single, &ben, "personal");
        assert!(register.to_ask(&ben, "personal").is_empty() && register.has_aside(&ben, "personal"));
        assert_eq!(register.to_ask(&ben, "band"), [Origin::Single], "each org is a question of its own");
        let ana = enter(&mut register, HOME, Some("ana"));
        assert_eq!(register.to_ask(&ana, "personal"), [Origin::Single]);
        register.added(&Origin::Single, "personal");
        register.ask_again(&ben, "personal");
        assert!(register.to_ask(&ben, "personal").is_empty(), "added once, it is nobody else's");
        assert!(!register.has_aside(&ben, "personal"));
    }

    #[test]
    fn what_is_written_signed_out_is_the_only_accounts() {
        let mut register = Register::begin(HOME, None, false, 1);
        enter(&mut register, HOME, None);
        let ana = enter(&mut register, HOME, Some("ana"));
        register.copied(&Origin::Single);
        register.copied(&spell(HOME, 1));
        // Signed out: a new, empty spell.
        let out = enter(&mut register, HOME, None);
        assert_eq!(out.whose, Whose::Nobody(2));
        assert!(register.to_copy(&out).is_empty());
        // Ana again: hers, she is the only one this device knows.
        assert_eq!(enter(&mut register, HOME, Some("ana")), ana);
        assert_eq!(register.to_copy(&ana), [spell(HOME, 2)]);
    }

    #[test]
    fn with_two_accounts_or_two_servers_the_person_is_asked() {
        let mut register = Register::begin(HOME, Some(&account("ana")), true, 1);
        enter(&mut register, HOME, Some("ana"));
        enter(&mut register, HOME, None);
        let ben = enter(&mut register, HOME, Some("ben"));
        assert!(register.to_copy(&ben).is_empty(), "somebody else signed in first");
        assert_eq!(register.to_ask(&ben, "personal"), [spell(HOME, 1)]);

        // The first account ever, on another server than it was written for.
        let mut register = Register::begin(HOME, None, false, 1);
        enter(&mut register, HOME, None);
        let ana = enter(&mut register, WORK, Some("ana"));
        assert!(register.to_copy(&ana).is_empty());
        assert_eq!(register.to_ask(&ana, "personal"), [Origin::Single, spell(HOME, 1)]);
    }

    #[test]
    fn the_same_account_at_another_address_is_asked_about_its_own_only() {
        let mut register = Register::begin(HOME, Some(&account("ana")), true, 1);
        let home = enter(&mut register, HOME, Some("ana"));
        register.copied(&Origin::Single);
        let work = enter(&mut register, WORK, Some("ana"));
        assert_eq!(register.to_ask(&work, "personal"), [Origin::Place(home.clone())]);
        assert!(register.to_copy(&work).is_empty(), "never by itself");
        register.added(&Origin::Place(home.clone()), "personal");
        assert!(register.to_ask(&work, "personal").is_empty());
        // Back there and here again: something may have been written there.
        enter(&mut register, HOME, Some("ana"));
        enter(&mut register, WORK, Some("ana"));
        assert_eq!(register.to_ask(&work, "personal"), [Origin::Place(home)]);
        // Somebody else is not told.
        let ben = enter(&mut register, WORK, Some("ben"));
        assert!(register.to_ask(&ben, "personal").is_empty());
    }

    #[test]
    fn a_lost_register_finds_what_was_there() {
        let mut register = Register::begin(HOME, None, false, 1);
        let out = enter(&mut register, HOME, None);
        let there = [
            out.clone(),
            register.place(HOME, Some(&account("ana"))),
            register.place(HOME, Some(&account("ben"))),
        ];

        let mut register = Register::begin(HOME, Some(&account("ana")), true, 70);
        let ana = enter(&mut register, HOME, Some("ana"));
        assert_eq!(register.to_copy(&ana), [Origin::Single]);
        assert!(register.found(&there, &ana));
        assert!(register.to_copy(&ana).is_empty(), "it could be Ben's");
        assert_eq!(register.to_ask(&ana, "personal"), [Origin::Single, Origin::Place(out)]);
        assert!(!register.found(&there, &ana), "it knows them now");
        assert_eq!(enter(&mut register, HOME, None).whose, Whose::Nobody(70), "nobody else's");
    }

    #[test]
    fn it_is_the_same_read_back() {
        let mut register = Register::begin(HOME, None, true, 1);
        let ben = enter(&mut register, HOME, Some("ben"));
        register.leave_aside(&Origin::Single, &ben, "personal");
        let text = serde_json::to_string(&register).expect("a register is JSON");
        assert_eq!(serde_json::from_str::<Register>(&text).expect("it reads back"), register);
    }
}
