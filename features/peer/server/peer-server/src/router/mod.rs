//! The peer's HTTP routes.
//!
//! | Path | Is | Needs |
//! |---|---|---|
//! | `/health` | `{"status":"ok", …}`, for a load balancer or a person | nothing |
//! | `/dav/…`, `/.well-known/caldav`, `PROPFIND /` | Task's events as a CalDAV calendar (`caldav-server`) | an app password (Basic) or an issuer token (Bearer) |
//! | `/mcp` | the same actions as `task mcp`, over streamable HTTP | the same |
//! | everything else | the web build, if there is one (`index.html` for a path it has no file for), else 404 | nothing: it is the app's own shell, and its data comes through Drive's own sign-in |

use std::{path::PathBuf, sync::Arc};

use architect_mcp::{HttpRequest, Server};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    response::Response,
    routing::{any, get},
};
use caldav_server::{Config as DavConfig, TaskStore};
use event::Events;
use time::Zones;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::Authenticator;

/// The biggest MCP request taken.
const LIMIT: usize = 4 * 1024 * 1024;

/// What the routes are built from.
pub struct Parts<E, Z> {
    /// The org, for `/health`.
    pub org: String,
    pub store: Arc<TaskStore<E, Z>>,
    /// The commands as MCP tools.
    pub mcp: Arc<Server>,
    pub auth: Arc<Authenticator>,
    /// The web build's folder, if it exists.
    pub web: Option<PathBuf>,
    /// Whether the connection to Drive's node is open now.
    pub online: Arc<dyn Fn() -> bool + Send + Sync>,
}

struct App {
    org: String,
    mcp: Arc<Server>,
    auth: Arc<Authenticator>,
    online: Arc<dyn Fn() -> bool + Send + Sync>,
    dav: Router,
    web: Option<ServeDir<ServeFile>>,
}

/// The routes.
pub fn router<E, Z>(parts: Parts<E, Z>) -> Router
where
    E: Events + Send + Sync + 'static,
    Z: Zones + Send + Sync + 'static,
{
    let auth = parts.auth.clone();
    let dav = caldav_server::router(
        parts.store,
        move |credentials| auth.check(credentials),
        DavConfig {
            realm: "Task".into(),
            ..DavConfig::default()
        },
    );
    let web = parts
        .web
        .filter(|dir| dir.join("index.html").is_file())
        .map(|dir| ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html"))));
    let app = Arc::new(App {
        org: parts.org,
        mcp: parts.mcp,
        auth: parts.auth,
        online: parts.online,
        dav,
        web,
    });
    Router::new()
        .route("/health", get(health))
        .route("/mcp", any(mcp))
        .route("/.well-known/caldav", any(dav_of))
        .route("/dav", any(dav_of))
        .route("/dav/", any(dav_of))
        .route("/dav/{*rest}", any(dav_of))
        .fallback(other)
        .with_state(app)
}

fn status(code: StatusCode) -> Response {
    let mut out = Response::new(Body::empty());
    *out.status_mut() = code;
    out
}

async fn health(State(app): State<Arc<App>>) -> Response {
    let body = serde_json::json!({
        "status": "ok",
        "org": app.org,
        "drive": if (app.online)() { "online" } else { "offline" },
        "version": env!("CARGO_PKG_VERSION"),
    });
    let mut out = Response::new(Body::from(body.to_string()));
    out.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    out
}

/// CalDAV: `caldav-server`'s router asks who is calling.
async fn dav_of(State(app): State<Arc<App>>, request: Request) -> Response {
    dav(&app, request).await
}

async fn dav(app: &App, request: Request) -> Response {
    match app.dav.clone().oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

/// The web build; `PROPFIND /` is a phone that was given only the host and is
/// asking where the calendars are.
async fn other(State(app): State<Arc<App>>, request: Request) -> Response {
    if request.uri().path() == "/" && request.method().as_str().eq_ignore_ascii_case("PROPFIND") {
        return dav(&app, request).await;
    }
    let Some(web) = &app.web else {
        return status(StatusCode::NOT_FOUND);
    };
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return status(StatusCode::METHOD_NOT_ALLOWED);
    }
    match web.clone().oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    }
}

async fn mcp(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let signed_in = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| app.auth.check_header(Some(value)));
    if signed_in.is_none() {
        let mut out = status(StatusCode::UNAUTHORIZED);
        out.headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer realm=\"Task\", Basic realm=\"Task\""));
        return out;
    }
    let Ok(body) = to_bytes(body, LIMIT).await else {
        return status(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let call = HttpRequest {
        method: parts.method.as_str().to_string(),
        headers: parts
            .headers
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_string(), value.to_str().ok()?.to_string())))
            .collect(),
        body: body.to_vec(),
    };
    let server = app.mcp.clone();
    // A tool call reads and writes the documents: off the thread that serves.
    let Ok(reply) = tokio::task::spawn_blocking(move || server.handle_http(call)).await else {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let mut out = Response::new(Body::from(reply.body));
    *out.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in &reply.headers {
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(name.as_str()), HeaderValue::from_str(value)) {
            out.headers_mut().append(name, value);
        }
    }
    out
}

#[cfg(test)]
mod tests;
