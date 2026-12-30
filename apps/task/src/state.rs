//! What the app is connected to, and what changes that: signing in, signing
//! out, choosing an org.
//!
//! A [`Connected`] is one set of services over one org on one node. The
//! screens read it from the [`Controller`]; the frame is keyed by its
//! `generation`, so a new one remounts every screen on the new services
//! (their feeds subscribe once, to the services they were first handed).
//! Refreshing a token does not make a new one: the open connection is told
//! the new token for its next handshake.

use std::time::Duration;

use dioxus::prelude::*;
use inbox_view::InboxServices;
use kit::{loaded::Loaded, signals::set_if_changed};
use people::Creator;
use sign_in::{Attempt, Pick, Place, Refreshed, Register, Session, Tokens, pick_org, sync_url};
use task_assembly::{
    Live, Options, Services, Which,
    copies::{self, Question},
};

use crate::{
    account,
    clock::DeviceZones,
    platform::{self, Browser},
};

/// How long before an access token runs out it is refreshed.
const MARGIN: i64 = 120;
/// How often the token is looked at.
const TICK: Duration = Duration::from_secs(3);
/// How long a new connection has to answer before the app says it is offline.
const ANSWER: Duration = Duration::from_secs(5);
/// How long a new connection has to read its copies before an empty list is
/// taken for an empty list.
const READ: Duration = Duration::from_secs(4);
/// How often the connection is looked at while it is new, and after.
const LOOK: Duration = Duration::from_millis(250);
const LOOK_LATER: Duration = Duration::from_secs(1);
/// How long to leave the issuer alone after it could not be reached.
const BACK_OFF: i64 = 30;
/// How long to leave earlier copies alone after one could not be read or
/// added.
const COPIES_BACK_OFF: i64 = 60;

/// One set of services over one org on one node.
#[derive(Clone)]
pub struct Connected {
    pub services: Services,
    /// The connection, when there is one (a test has none).
    pub live: Option<Live>,
    pub me: Creator,
    /// Whose documents these are (a test has none).
    pub place: Option<Place>,
    /// Which connection this is: a new one is the next number.
    pub generation: u64,
}

/// Two are the same when they are the same connection.
impl PartialEq for Connected {
    fn eq(&self, other: &Connected) -> bool {
        self.generation == other.generation
    }
}

/// The org to open: the chosen one, else `TASK_ORG`, else the personal one.
pub fn org_of(session: &Session) -> String {
    if !session.org.is_empty() {
        return session.org.clone();
    }
    platform::default_org().unwrap_or_else(|| Session::PERSONAL.to_string())
}

/// The node to talk to, as an HTTP address.
pub fn node_of(session: &Session) -> String {
    if session.node.is_empty() {
        platform::default_node()
    } else {
        session.node.clone()
    }
}

/// Who the person is, as a capture says it.
pub fn creator_of(session: &Session) -> Creator {
    let who = session.who.clone().or_else(platform::user_name).unwrap_or_else(|| "me".to_string());
    Creator::new(&format!("user:{who}"), &who)
}

impl Connected {
    /// Services with no node (a test, a demo).
    pub fn local(services: Services, me: Creator) -> Connected {
        Connected {
            services,
            live: None,
            me,
            place: None,
            generation: 0,
        }
    }

    /// Connect as `session` says, to the documents of `place`. Returns at
    /// once with this device's own copies of them; the node's changes arrive
    /// as they come.
    pub fn open(session: &Session, place: Place, generation: u64) -> Connected {
        platform::prepare();
        let options = Options {
            org: org_of(session),
            node: Some(sync_url(&node_of(session))),
            token: session.tokens.as_ref().map(|tokens| tokens.access_token.clone()),
        };
        let live = task_assembly::live_for(options, copies::owner_of(&place), DeviceZones);
        Connected {
            services: live.services.clone(),
            live: Some(live.clone()),
            me: creator_of(session),
            place: Some(place),
            generation,
        }
    }

