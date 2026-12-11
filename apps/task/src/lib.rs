//! Task, the app: today, the inbox, the to-dos, the calendar and the timer on
//! a desk, a phone and in a browser, over Drive.
//!
//! The screens are the `*-view` crates; the frame around them is `shell`;
//! the services are `task-assembly`'s, live over Drive when the app runs.
//! What is here is what only the app knows: which node and org to connect
//! to and how a person signs in to it ([`state`]), where each address leads
//! ([`routes`]), the device's clock ([`clock`]), and what differs between a
//! desk, a phone and a page ([`platform`]).
//!
//! [`launch`] is what `main` calls. [`Root`] is the whole app, for a test or
//! another shell to mount.

use dioxus::prelude::*;
use kit::KitProvider;

pub mod account;
pub mod clock;
pub mod items;
pub mod platform;
pub mod routes;
pub mod state;

use routes::Route;
use state::{Connected, Controller};

/// The Tailwind sheet, compiled from the kit's input (`just css`). Inlined,
/// so it is there under `cargo run`, `dx` and a page alike (an `asset!` is
/// only served by a `dx` bundle).
const TAILWIND: &str = include_str!("../assets/tailwind.css");

/// The app, from the session this device kept.
#[component]
pub fn Root() -> Element {
    let controller = use_hook(|| {
        let session = platform::load_session();
        let connected = Connected::open(&session, 0);
        Controller::new(session, connected)
    });
    use_context_provider(|| controller);
    use_future(move || controller.keep_fresh());
    let environment = use_hook(clock::environment);
    let device = use_hook(platform::device);
    rsx! {
        document::Style { {TAILWIND} }
        KitProvider { environment, device,
            Router::<Route> {}
        }
    }
}

/// Run the app in this platform's window. A page first reads its
/// `config.json`.
pub fn launch() {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async {
        platform::load_config().await;
        dioxus::launch(Root);
    });
    #[cfg(not(target_arch = "wasm32"))]
    launch_native();
}

#[cfg(not(target_arch = "wasm32"))]
fn launch_native() {
    #[cfg(all(feature = "desktop", not(feature = "mobile")))]
    {
        use dioxus::desktop::{Config, WindowBuilder};
        let window = WindowBuilder::new().with_title("Task");
        dioxus::LaunchBuilder::new()
            .with_cfg(Config::new().with_window(window))
            .launch(Root);
        return;
    }
    #[allow(unreachable_code)]
    dioxus::launch(Root);
}

#[cfg(test)]
mod tests;
