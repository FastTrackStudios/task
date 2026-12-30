//! What every Task screen shares.
//!
//! - **The theme** (`theme`): the token sheets and Tailwind input carried over
//!   from old Task as assets, the page that sets them, and the choice of
//!   dark, light or the system's.
//! - **Components** (`components`, `sheet`, `section_header`, `states`,
//!   `toast`): only the ones the kept screens draw with, ported from old
//!   Task's `ui-core` and the architect-ui parts it used.
//! - **The to-do circle** (`check`) every list completes with, and **`tap`**,
//!   the class that gives a small control a finger's 44px (`tailwind.css`).
//! - **Whether there is anything to show yet** (`loaded`).
//! - **What a screen is handed** (`environment`, `device`): the clock, zone
//!   and ids; the device's own settings. A screen reads neither the clock
//!   nor storage itself.
//! - **State rules** (`signals`): one signal per thing drawn, set only when
//!   it changed; the session behind services, followed by a feed.
//! - **Writing a time** (`format`).
#![forbid(unsafe_code)]

pub mod check;
pub mod cn;
pub mod components;
pub mod device;
pub mod environment;
pub mod format;
pub mod loaded;
pub mod section_header;
pub mod sheet;
pub mod signals;
pub mod states;
pub mod theme;
pub mod toast;

use dioxus::prelude::*;

pub use device::Device;
pub use environment::Environment;

/// The root of an app (or of the gallery): the theme, the toasts, the
/// clock and the device store, for every screen inside. `mode` is the
/// palette until this device has one of its own.
#[component]
pub fn KitProvider(environment: Environment, device: Device, #[props(default)] mode: theme::ThemeMode, children: Element) -> Element {
    use_context_provider(|| environment.clone());
    use_context_provider(|| device.clone());
    let theme = use_context_provider(|| theme::Theme::kept(&device, mode));
    rsx! {
        theme::ThemeProvider { mode: theme.mode(),
            toast::ToastRegion { {children} }
        }
    }
}
