//! Task's frame, carried over from old Task's look: where the screens sit and
//! how a person gets between them.
//!
//! - **Desktop (`md` and wider).** A top bar (the side column's toggle, the
//!   inbox's count, the timer: a box to start one, the running clock with
//!   Switch, Pause and Stop, today's total; the capture button), an icon rail
//!   on the left (the screens, capture, and Settings at its foot), a side
//!   column naming each screen, and the screen. The column opens by itself
//!   only from `lg` (1024px); the device keeps what the person chose.
//! - **Phone** (`foot`). The page starts at the top of the screen. Flush at
//!   the bottom five of the screens as symbols with their words (the projects
//!   are a switch on the to-dos), and the capture
//!   button (a swipe up starts a timer); over them, while a timer runs, a row
//!   with its name, its clock and Stop. Settings is on every page's header
//!   (`kit::section_header`), and in the drawer a swipe from the left edge
//!   opens.
//! - **The keys** ([`keys`]): one table, heard anywhere in the window, listed
//!   in Settings and by `?`.
//! - **The connection**: said in the side column, and in a pill on any screen
//!   once it has been gone for some seconds or the sign-in ran out.
//! - **The capture surface** ([`composer::Composer`], old `ui.composer`):
//!   words are read as they are typed ([`landing`]) and land as a thought,
//!   a to-do or an event; Process now opens the inbox's card on them; Start
//!   timer files them as what a timer is for.
//! - **Settings** ([`settings::SettingsView`]): signing in and out, which
//!   org's documents are open, and how the app looks.
//!
//! The frame draws what it is handed and sends what the person does through
//! callbacks (`on_go`, `on_capture`): it knows no router, no service and no
//! clock beyond the environment `kit` provides. The app passes the rest.
#![forbid(unsafe_code)]

pub mod chrome;
pub mod composer;
pub mod earlier;
mod foot;
pub mod keys;
pub mod landing;
pub mod nudges;
pub mod place;
pub mod settings;
mod timer_widget;

pub use chrome::{Running, Shell, ShellProps};
pub use composer::Composer;
pub use earlier::{EarlierChanges, NotKept};
pub use place::Place;
pub use settings::{Account, SettingsView};

#[cfg(test)]
mod tests;
