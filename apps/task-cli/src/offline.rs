//! Whose offline copies a run works on: kept per server and account, like the
//! app's, with what is remembered about them in a file beside them.

use std::{fs, path::PathBuf};

use futures_executor::block_on;
use sign_in::{Place, Register};
use task_assembly::{
    Live, Options, PersonZones, Which,
    copies::{Question, account_in, add, enter, look, owner_of, places_here},
    live_for, server_of,
};

/// A run's connection, and whose documents it has open.
pub struct Offline {
    pub live: Live,
    register: Register,
    place: Place,
    org: String,
}

impl Offline {
    /// Open the documents of whoever `options` signs in as, at `node`, with
    /// the person's `zones`.
    ///
    /// # Errors
    ///
    /// When the token does not say whose it is, or what this device remembers
    /// can't be read, or the copies here are not theirs to use.
    pub fn open(options: Options, node: &str, zones: &PersonZones) -> Result<Offline, String> {
        let account = match options.token.as_deref() {
            Some(token) => Some(account_in(token).ok_or("$TASK_TOKEN does not say whose it is")?),
            None => None,
        };
        // Copies from before they were kept apart could be anybody's: a run
        // is signed in by its environment, and nothing was written down.
        let mut register = kept()?.unwrap_or_else(|| Register::begin(&server_of(node), None, true, now()));
        let place = enter(&mut register, account.as_ref(), node);
        register.found(&block_on(places_here()), &place);
        keep(&register)?;
        let org = options.org.clone();
        let live = live_for(options, owner_of(&place), zones.clone());
        // A run ends at once, and what it wrote would be gone with it.
        if let Some(why) = live.not_kept() {
            return Err(why);
        }
        Ok(Offline {
            live,
            register,
            place,
            org,
        })
    }

    /// Bring over what is this account's for certain, and answer with what is
    /// not clear.
    ///
    /// # Errors
    ///
    /// When a copy could not be read or added: the next run tries again.
    pub fn earlier(&mut self) -> Result<Option<Question>, String> {
        for origin in self.register.to_copy(&self.place) {
            block_on(add(&self.live, &origin, Which::Every))?;
            self.register.copied(&origin);
            keep(&self.register)?;
        }
        let unclear = self.register.to_ask(&self.place, &self.org);
        if unclear.is_empty() || !self.live.synced() {
            return Ok(None);
        }
        let (question, nothing_new) = block_on(look(&self.live, unclear))?;
        for origin in &nothing_new {
            self.register.added(origin, &self.org);
        }
        keep(&self.register)?;
        Ok(question)
    }

    /// Add `question`'s changes to the documents in use.
    ///
    /// # Errors
    ///
    /// When some could not be added.
    pub fn add(&mut self, question: &Question) -> Result<(), String> {
        for origin in &question.from {
            block_on(add(&self.live, origin, Which::ThisOrg))?;
            self.register.added(origin, &self.org);
            keep(&self.register)?;
        }
        Ok(())
    }

    /// Leave them where they are, and don't mention them again.
    ///
    /// # Errors
    ///
    /// When that can't be written down.
    pub fn keep_aside(&mut self, question: &Question) -> Result<(), String> {
        for origin in &question.from {
            self.register.leave_aside(origin, &self.place, &self.org);
        }
        keep(&self.register)
    }
}

/// "3 offline changes from an earlier sign-in".
pub fn words(items: usize) -> String {
    let changes = if items == 1 {
        "1 offline change".to_string()
    } else {
        format!("{items} offline changes")
    };
    format!("{changes} from an earlier sign-in")
}

/// The time, as a number no register that was lost here can have used.
fn now() -> u32 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(1, |since| u32::try_from(since.as_secs()).unwrap_or(1))
}

fn file() -> Result<PathBuf, String> {
    let folder = task_assembly::copies_folder().ok_or("this device has no folder for its copies")?;
    Ok(folder.join("task-copies.json"))
}

fn kept() -> Result<Option<Register>, String> {
    let file = file()?;
    match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|why| format!("{}: {why}", file.display())),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(format!("{}: {why}", file.display())),
    }
}

/// Written beside and moved into place, so a run that stops half way leaves
/// the old one.
fn keep(register: &Register) -> Result<(), String> {
    let file = file()?;
    let beside = file.with_extension(format!("part-{}", std::process::id()));
    let bytes = serde_json::to_vec_pretty(register).map_err(|why| why.to_string())?;
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&beside, bytes))
        .and_then(|()| fs::rename(&beside, &file))
        .map_err(|why| format!("{}: {why}", file.display()))
}
