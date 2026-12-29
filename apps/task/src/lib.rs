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
use kit::{KitProvider, loaded::LoadedNow};

pub mod account;
pub mod clock;
pub mod items;
pub mod nudges;
pub mod platform;
pub mod routes;
pub mod state;

use routes::Route;
use state::{Connected, Controller};

/// The Tailwind sheet, compiled from the kit's input (`just css`). Inlined,
/// so it is there under `cargo run`, `dx` and a page alike (an `asset!` is
/// only served by a `dx` bundle).
const TAILWIND: &str = include_str!("../assets/tailwind.css");

/// The page is the screen, edge to edge: the notch and the home indicator
/// are room the frame leaves (`env(safe-area-inset-*)`, 0 without
/// `viewport-fit=cover`), and focusing a small field zooms nothing.
const VIEWPORT: &str = "width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover";

/// The app's dark background, for what draws outside the page: a browser's
/// address bar.
const THEME_COLOR: &str = "#1e1e1e";

/// The same before the page has drawn anything, so opening the app is not a
/// white flash: the window's own colour.
#[cfg(all(not(target_arch = "wasm32"), any(feature = "desktop", feature = "mobile")))]
const WINDOW_BACKGROUND: (u8, u8, u8, u8) = (0x1e, 0x1e, 0x1e, 0xff);

/// And in the head of the empty page, ahead of the stylesheet. In a layer, so
/// the stylesheet's own word (a light theme) wins once it is there.
#[cfg(all(not(target_arch = "wasm32"), any(feature = "desktop", feature = "mobile")))]
const PAGE_HEAD: &str = r#"<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover"><style>@layer opening{html,body{background-color:#1e1e1e;color-scheme:dark}}</style>"#;

/// The app, from the session this device kept.
#[component]
pub fn Root() -> Element {
    let controller = use_hook(|| {
        let session = platform::load_session();
        let connected = Connected::open(&session, 0);
        Controller::new(session, connected)
    });
    use_context_provider(|| controller);
    use_context_provider(|| LoadedNow(controller.loaded));
    use_future(move || controller.watch());
    use_future(move || controller.keep_fresh());
    let environment = use_hook(clock::environment);
    let device = use_hook(platform::device);
    rsx! {
        document::Meta { name: "viewport", content: VIEWPORT }
        document::Meta { name: "theme-color", content: THEME_COLOR }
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
    #[cfg(any(feature = "desktop", feature = "mobile"))]
    {
        #[cfg(not(feature = "mobile"))]
        use dioxus::desktop::{Config, WindowBuilder};
        #[cfg(feature = "mobile")]
        use dioxus::mobile::Config;
        let config = Config::new()
            .with_background_color(WINDOW_BACKGROUND)
            .with_custom_head(PAGE_HEAD.to_string());
        #[cfg(not(feature = "mobile"))]
        let config = config.with_window(WindowBuilder::new().with_title("Task"));
        dioxus::LaunchBuilder::new().with_cfg(config).launch(Root);
        return;
    }
    #[allow(unreachable_code)]
    dioxus::launch(Root);
}

#[cfg(test)]
mod tests;
