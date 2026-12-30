//! The places a person can be in the app.

use dioxus::prelude::*;
use lucide_dioxus::{CalendarDays, CircleCheck, FolderKanban, House, Inbox, Settings, Timer};

/// A screen of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Today,
    Inbox,
    Todos,
    Projects,
    Calendar,
    Timer,
    Settings,
}

impl Place {
    /// The five a thumb has at the foot of a phone, in their order: Today
    /// first (what to do now), then the inbox, the to-dos, the calendar and
    /// the timer. The projects are a switch on the to-dos there, and Settings
    /// has its own button.
    pub const SCREENS: [Place; 5] = [Place::Today, Place::Inbox, Place::Todos, Place::Calendar, Place::Timer];

    /// The same with the projects: where there is room for them.
    pub const DESK: [Place; 6] = [
        Place::Today,
        Place::Inbox,
        Place::Todos,
        Place::Projects,
        Place::Calendar,
        Place::Timer,
    ];

    /// Which of [`Place::SCREENS`] is lit while the person is here.
    pub fn on_phone(self) -> Place {
        if self == Place::Projects { Place::Todos } else { self }
    }

    pub fn label(self) -> &'static str {
        match self {
            Place::Today => "Today",
            Place::Inbox => "Inbox",
            Place::Todos => "To-dos",
            Place::Projects => "Projects",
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
            Place::Projects => "projects",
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
            Place::Projects => rsx! { FolderKanban { size } },
            Place::Calendar => rsx! { CalendarDays { size } },
            Place::Timer => rsx! { Timer { size } },
            Place::Settings => rsx! { Settings { size } },
        }
    }
}
