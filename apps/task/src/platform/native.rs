//! A desktop or a phone: files in the app's folder, HTTP over reqwest on the
//! Drive client's runtime, the system's browser for sign-in.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    time::Duration,
};

use kit::device::{Device, DeviceStore};
use serde_json::Value;
use sign_in::{Attempt, Issuer, Register, Session, authorize_url, parse_callback};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::Browser;
use crate::copies::Unreadable;

/// How long the browser has to come back.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The folder this app keeps its own things in: `TASK_APP_DIR`, else the
/// user's data folder. The documents' copies are in `documents` beside the
/// session and the device's settings.
pub fn app_dir() -> Option<PathBuf> {
    let chosen = std::env::var_os("TASK_APP_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let dir = chosen.or_else(|| dirs::data_dir().map(|dir| dir.join("app.fasttrackstudio.task")))?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The session this device kept, or a new one.
pub fn load_session() -> Session {
    app_dir()
        .and_then(|dir| std::fs::read(dir.join("session.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keep the session (it holds tokens: for this user only).
pub fn save_session(session: &Session) {
    let Some(dir) = app_dir() else { return };
    let Ok(bytes) = serde_json::to_vec_pretty(session) else { return };
    write_private(&dir.join("session.json"), &bytes);
}

/// Whether this device ever kept a session.
pub fn has_session() -> bool {
    app_dir().is_some_and(|dir| dir.join("session.json").exists())
}

/// What this device remembers about whose copies it has; `None` before it
/// kept anything.
///
/// # Errors
///
/// When it is there and can't be read.
pub fn load_register() -> Result<Option<Register>, Unreadable> {
    let Some(dir) = app_dir() else { return Ok(None) };
    match std::fs::read(dir.join("copies.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| Unreadable),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Unreadable),
    }
}

/// Keep it.
pub fn save_register(register: &Register) {
    let Some(dir) = app_dir() else { return };
    let Ok(bytes) = serde_json::to_vec_pretty(register) else { return };
    write_private(&dir.join("copies.json"), &bytes);
}

/// Write `bytes` to `path` whole or not at all, readable by this user only.
fn write_private(path: &Path, bytes: &[u8]) {
    let temporary = path.with_extension("part");
    let written = (|| {
        use std::io::Write as _;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&temporary)?.write_all(bytes)?;
        std::fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

/// The device's own settings (which view the calendar opened in, ...): a
/// JSON file, read once.
struct FileDevice {
    path: Option<PathBuf>,
    values: RefCell<BTreeMap<String, String>>,
}

impl DeviceStore for FileDevice {
    fn get(&self, key: &str) -> Option<String> {
        self.values.borrow().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) {
        let mut values = self.values.borrow_mut();
        values.insert(key.to_string(), value.to_string());
        if let (Some(path), Ok(bytes)) = (&self.path, serde_json::to_vec_pretty(&*values)) {
            write_private(path, &bytes);
        }
    }
}

pub fn device() -> Device {
    let path = app_dir().map(|dir| dir.join("device.json"));
    let values = path
        .as_ref()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    Device::new(FileDevice {
        path,
        values: RefCell::new(values),
    })
}

/// The node this device uses when none was chosen: `DRIVE_NODE`, else this
/// computer's own when it has a Drive agent, else the owner's hosted node
/// (always, on an iPhone).
pub fn default_node() -> String {
    let env = std::env::var("DRIVE_NODE").ok();
    sign_in::default_node(env.as_deref(), has_agent(), &drive_client::node_http())
}

/// Whether this computer has a Drive agent's config, where `drive-client`
/// looks for it: `DRIVE_AGENT_DIR`, else `drive-agent` in `XDG_DATA_HOME`
/// (or `~/.local/share`).
fn has_agent() -> bool {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let dir = var("DRIVE_AGENT_DIR").or_else(|| {
        let data = var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local").join("share")))?;
        Some(data.join("drive-agent"))
    });
    dir.is_some_and(|dir| dir.join("config.json").is_file())
}

/// Whether the node is the page's own: never, for an installed app.
pub const NODE_IS_THE_PAGES: bool = false;

/// `GET url`, with `bearer` as the access token: the status and the JSON
/// body (null when it is not JSON). `None` when the server cannot be reached.
pub async fn get_json(url: String, bearer: Option<String>) -> Option<(u16, Value)> {
    drive_client::on_runtime(async move {
        let mut request = reqwest::Client::new().get(&url).timeout(Duration::from_secs(15));
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.ok()?;
        let status = response.status().as_u16();
        let text = response.text().await.ok()?;
        Some((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    })
    .await
    .flatten()
}

/// `POST url` with a form body: the status and the JSON body.
pub async fn post_form(url: String, body: String) -> Option<(u16, Value)> {
    drive_client::on_runtime(async move {
        let response = reqwest::Client::new()
            .post(&url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        let status = response.status().as_u16();
        let text = response.text().await.ok()?;
        Some((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    })
    .await
    .flatten()
}

/// Open a link in whatever the system opens it with (the browser; Season for
/// a `season://` link). Failing to is not an error worth stopping for.
pub fn open_url(url: &str) {
    #[cfg(target_os = "ios")]
    super::ios::open_url(url);
    #[cfg(not(target_os = "ios"))]
    {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(target_os = "windows") {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(program)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// The name of the zone the device is in (`Europe/London`), when the system
/// says one.
pub fn zone_name() -> Option<String> {
    task_assembly::computer_zone()
}

/// The device's offset from UTC at `at` (seconds since the epoch), in seconds.
pub fn local_offset(at: i64) -> i32 {
    use chrono::{Local, Offset as _, TimeZone as _};
    Local
        .timestamp_opt(at, 0)
        .single()
        .map_or(0, |moment| moment.offset().fix().local_minus_utc())
}

/// Send the person to the issuer in the system's browser and take what comes
/// back. On an iPhone that is the system's sign-in sheet, which comes back on
/// the app's own scheme; elsewhere it is a port of this app's own on the
/// loopback address (RFC 8252), which the issuer takes for any port.
pub async fn browser_sign_in(issuer: &Issuer, attempt: Attempt, _node: &str) -> Result<Browser, String> {
    #[cfg(target_os = "ios")]
    {
        return super::ios::sign_in(issuer, attempt).await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        loopback(issuer, attempt).await
    }
}

#[cfg(not(target_os = "ios"))]
async fn loopback(issuer: &Issuer, attempt: Attempt) -> Result<Browser, String> {
    let listener =
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|why| format!("the app could not wait for the browser ({why})"))?;
    let port = listener.local_addr().map_err(|why| why.to_string())?.port();
    let redirect = format!("http://{}:{port}/auth/callback", Ipv4Addr::LOCALHOST);
    open_url(&authorize_url(issuer, &redirect, &attempt));
    let state = attempt.state.clone();
    let code = drive_client::on_runtime(catch(listener, state))
        .await
        .ok_or("the sign-in stopped")??;
    let tokens = crate::account::trade_code(issuer, &code, &redirect, &attempt).await?;
    Ok(Browser::Signed(Box::new(tokens)))
}

/// Wait on `listener` for the issuer's answer with `state`; each connection
/// is told it can close the tab. Another answer is shown an error and the
/// wait goes on, so nothing else on this computer can end the sign-in.
#[cfg(not(target_os = "ios"))]
async fn catch(listener: std::net::TcpListener, state: String) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|why| why.to_string())?;
    let listener = TcpListener::from_std(listener).map_err(|why| why.to_string())?;
    let answers = async {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { continue };
            let mut head = Vec::with_capacity(1024);
            let mut chunk = [0u8; 1024];
            while !head.windows(2).any(|pair| pair == b"\n\n") && !head.windows(4).any(|quad| quad == b"\r\n\r\n") && head.len() < 16 * 1024
            {
                match tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk)).await {
                    Ok(Ok(n)) if n > 0 => head.extend_from_slice(&chunk[..n]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&head);
            let target = head.lines().next().and_then(|line| {
                let mut parts = line.split(' ');
                match (parts.next(), parts.next()) {
                    (Some("GET"), Some(target)) => Some(target.to_string()),
                    _ => None,
                }
            });
            let search = target
                .as_deref()
                .and_then(|target| target.strip_prefix("/auth/callback"))
                .map(|rest| rest.to_string());
            let Some(search) = search else {
                reply(&mut stream, "404 Not Found", "Not found").await;
                continue;
            };
            let outcome = parse_callback(&search, Some(&state));
            match &outcome {
                Ok(_) => reply(&mut stream, "200 OK", "Signed in. You can close this tab and go back to Task.").await,
                Err(sign_in::CallbackError::StateMismatch) => {
                    reply(
                        &mut stream,
                        "200 OK",
                        "This is not the sign-in Task is waiting for. Close this tab and sign in from the app again.",
                    )
                    .await;
                    continue;
                }
                Err(why) => reply(&mut stream, "200 OK", &format!("{why}. You can close this tab.")).await,
            }
            return outcome.map_err(|why| why.to_string());
        }
    };
    tokio::time::timeout(BROWSER_TIMEOUT, answers)
        .await
        .map_err(|_| "the browser did not come back in time; try again".to_string())?
}

#[cfg(not(target_os = "ios"))]
async fn reply(stream: &mut tokio::net::TcpStream, status: &str, text: &str) {
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Task</title><body style=\"font-family:system-ui;margin:3rem\"><p>{}</p>",
        text.replace('<', "&lt;")
    );
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The org to open when none was chosen: `TASK_ORG`.
pub fn default_org() -> Option<String> {
    std::env::var("TASK_ORG").ok().filter(|org| !org.is_empty())
}

/// The name of whoever is using this computer, for captures made before
/// signing in.
pub fn user_name() -> Option<String> {
    std::env::var("USER").ok().filter(|user| !user.is_empty())
}

/// Before the first connection: the documents' copies go in the app's
/// folder (the client's folder is one for the whole process).
pub fn prepare() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Some(dir) = app_dir().map(|dir| dir.join("documents"))
            && std::fs::create_dir_all(&dir).is_ok()
        {
            task_assembly::keep_copies_in(&dir);
        }
    });
}
