//! Whose offline copies are open, and the earlier ones on this device: what
//! `sign-in`'s [`Register`] decides, carried out with the live services.

use drive_documents::{Account, Owner, Which, owners_here, server_of};
use sign_in::{AccountId, Origin, Place, Register, Whose};

use crate::Live;

/// The account a token is for; `None` when it does not say.
pub fn account_in(token: &str) -> Option<AccountId> {
    match Account::in_token(token)? {
        Account::Known { issuer, subject } => Some(AccountId { issuer, subject }),
        Account::Nobody { .. } => None,
    }
}

/// The place as Drive's client marks its copies.
pub fn owner_of(place: &Place) -> Owner {
    Owner {
        server: place.server.clone(),
        account: match &place.whose {
            Whose::Account(AccountId { issuer, subject }) => Account::Known {
                issuer: issuer.clone(),
                subject: subject.clone(),
            },
            Whose::Nobody(spell) => Account::Nobody { spell: *spell },
        },
    }
}

/// The places with copies on this device, for [`Register::found`].
pub async fn places_here() -> Vec<Place> {
    let place = |owner: Owner| Place {
        server: owner.server,
        whose: match owner.account {
            Account::Known { issuer, subject } => Whose::Account(AccountId { issuer, subject }),
            Account::Nobody { spell } => Whose::Nobody(spell),
        },
    };
    owners_here().await.into_iter().map(place).collect()
}

/// Where earlier copies are; `None` is the one set a device had.
fn from(origin: &Origin) -> Option<Owner> {
    match origin {
        Origin::Single => None,
        Origin::Place(place) => Some(owner_of(place)),
    }
}

/// The place of `account` at `node`, entered: keep the register before it is
/// opened.
pub fn enter(register: &mut Register, account: Option<&AccountId>, node: &str) -> Place {
    let place = register.place(&server_of(node), account);
    register.enter(&place);
    place
}

/// What earlier copies have that is not here: what the person is asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub from: Vec<Origin>,
    pub items: usize,
    /// When the last of it was written, in seconds since the epoch.
    pub last: Option<i64>,
}

/// Look through `origins` for what is not here. Answers with the question, if
/// there is one, and with the origins that hold nothing new. The same
/// account's at another address count only if they are this server's: two
/// servers that share nothing are never mixed.
///
/// # Errors
///
/// When the node has not answered, or a copy can't be read.
pub async fn look(live: &Live, origins: Vec<Origin>) -> Result<(Option<Question>, Vec<Origin>), String> {
    let mut question = Question {
        from: Vec::new(),
        items: 0,
        last: None,
    };
    let mut nothing_new = Vec::new();
    for origin in origins {
        let difference = live.compare_earlier(from(&origin).as_ref()).await?;
        let elsewhere = matches!(&origin, Origin::Place(place) if matches!(place.whose, Whose::Account(_)));
        if difference.items == 0 || (elsewhere && !difference.related) {
            nothing_new.push(origin);
            continue;
        }
        question.from.push(origin);
        question.items += difference.items;
        question.last = question.last.max(difference.last);
    }
    Ok(((question.items > 0).then_some(question), nothing_new))
}

/// Add the copies at `origin` to the ones in use.
///
/// # Errors
///
/// When some could not be added.
pub async fn add(live: &Live, origin: &Origin, which: Which) -> Result<(), String> {
    live.add_earlier(from(origin).as_ref(), which).await
}