    /// What the inbox, its card and the capture surface are handed.
    pub fn inbox(&self) -> InboxServices {
        let s = &self.services;
        InboxServices {
            captures: s.captures.clone(),
            todos: s.todos.clone(),
            events: s.events.clone(),
            timers: s.timers.clone(),
            projects: s.projects.clone(),
            me: self.me.clone(),
        }
    }
}

/// What Settings shows besides the session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    /// The orgs the node says the person is in.
    pub orgs: Vec<String>,
    /// Whether the node is reachable now; `None` with no node, and while a
    /// new connection has not had its first answer (`connecting`).
    pub online: Option<bool>,
    /// The node was only just called: too early to say it is out of reach.
    pub connecting: bool,
    /// The sign-in ran out by itself, and nobody has signed in since.
    pub sign_in_ended: bool,
    /// A sign-in is waiting for the browser.
    pub busy: bool,
    /// How the last attempt went, when it did not go well.
    pub message: Option<String>,
    /// Earlier copies on this device hold something that is not here.
    pub earlier: Option<Question>,
    /// It is being added.
    pub adding: bool,
    /// Why adding it did not work.
    pub not_added: Option<String>,
}

/// What one look at a connection finds, and what that amounts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Look {
    /// It is open now.
    online: bool,
    /// It has been open since it was made.
    answered: bool,
    /// Every copy on this device is read, and the node answered for each.
    synced: bool,
    /// How long it has been looked at, leaving out while the device slept.
    age: Duration,
}

impl Look {
    /// Look at `live`, which had `answered` or not at the look before.
    fn at(live: &Live, answered: bool, age: Duration) -> Look {
        let online = live.online();
        Look {
            online,
            answered: answered || online,
            synced: live.synced(),
            age,
        }
    }

    /// Whether the node is reachable, once that can be said.
    fn online(self) -> Option<bool> {
        (self.answered || self.age >= ANSWER).then_some(self.online)
    }

    /// Whether an empty screen means there is nothing.
    fn loaded(self) -> Loaded {
        if self.synced || self.age >= READ {
            Loaded::Ready
        } else {
            Loaded::Loading
        }
    }
}

/// The app's state, in signals every screen can read.
#[derive(Clone, Copy)]
pub struct Controller {
    pub connected: Signal<Connected>,
    pub session: Signal<Session>,
    pub status: Signal<Status>,
    /// Whether this device has the person's things yet, for the screens
    /// (`kit::loaded::LoadedNow`). With no node it has: what is here is all.
    pub loaded: Signal<Loaded>,
    /// What this device remembers about whose copies it has.
    pub register: Signal<Register>,
}

/// Whether the capture surface is open: set by the capture button and by the
/// inbox's own.
#[derive(Clone, Copy)]
pub struct Composing(pub Signal<bool>);

impl Controller {
    /// In a component: the app as this device left it.
    pub fn start() -> Controller {
        let session = crate::copies::with_account(platform::load_session());
        let node = node_of(&session);
        let mut register = crate::copies::register_for(&session, &node);
        let place = copies::enter(&mut register, session.account.as_ref(), &node);
        platform::save_register(&register);
        let connected = Connected::open(&session, place, 0);
        Controller::new(session, connected, register)
    }

    /// In a component: signals that live as long as it does.
    pub fn new(session: Session, connected: Connected, register: Register) -> Controller {
        let connecting = connected.live.is_some();
        Controller {
            connected: Signal::new(connected),
            session: Signal::new(session),
            status: Signal::new(Status {
                connecting,
                ..Status::default()
            }),
            loaded: Signal::new(if connecting { Loaded::Loading } else { Loaded::Ready }),
            register: Signal::new(register),
        }
    }

    /// Keep `session`, and connect as it says. The register is kept first: a
    /// place is never opened that it does not know of.
    fn install(mut self, session: Session) {
        let node = node_of(&session);
        let place = self.remember(|register| copies::enter(register, session.account.as_ref(), &node));
        platform::save_session(&session);
        let last = self.connected.peek().clone();
        if let Some(live) = &last.live {
            live.retire();
        }
        let next = Connected::open(&session, place, last.generation + 1);
        self.ask(None);
        // Before the screens start again on it: what was said of the last
        // connection is not true of this one.
        self.loaded.set(Loaded::Loading);
        self.tell(|status| {
            status.online = None;
            status.connecting = true;
            status.sign_in_ended = false;
        });
        self.connected.set(next);
        self.session.set(session);
    }

