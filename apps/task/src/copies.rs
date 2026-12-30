//! Which session and register this device kept (whose copies are whose is
//! `sign-in`'s to say, and `task-assembly` carries it out).

use sign_in::{Register, Session};
use task_assembly::{copies::account_in, server_of};

use crate::platform;

/// The session as this version keeps it: one from before says whose it is in
/// its token.
pub fn with_account(mut session: Session) -> Session {
    if session.account.is_none() {
        session.account = session.tokens.as_ref().and_then(|tokens| account_in(&tokens.access_token));
    }
    session
}

/// The register is there and can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// The register this device kept, or its first one.
pub fn register_for(session: &Session, node: &str) -> Register {
    // A number no register that was lost here can have used.
    let spell = u32::try_from(platform::unix_seconds()).unwrap_or(1);
    match platform::load_register() {
        Ok(Some(register)) => register,
        Ok(None) => Register::begin(&server_of(node), session.account.as_ref(), platform::has_session(), spell),
        // It can't be read: nothing is certain, so the person is asked.
        Err(Unreadable) => Register::begin(&server_of(node), None, true, spell),
    }
}
