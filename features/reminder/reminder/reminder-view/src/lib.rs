//! The reminders that stand now, as banners: one for each, with its words
//! ("Band practice starts in 10 minutes"), **Open** and **Dismiss**. The frame
//! draws them above whichever screen is open.
//!
//! Which reminders stand is `reminder::standing`'s rule, over what this device
//! knows and by its own clock, so a banner shows with no always-on peer, and
//! goes the moment its meeting moves, its capture is processed or its timer
//! stops. Dismissing one is written to the reminders, so it goes on every
//! device; opening one dismisses it too.
//!
//! **Handed in:** [`ReminderServices`], and `kit::KitProvider` above it. The
//! stores live in a hook outside reactive state; one signal holds the banners
//! and is set only when they changed.

use std::{cell::RefCell, rc::Rc};

use capture::{CaptureList, CapturesRef};
use dioxus::prelude::*;
use event::{Calendar, EventsRef, Window};
use kit::{
    components::{Button, ButtonSize, ButtonVariant, Text, TextVariant},
    environment::{Environment, use_environment},
    signals::{same_handle, set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::Bell;
use reminder::{About, Inputs, ReminderAction, ReminderList, RemindersRef, Rules, day_of, forget, standing, window};
use timer::{TimerLog, TimersRef};
use todo::{TodoList, TodosRef};

/// How often the clock is looked at: a reminder comes at most this late, and
/// the minutes it says are at most this old.
const LOOK_SECONDS: u32 = 15;

/// How many banners show at once; the rest wait behind a line that counts
/// them, so a morning of captures coming back doesn't cover the screen.
pub const MOST: usize = 3;

/// What the banners read and write, handed in by the app.
#[derive(Clone)]
pub struct ReminderServices {
    pub reminders: RemindersRef,
    pub captures: CapturesRef,
    pub todos: TodosRef,
    pub events: EventsRef,
    pub timers: TimersRef,
}

impl PartialEq for ReminderServices {
    fn eq(&self, other: &ReminderServices) -> bool {
        same_handle(&self.reminders, &other.reminders)
            && same_handle(&self.captures, &other.captures)
            && same_handle(&self.todos, &other.todos)
            && same_handle(&self.events, &other.events)
            && same_handle(&self.timers, &other.timers)
    }
}

/// One reminder as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Banner {
    pub id: String,
    pub words: String,
    pub about: About,
}

/// What the stores hold, as last heard.
#[derive(Default)]
struct Session {
    reminders: ReminderList,
    captures: CaptureList,
    todos: TodoList,
    calendar: Calendar,
    timers: TimerLog,
}

impl Session {
    /// `answer` over what is known now, where the person is. None in a zone
    /// the device doesn't know.
    fn ask<T>(&self, environment: &Environment, answer: impl FnOnce(&Inputs<'_>, &Rules) -> T) -> Option<T> {
        let (now, zone, rules) = (environment.now(), environment.zone(), Rules::default());
        let (today, today_start) = day_of(now, &zone, environment)?;
        let (from, to) = window(now, &rules, &self.reminders);
        let upcoming = self.calendar.range(environment, &Window::new(from, to, zone), &[]);
        let inputs = Inputs {
            now,
            today,
            today_start,
            captures: &self.captures,
            todos: &self.todos,
            upcoming: &upcoming,
            timers: &self.timers,
        };
        Some(answer(&inputs, &rules))
    }

    /// The banners to draw now, the latest due first.
    fn banners(&self, environment: &Environment) -> Vec<Banner> {
        let banners: Option<Vec<Banner>> = self.ask(environment, |inputs, rules| {
            standing(&self.reminders, inputs, rules)
                .into_iter()
                .map(|reminder| Banner {
                    words: reminder.words(inputs.now),
                    id: reminder.id.0,
                    about: reminder.about,
                })
                .collect()
        });
        banners.unwrap_or_default()
    }

    /// What dismissing the banner `id` sends: that it was seen, and with it,
    /// that dismissals of a month ago may go (no peer may be there to do it).
    /// One that no longer stands has nothing to dismiss.
    fn dismissal(&self, id: &str, environment: &Environment) -> Vec<ReminderAction> {
        let actions: Option<Vec<ReminderAction>> = self.ask(environment, |inputs, rules| {
            let shown = standing(&self.reminders, inputs, rules)
                .into_iter()
                .find(|reminder| reminder.id.0 == id);
            let seen = shown.map(|reminder| ReminderAction::DismissShown { reminder, at: inputs.now });
            seen.into_iter().chain(forget(&self.reminders, inputs)).collect()
        });
        actions.unwrap_or_default()
    }
}

/// The banners. `on_open` goes to what a reminder is about.
#[component]
pub fn ReminderBanners(services: ReminderServices, on_open: EventHandler<About>) -> Element {
    use capture::Captures as _;
    use event::Events as _;
    use reminder::Reminders as _;
    use timer::Timers as _;
    use todo::Todos as _;
    let environment = use_environment();
    let mut toasts = use_toasts();
    let session = use_hook(|| {
        Rc::new(RefCell::new(Session {
            reminders: services.reminders.list(),
            captures: services.captures.list(),
            todos: services.todos.list(),
            calendar: services.events.calendar(),
            timers: services.timers.log(),
        }))
    });
    let first = use_hook(|| session.borrow().banners(&environment));
    let mut drawn = use_signal(|| first.clone());
    let redraw = use_callback({
        let (session, environment) = (session.clone(), environment.clone());
        move |()| set_if_changed(&mut drawn, session.borrow().banners(&environment))
    });
    use_feed(
        {
            let reminders = services.reminders.clone();
            move || reminders.changes()
        },
        {
            let session = session.clone();
            move |list| {
                session.borrow_mut().reminders = list;
                redraw.call(());
            }
        },
    );
    use_feed(
        {
            let captures = services.captures.clone();
            move || captures.changes()
        },
        {
            let session = session.clone();
            move |list| {
                session.borrow_mut().captures = list;
                redraw.call(());
            }
        },
    );
    use_feed(
        {
            let todos = services.todos.clone();
            move || todos.changes()
        },
        {
            let session = session.clone();
            move |list| {
                session.borrow_mut().todos = list;
                redraw.call(());
            }
        },
    );
    use_feed(
        {
            let events = services.events.clone();
            move || events.changes()
        },
        {
            let session = session.clone();
            move |calendar| {
                session.borrow_mut().calendar = calendar;
                redraw.call(());
            }
        },
    );
    use_feed(
        {
            let timers = services.timers.clone();
            move || timers.changes()
        },
        {
            let session = session.clone();
            move |log| {
                session.borrow_mut().timers = log;
                redraw.call(());
            }
        },
    );
    let clock = environment.clone();
    use_future(move || {
        let clock = clock.clone();
        async move {
            loop {
                clock.sleep(LOOK_SECONDS).await;
                redraw.call(());
            }
        }
    });

    let on_dismiss = use_callback(move |id: String| {
        let actions = session.borrow().dismissal(&id, &environment);
        for action in actions {
            if let Err(why) = services.reminders.execute(action) {
                toasts.show("Could not dismiss that", Some(&why.to_string()), None);
            }
        }
    });

    let banners = drawn.read().clone();
    let more = banners.len().saturating_sub(MOST);
    rsx! {
        if !banners.is_empty() {
            section { class: "flex flex-col gap-2", "aria-label": "Reminders",
                for banner in banners.iter().take(MOST).cloned() {
                    BannerRow { key: "{banner.id}", banner, on_open, on_dismiss }
                }
                if more > 0 {
                    Text { variant: TextVariant::Muted, class: "px-3", "and {more} more" }
                }
            }
        }
    }
}

/// One banner. Its words are never cut short: "in 10 minutes" is at the end.
#[component]
fn BannerRow(banner: Banner, on_open: EventHandler<About>, on_dismiss: EventHandler<String>) -> Element {
    let (id, opened) = (banner.id.clone(), banner.clone());
    rsx! {
        div { class: "flex items-center gap-3 rounded-xl border border-border bg-card px-3 py-2",
            Bell { size: 16 }
            span { class: "min-w-0 flex-1 text-sm", "{banner.words}" }
            Button {
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Small,
                on_click: move |_| {
                    on_dismiss.call(opened.id.clone());
                    on_open.call(opened.about.clone());
                },
                "Open"
            }
            Button {
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Small,
                on_click: move |_| on_dismiss.call(id.clone()),
                "Dismiss"
            }
        }
    }
}

#[cfg(test)]
mod tests;
