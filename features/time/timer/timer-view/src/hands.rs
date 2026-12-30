//! What the timer's buttons do, in one place: each sends one action through
//! the service, says why when it is refused, offers Undo where that is
//! honest, and keeps this device's note of which entry is paused.

use dioxus::prelude::*;
use kit::{
    Device, Environment,
    device::use_device,
    environment::use_environment,
    toast::{Toasts, Undo, use_toasts},
};
use time::Instant;
use timer::{Entry, EntryId, For, TimerAction, Timers as _};

use crate::{TimerServices, plan};

/// Where a device keeps the id of the entry it paused.
const PAUSED: &str = "timer.paused";

/// The entry this device paused last, for everything on the timer screen.
#[derive(Clone, Copy)]
pub(crate) struct PausedEntry(pub Signal<Option<EntryId>>);

/// The entry this device paused last, read when the screen opens: a pause
/// outlives the screen and the app.
pub(crate) fn paused_on(device: &Device) -> Option<EntryId> {
    device.get(PAUSED).filter(|id| !id.is_empty()).map(EntryId)
}

/// The buttons' hands: hold it, and call what the button says.
#[derive(Clone)]
pub(crate) struct Hands {
    services: TimerServices,
    environment: Environment,
    device: Device,
    toasts: Toasts,
    paused: PausedEntry,
}

/// The hands of this screen, inside `TimerView`.
pub(crate) fn use_hands(services: &TimerServices) -> Hands {
    Hands {
        services: services.clone(),
        environment: use_environment(),
        device: use_device(),
        toasts: use_toasts(),
        paused: use_context::<PausedEntry>(),
    }
}

impl Hands {
    /// Send an action, and say why when it is refused. Whether it was done.
    pub fn send(&self, action: TimerAction) -> bool {
        match self.services.timers.execute(action) {
            Ok(()) => true,
            Err(why) => {
                self.refuse(&why.to_string());
                false
            }
        }
    }

    /// Say why nothing was done.
    pub fn refuse(&self, why: &str) {
        let mut toasts = self.toasts;
        toasts.show("Could not do that", Some(why), None);
    }

    /// Start a timer, stopping the one that runs. Whether it started.
    pub fn start(&self, what: &str, on: For) -> bool {
        let done = self.send(plan::start(self.environment.new_id(), self.moment(), what, on));
        if done {
            self.remember(None);
        }
        done
    }

    /// Start the work of an earlier entry again, as a new one: how a row's
    /// Play continues it and how Resume ends a pause.
    pub fn again(&self, id: &str) {
        if let Some(entry) = self.services.timers.get(EntryId(id.to_string())) {
            self.start(&entry.description, entry.on);
        }
    }

    /// Stop the clock; one stopped by mistake is one Undo away.
    pub fn stop(&self) {
        let Some(entry) = self.end() else { return };
        self.remember(None);
        let (services, id) = (self.services.clone(), entry.id.clone());
        self.done("Stopped", &entry, move || {
            let _ = services.timers.execute(plan::reopen(&id));
        });
    }

    /// Stop the clock and keep the entry to come back to.
    pub fn pause(&self) {
        if let Some(entry) = self.end() {
            self.remember(Some(entry.id));
        }
    }

    /// Forget the pause: its time is logged already.
    pub fn discard(&self) {
        self.remember(None);
    }

    /// Delete an entry; Undo logs it again as it was.
    pub fn delete(&self, id: &EntryId) {
        let Some(entry) = self.services.timers.get(id.clone()) else {
            return;
        };
        if !self.send(TimerAction::Delete { id: id.clone() }) {
            return;
        }
        let (services, gone) = (self.services.clone(), entry.clone());
        self.done("Deleted", &entry, move || {
            let running = services.timers.log().running().map(|running| running.start);
            let _ = services.timers.execute(plan::bring_back(&gone, running));
        });
    }

    /// The sheet was closed before its time was logged: what it said can
    /// still be had.
    pub fn left(&self, action: TimerAction) {
        let services = self.services.clone();
        let mut toasts = self.toasts;
        let undo = Undo::new(move || {
            let _ = services.timers.execute(action.clone());
        });
        toasts.show("Not logged", None, Some(undo));
    }

    /// Stop the running entry, which comes back as it was closed.
    fn end(&self) -> Option<Entry> {
        let running = self.services.timers.log().running()?;
        let at = self.moment();
        let stop = TimerAction::Stop {
            at,
            id: Some(running.id.clone()),
            on: None,
        };
        self.send(stop).then_some(Entry { end: Some(at), ..running })
    }

    /// Now; or when the running entry began, if a device with a fast clock
    /// started it, since nothing ends before it starts.
    fn moment(&self) -> Instant {
        let now = self.environment.now();
        self.services.timers.log().running().map_or(now, |entry| now.max(entry.start))
    }

    /// Say what was done to `entry`, with the way back.
    fn done(&self, title: &str, entry: &Entry, back: impl Fn() + 'static) {
        let length = plan::short(entry.length(self.environment.now()).as_seconds());
        let detail = if entry.description.is_empty() {
            length
        } else {
            format!("{} · {length}", entry.description)
        };
        let mut toasts = self.toasts;
        toasts.show(title, Some(&detail), Some(Undo::new(back)));
    }

    fn remember(&self, id: Option<EntryId>) {
        let PausedEntry(mut paused) = self.paused;
        if *paused.peek() == id {
            return;
        }
        self.device.set(PAUSED, id.as_ref().map_or("", |id| id.0.as_str()));
        paused.set(id);
    }
}
