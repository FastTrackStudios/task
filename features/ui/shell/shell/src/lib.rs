//! Task's frame, carried over from old Task's look: where the screens sit and
//! how a person gets between them.
//!
//! - **Desktop (`md` and wider).** A top bar (the side column's toggle, the
//!   inbox's count, the running timer, the capture button), an icon rail on
//!   the left (the five screens, capture, and Settings at its foot), a side
//!   column naming each screen, and the screen.
//! - **Phone.** The page starts at the top of the screen. A floating pill of
//!   the five screens along the bottom with the capture button beside it,
//!   and a pill of the running clock beside that while a timer runs.
//! - **The capture surface** ([`composer::Composer`], old `ui.composer`):
//!   words go in as they are typed; Process now opens the inbox's card on
//!   them; Start timer files them as what a timer is for.
//! - **Settings** ([`settings::SettingsView`]): signing in and out, and which
//!   org's documents are open.
//!
//! The frame draws what it is handed and sends what the person does through
//! callbacks (`on_go`, `on_capture`): it knows no router, no service and no
//! clock beyond the environment `kit` provides. The app passes the rest.
#![forbid(unsafe_code)]

pub mod chrome;
pub mod composer;
pub mod earlier;
pub mod place;
pub mod settings;

pub use chrome::{Running, Shell, ShellProps};
pub use composer::Composer;
pub use earlier::{EarlierChanges, NotKept};
pub use place::Place;
pub use settings::{Account, SettingsView};

#[cfg(test)]
mod tests;