    /// Change the register, as it is kept now (another window of the app may
    /// have changed it), and keep it.
    fn remember<T>(mut self, change: impl FnOnce(&mut Register) -> T) -> T {
        if let Ok(Some(kept)) = platform::load_register() {
            self.register.set(kept);
        }
        let mut register = self.register.write();
        let answer = change(&mut register);
        platform::save_register(&register);
        answer
    }

    fn tell(mut self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status.write());
    }

    /// Sign in at `node_text` (the address typed; empty is this computer's
    /// own node): in the browser, then come back with tokens. A page goes
    /// away to the issuer instead and finishes in [`Controller::resume`].
    pub async fn sign_in(self, node_text: String) {
        // One sign-in at a time: a second click while the first is asking the
        // node would start another attempt, and on a page the browser leaves
        // with one attempt while the other is the one kept.
        if self.status.peek().busy {
            return;
        }
        self.tell(|status| {
            status.busy = true;
            status.message = None;
        });
        let outcome = self.try_sign_in(node_text.trim()).await;
        self.tell(|status| {
            status.busy = false;
            status.message = outcome.err();
        });
    }

    async fn try_sign_in(self, typed: &str) -> Result<(), String> {
        let node = if platform::NODE_IS_THE_PAGES || typed.is_empty() {
            platform::default_node()
        } else {
            typed.to_string()
        };
        let info = account::discover(&node, None)
            .await
            .ok_or_else(|| format!("Could not reach a Drive node at {node}."))?;
        let issuer = info.issuer_or_default();
        let attempt = Attempt::new(platform::random_hex).ok_or("This device has no randomness to sign in with.")?;
        match platform::browser_sign_in(&issuer, attempt, &node).await? {
            Browser::Away => Ok(()),
            Browser::Signed(tokens) => self.finish(node, *tokens).await,
        }
    }

    /// Tokens in hand: ask the node who they are and which orgs, then
    /// connect.
    async fn finish(self, node: String, tokens: Tokens) -> Result<(), String> {
        let info = account::discover(&node, Some(tokens.access_token.clone()))
            .await
            .ok_or("Signed in, but the node could not be reached.")?;
        if !info.signed_in {
            return Err("The node did not accept this sign-in.".to_string());
        }
        let chosen = self.session.peek().org.clone();
        let Pick::Org(org) = pick_org(&chosen, &info) else {
            return Err("You are not in any org on this node.".to_string());
        };
        // The computer's own node is not remembered: it follows `DRIVE_NODE`.
        let remembered = if platform::NODE_IS_THE_PAGES || node == platform::default_node() {
            String::new()
        } else {
            node
        };
        let account = copies::account_in(&tokens.access_token).ok_or("This sign-in does not say whose it is, so nothing was opened.")?;
        self.tell(|status| status.orgs = info.orgs.clone());
        self.install(Session {
            node: remembered,
            org,
            who: info.who,
            tokens: Some(tokens),
            account: Some(account),
        });
        Ok(())
    }

    /// A page that came back from the issuer: finish the sign-in it began.
    /// `false` when it did not come from one.
    #[cfg(target_arch = "wasm32")]
    pub async fn resume(self) -> bool {
        let Some((outcome, issuer, attempt, redirect, node)) = platform::callback() else {
            return false;
        };
        let result = match outcome {
            Ok(code) => match account::trade_code(&issuer, &code, &redirect, &attempt).await {
                Ok(tokens) => self.finish(node, tokens).await,
                Err(why) => Err(why),
            },
            Err(why) => Err(why.to_string()),
        };
        self.tell(|status| status.message = result.err());
        true
    }

    pub fn sign_out(self) {
        let session = self.session.peek().signed_out();
        self.tell(|status| status.message = None);
        self.install(session);
    }

    /// Open another org's documents.
    pub fn pick_org(self, org: String) {
        let mut session = self.session.peek().clone();
        if org_of(&session) == org {
            return;
        }
        session.org = org;
        self.install(session);
    }

    /// Ask the node which orgs the person is in.
    async fn refresh_orgs(self) {
        let session = self.session.peek().clone();
        let bearer = session.tokens.as_ref().map(|tokens| tokens.access_token.clone());
        if let Some(info) = account::discover(&node_of(&session), bearer).await {
            self.tell(|status| {
                if status.orgs != info.orgs {
                    status.orgs = info.orgs;
                }
            });
        }
    }

    /// For as long as the app runs: say how the connection stands, and
    /// whether this device has its things yet.
    pub async fn watch(mut self) {
        let mut watched = None;
        let mut answered = false;
        let mut age = Duration::ZERO;
        loop {
            let Connected { live, generation, .. } = self.connected.peek().clone();
            if watched != Some(generation) {
                watched = Some(generation);
                answered = false;
                age = Duration::ZERO;
            }
            let (online, loaded) = match &live {
                None => (None, Loaded::Ready),
                Some(live) => {
                    let look = Look::at(live, answered, age);
                    answered = look.answered;
                    (look.online(), look.loaded())
                }
            };
            // Read once is read: a document opened later (a project's) is not
            // the whole app arriving again.
            let loaded = if *self.loaded.peek() == Loaded::Ready {
                Loaded::Ready
            } else {
                loaded
            };
            let connecting = live.is_some() && online.is_none();
            let said = (self.status.peek().online, self.status.peek().connecting);
            if said != (online, connecting) {
                self.tell(|status| {
                    status.online = online;
                    status.connecting = connecting;
                });
            }
            set_if_changed(&mut self.loaded, loaded);
            let settled = !connecting && loaded == Loaded::Ready;
            let pause = if settled { LOOK_LATER } else { LOOK };
            futures_timer::Delay::new(pause).await;
            age += pause;
        }
    }

    /// For as long as the app runs: refresh the access token before it runs
    /// out.
    pub async fn keep_fresh(mut self) {
        self.refresh_orgs().await;
        let mut quiet_until = 0;
        loop {
            futures_timer::Delay::new(TICK).await;
            let now = platform::unix_seconds();
            let session = self.session.peek().clone();
            let Some(tokens) = &session.tokens else { continue };
            if now < quiet_until {
                continue;
            }
            match tokens.next(now, MARGIN) {
                Refreshed::Fresh | Refreshed::UntilItRunsOut => {}
                Refreshed::SignedOut => self.end_sign_in(),
                Refreshed::Ask(refresh_token) => match account::refresh(tokens, &refresh_token).await {
                    Ok(next) => {
                        if let Some(live) = &self.connected.peek().live {
                            live.set_token(Some(next.access_token.clone()));
                        }
                        let session = Session {
                            tokens: Some(next),
                            ..session.clone()
                        };
                        platform::save_session(&session);
                        self.session.set(session);
                    }
                    Err(why) if why.rejected_grant => self.end_sign_in(),
                    Err(_) => quiet_until = now + BACK_OFF,
                },
            }
        }
    }

    /// The issuer ended the sign-in: say so, and go on working offline, with
    /// the same person's documents.
    fn end_sign_in(self) {
        let session = self.session.peek().ended();
        self.install(session);
        self.tell(|status| {
            status.sign_in_ended = true;
            status.message = Some("Your sign-in ended. Sign in again to keep syncing.".to_string());
        });
    }

    /// For as long as the app runs: copy earlier copies to where they belong
    /// for certain, and ask about the others once it is known what the
    /// person has already.
    pub async fn look_after_copies(self) {
        let places = copies::places_here().await;
        let place = self.connected.peek().place.clone();
        if let Some(place) = place {
            self.remember(|register| register.found(&places, &place));
        }
        let (mut seen, mut quiet_until) = (None, 0);
        loop {
            let connected = self.connected.peek().clone();
            if seen != Some(connected.generation) {
                (seen, quiet_until) = (Some(connected.generation), 0);
            }
            if platform::unix_seconds() >= quiet_until && self.look_at_copies(&connected).await.is_err() {
                quiet_until = platform::unix_seconds() + COPIES_BACK_OFF;
            }
            futures_timer::Delay::new(TICK).await;
        }
    }

    async fn look_at_copies(self, connected: &Connected) -> Result<(), String> {
        let (Some(live), Some(place)) = (&connected.live, &connected.place) else {
            return Ok(());
        };
        let own = self.register.peek().to_copy(place);
        for origin in own {
            copies::add(live, &origin, Which::Every).await?;
            self.remember(|register| register.copied(&origin));
        }
        let org = org_of(&self.session.peek());
        let unclear = self.register.peek().to_ask(place, &org);
        if unclear.is_empty() || self.status.peek().earlier.is_some() || !live.synced() {
            return Ok(());
        }
        let (question, nothing_new) = copies::look(live, unclear).await?;
        // Somebody else may have signed in, or another org been opened.
        if *self.connected.peek() != *connected {
            return Ok(());
        }
        if !nothing_new.is_empty() {
            self.remember(|register| nothing_new.iter().for_each(|origin| register.added(origin, &org)));
        }
        self.ask(question);
        Ok(())
    }

    /// Put `question` to the person, or take the last one away.
    fn ask(self, question: Option<Question>) {
        self.tell(|status| {
            status.earlier = question;
            status.adding = false;
            status.not_added = None;
        });
    }

    /// The person's answer: the earlier changes go here.
    pub async fn add_earlier(self) {
        let connected = self.connected.peek().clone();
        let (Some(live), Some(question)) = (&connected.live, self.status.peek().earlier.clone()) else {
            return;
        };
        if self.status.peek().adding {
            return;
        }
        let org = org_of(&self.session.peek());
        self.tell(|status| {
            status.adding = true;
            status.not_added = None;
        });
        let mut problem = None;
        let mut left = question.clone();
        for origin in question.from {
            match copies::add(live, &origin, Which::ThisOrg).await {
                Ok(()) => {
                    left.from.retain(|other| *other != origin);
                    self.remember(|register| register.added(&origin, &org));
                }
                Err(why) => problem = Some(why),
            }
        }
        if *self.connected.peek() == connected {
            self.ask((!left.from.is_empty()).then_some(left));
            self.tell(|status| status.not_added = problem);
        }
    }

    /// The person's answer: they stay aside. Settings brings them up again.
    pub fn leave_earlier_aside(self) {
        let (Some(place), Some(question)) = (self.connected.peek().place.clone(), self.status.peek().earlier.clone()) else {
            return;
        };
        let org = org_of(&self.session.peek());
        self.remember(|register| question.from.iter().for_each(|origin| register.leave_aside(origin, &place, &org)));
        self.ask(None);
    }

    /// Whether the person left something aside here.
    pub fn has_aside(self) -> bool {
        let org = org_of(&self.session.read());
        let connected = self.connected.read();
        connected
            .place
            .as_ref()
            .is_some_and(|place| self.register.read().has_aside(place, &org))
    }

    /// Ask about it again.
    pub fn show_aside(self) {
        let Some(place) = self.connected.peek().place.clone() else { return };
        let org = org_of(&self.session.peek());
        self.remember(|register| register.ask_again(&place, &org));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(online: bool, answered: bool, synced: bool, seconds: u64) -> Look {
        Look {
            online,
            answered,
            synced,
            age: Duration::from_secs(seconds),
        }
    }

    #[test]
    fn a_new_connection_is_not_offline_until_it_had_its_time() {
        assert_eq!(look(false, false, false, 0).online(), None);
        assert_eq!(look(false, false, false, 4).online(), None);
        assert_eq!(look(false, false, false, 5).online(), Some(false));
        assert_eq!(look(true, true, false, 0).online(), Some(true));
        assert_eq!(look(false, true, true, 1).online(), Some(false), "it was there, and went");
    }

    #[test]
    fn an_empty_screen_is_believed_once_the_copies_are_read_or_time_is_up() {
        assert_eq!(look(true, true, false, 1).loaded(), Loaded::Loading);
        assert_eq!(look(true, true, true, 1).loaded(), Loaded::Ready);
        assert_eq!(look(false, false, false, 4).loaded(), Loaded::Ready);
    }
}
