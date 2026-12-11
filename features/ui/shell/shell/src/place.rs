//! The places a person can be in the app.

use dioxus::prelude::*;
use lucide_dioxus::{CalendarDays, CircleCheck, House, Inbox, Settings, Timer};

/// A screen of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Today,
    Inbox,
    Todos,
    Calendar,
    Timer,
    Settings,
}

impl Place {
    /// The five screens, in the order the rail and the tab bar show them:
    /// Today first (what to do now), then the inbox, the to-dos, the
    /// calendar and the timer. Settings has its own button.
    pub const SCREENS: [Place; 5] = [Place::Today, Place::Inbox, Place::Todos, Place::Calendar, Place::Timer];

    pub fn label(self) -> &'static str {
        match self {
            Place::Today => "Today",
            Place::Inbox => "Inbox",
            Place::Todos => "To-dos",
            Place::Calendar => "Calendar",
            Place::Timer => "Timer",
            Place::Settings => "Settings",
        }
    }

    /// The word the place is in an address (`/todos`).
    pub fn path(self) -> &'static str {
        match self {
            Place::Today => "today",
            Place::Inbox => "inbox",
            Place::Todos => "todos",
            Place::Calendar => "calendar",
            Place::Timer => "timer",
            Place::Settings => "settings",
        }
    }

    pub fn icon(self, size: usize) -> Element {
        match self {
            Place::Today => rsx! { House { size } },
            Place::Inbox => rsx! { Inbox { size } },
            Place::Todos => rsx! { CircleCheck { size } },
            Place::Calendar => rsx! { CalendarDays { size } },
            Place::Timer => rsx! { Timer { size } },
            Place::Settings => rsx! { Settings { size } },
        }
    }
}
