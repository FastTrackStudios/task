//! Whether this device has the person's things yet: a screen that is empty
//! because nothing arrived must not say there is nothing.

use dioxus::prelude::*;

/// What stands behind an empty screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Loaded {
    /// The copies are still being read, or the first sync has not answered:
    /// draw `states::LoadingState`.
    Loading,
    /// What is here is what there is: an empty list is an empty list.
    #[default]
    Ready,
}

/// The app says it through this context.
#[derive(Clone, Copy, PartialEq)]
pub struct LoadedNow(pub Signal<Loaded>);

/// How far the app is; `Ready` where nobody says (a test, a gallery).
pub fn use_loaded() -> Loaded {
    try_use_context::<LoadedNow>().map_or(Loaded::Ready, |now| *now.0.read())
}
