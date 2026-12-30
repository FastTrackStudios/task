//! A page: the browser's own storage, fetch, navigation and clock.

use std::collections::BTreeMap;

use kit::device::{Device, DeviceStore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sign_in::{APP, Attempt, Issuer, Register, Session, WebConfig, api_base, authorize_url, callback_url, parse_config};
use web_sys::Storage;

use super::Browser;
use crate::copies::Unreadable;

const SESSION: &str = "task:session";
const COPIES: &str = "task:copies";
const PENDING: &str = "task:sign-in";
const DEVICE: &str = "task:device";

/// Where one sign-in attempt waits while the page is at the issuer.
fn pending_key(state: &str) -> String {
    format!("{PENDING}:{state}")
}

/// Every attempt this page began: one came back, the others never will.
fn forget_pending(storage: &Storage) {
    let count = storage.length().unwrap_or(0);
    let keys: Vec<String> = (0..count)
        .filter_map(|at| storage.key(at).ok().flatten())
        .filter(|key| key == PENDING || key.starts_with(&format!("{PENDING}:")))
        .collect();
    for key in keys {
        // Storage refusing a removal leaves a stale attempt behind: harmless,
        // since an answer is matched to its own attempt by state.
        let _ = storage.remove_item(&key);
    }
}

fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn location() -> Option<web_sys::Location> {
    Some(web_sys::window()?.location())
}

/// The session this browser kept, or a new one.
pub fn load_session() -> Session {
    storage()
        .and_then(|storage| storage.get_item(SESSION).ok().flatten())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Keep the session (it holds tokens: this page's origin only).
pub fn save_session(session: &Session) {
    if let (Some(storage), Ok(text)) = (storage(), serde_json::to_string(session)) {
        let _ = storage.set_item(SESSION, &text);
    }
}

/// Whether this browser ever kept a session.
pub fn has_session() -> bool {
    storage().is_some_and(|storage| storage.get_item(SESSION).ok().flatten().is_some())
}

/// What this browser remembers about whose copies it has; `None` before it
/// kept anything.
///
/// # Errors
///
/// When it is there and can't be read.
pub fn load_register() -> Result<Option<Register>, Unreadable> {
    let kept = storage().and_then(|storage| storage.get_item(COPIES).ok().flatten());
    kept.map(|text| serde_json::from_str(&text).map_err(|_| Unreadable)).transpose()
}

/// Keep it.
pub fn save_register(register: &Register) {
    if let (Some(storage), Ok(text)) = (storage(), serde_json::to_string(register)) {
        let _ = storage.set_item(COPIES, &text);
    }
}

/// The device's own settings, in the browser's storage under one key.
struct StoredDevice;

impl StoredDevice {
    fn read() -> BTreeMap<String, String> {
        storage()
            .and_then(|storage| storage.get_item(DEVICE).ok().flatten())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
}

impl DeviceStore for StoredDevice {
    fn get(&self, key: &str) -> Option<String> {
        StoredDevice::read().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) {
        let mut values = StoredDevice::read();
        values.insert(key.to_string(), value.to_string());
        if let (Some(storage), Ok(text)) = (storage(), serde_json::to_string(&values)) {
            let _ = storage.set_item(DEVICE, &text);
        }
    }
}

pub fn device() -> Device {
    Device::new(StoredDevice)
}

thread_local! {
    /// The deploy's `config.json`, once read ([`load_config`]); none in dev.
    static CONFIG: std::cell::RefCell<Option<WebConfig>> = const { std::cell::RefCell::new(None) };
}

/// Read `config.json` beside the page (`/app/config.json`), before the app
/// starts. Without one (a dev server answers it with the page, or with
/// nothing) the page's own origin is the node.
pub async fn load_config() {
    let config = fetch_config().await;
    CONFIG.with(|slot| *slot.borrow_mut() = config);
}

async fn fetch_config() -> Option<WebConfig> {
    use wasm_bindgen::JsCast as _;
    let window = web_sys::window()?;
    let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(&format!("{APP}/config.json")))
        .await
        .ok()?;
    let response: web_sys::Response = response.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let text = wasm_bindgen_futures::JsFuture::from(response.text().ok()?)
        .await
        .ok()?
        .as_string()?;
    parse_config(&text)
}

/// The page's own origin (`https://task.fasttrackstudio.app`).
fn origin() -> String {
    location().and_then(|location| location.origin().ok()).unwrap_or_default()
}

/// The node a page talks to: Drive's API on its own origin (`config.json`'s
/// `drive`, `/studio/api`), else the origin itself.
pub fn default_node() -> String {
    CONFIG.with(|config| api_base(&origin(), config.borrow().as_ref()))
}

/// Where the issuer sends the page back to: `config.json`'s `callback`
/// (`/app/auth/callback`) on its own origin.
fn redirect() -> String {
    CONFIG.with(|config| callback_url(&origin(), config.borrow().as_ref()))
}

/// Whether the node is the page's own: always, for a page.
pub const NODE_IS_THE_PAGES: bool = true;

/// `GET url`, with `bearer` as the access token: the status and the JSON body.
pub async fn get_json(url: String, bearer: Option<String>) -> Option<(u16, Value)> {
    let mut request = reqwest::Client::new().get(&url);
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.ok()?;
    let status = response.status().as_u16();
    let text = response.text().await.ok()?;
    Some((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// `POST url` with a form body: the status and the JSON body.
pub async fn post_form(url: String, body: String) -> Option<(u16, Value)> {
    let response = reqwest::Client::new()
        .post(&url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .ok()?;
    let status = response.status().as_u16();
    let text = response.text().await.ok()?;
    Some((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// Go to a link: the browser hands a `season://` one to Season if it is there.
pub fn open_url(url: &str) {
    if let Some(location) = location() {
        let _ = location.assign(url);
    }
}

/// The name of the zone the browser is in (`Europe/London`), as `Intl` says
/// it: every browser and web view of the last years does.
pub fn zone_name() -> Option<String> {
    let format = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &js_sys::Object::new());
    js_sys::Reflect::get(&format.resolved_options(), &wasm_bindgen::JsValue::from_str("timeZone"))
        .ok()?
        .as_string()
}

/// The browser's offset from UTC at `at` (seconds since the epoch), in seconds.
pub fn local_offset(at: i64) -> i32 {
    let moment = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64 * 1000.0));
    // JavaScript counts minutes *behind* UTC.
    (-moment.get_timezone_offset() * 60.0) as i32
}

/// What waits in the page's storage while it is away at the issuer.
#[derive(Serialize, Deserialize)]
struct Pending {
    state: String,
    verifier: String,
    issuer: String,
    client_id: String,
    node: String,
}

/// Send the page to the issuer; it comes back to `/app/auth/callback`
/// ([`finish`]).
pub async fn browser_sign_in(issuer: &Issuer, attempt: Attempt, node: &str) -> Result<Browser, String> {
    let pending = Pending {
        state: attempt.state.clone(),
        verifier: attempt.verifier.clone(),
        issuer: issuer.issuer.clone(),
        client_id: issuer.client_id.clone(),
        node: node.to_string(),
    };
    let text = serde_json::to_string(&pending).map_err(|why| why.to_string())?;
    // Kept before leaving: once the page navigates this one is gone.
    storage()
        .ok_or("this browser keeps nothing")?
        .set_item(&pending_key(&attempt.state), &text)
        .map_err(|_| "this browser keeps nothing")?;
    open_url(&authorize_url(issuer, &redirect(), &attempt));
    Ok(Browser::Away)
}

/// What the page needs to finish a sign-in that began before it left: the
/// code in the address, and what was kept. `None` when none was begun here.
pub fn callback() -> Option<(Result<String, sign_in::CallbackError>, Issuer, Attempt, String, String)> {
    let search = location()?.search().ok()?;
    let storage = storage()?;
    // The attempt the issuer answered, found by the `state` it sent back: a
    // second click or another tab keeps its own, so none overwrites another.
    // (Before 26.12.2 one attempt was kept under PENDING itself.)
    let key = sign_in::callback_state(&search)
        .map(|state| pending_key(&state))
        .filter(|key| storage.get_item(key).ok().flatten().is_some())
        .unwrap_or_else(|| PENDING.to_string());
    let pending: Pending = serde_json::from_str(&storage.get_item(&key).ok().flatten()?).ok()?;
    forget_pending(&storage);
    let outcome = sign_in::parse_callback(&search, Some(&pending.state));
    let attempt = Attempt {
        verifier: pending.verifier,
        state: pending.state,
    };
    let issuer = Issuer {
        issuer: pending.issuer,
        client_id: pending.client_id,
    };
    Some((outcome, issuer, attempt, redirect(), pending.node))
}

/// A page has no `TASK_ORG`.
pub fn default_org() -> Option<String> {
    None
}

/// A page does not know who is using the computer.
pub fn user_name() -> Option<String> {
    None
}

/// A page keeps the documents' copies in its own storage: nothing to set up.
pub fn prepare() {}
