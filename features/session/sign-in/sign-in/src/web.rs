//! A page's `config.json`, written beside it by the site that serves it: where
//! Drive's API is and where the issuer sends the page back.
//!
//! Both are paths on the page's own origin (`/studio/api`,
//! `/app/auth/callback`), so the page, the API and the sync socket share one
//! origin and `Cross-Origin-Embedder-Policy: require-corp` holds. A full
//! address is kept as it is.

use serde::Deserialize;

/// Where a page is served from, and so where its `config.json` and its
/// callback are: `Dioxus.toml`'s `base_path`.
pub const APP: &str = "/app";

/// The sign-in's path under [`APP`], when `config.json` does not say.
pub const CALLBACK: &str = "/app/auth/callback";

/// What `config.json` says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WebConfig {
    /// Drive's API base: `/studio/api`, or a full address.
    pub drive: String,
    /// Where the issuer comes back to: a path, or a full address.
    #[serde(default = "callback")]
    pub callback: String,
}

fn callback() -> String {
    CALLBACK.to_string()
}

/// Read a `config.json`. `None` when it is not one (a dev server answers any
/// path with the page).
pub fn parse_config(text: &str) -> Option<WebConfig> {
    let config: WebConfig = serde_json::from_str(text).ok()?;
    (!config.drive.trim().is_empty()).then_some(config)
}

/// `address` on `origin`: a path (`/studio/api`) is joined to the origin; a
/// full address is kept. No trailing `/`.
pub fn on_origin(origin: &str, address: &str) -> String {
    let address = address.trim();
    let joined = if address.starts_with("http://") || address.starts_with("https://") {
        address.to_string()
    } else {
        format!("{}/{}", origin.trim_end_matches('/'), address.trim_start_matches('/'))
    };
    joined.trim_end_matches('/').to_string()
}

/// Drive's API base for a page on `origin`: `config.drive` on it, or the
/// origin itself without a config.
pub fn api_base(origin: &str, config: Option<&WebConfig>) -> String {
    config.map_or_else(|| on_origin(origin, ""), |config| on_origin(origin, &config.drive))
}

/// Where the issuer sends a page on `origin` back to.
pub fn callback_url(origin: &str, config: Option<&WebConfig>) -> String {
    on_origin(origin, config.map_or(CALLBACK, |config| &config.callback))
}
