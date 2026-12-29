//! The HTTP side: an axum router that finds out who is calling, then hands
//! the request to `caldav_wire::serve::handle` over a [`TaskStore`].
//!
//! The store's calls are short and in memory, so a request is answered
//! without leaving the task that took it.

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request as Incoming, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    response::Response as Outgoing,
    routing::any,
};
use caldav::Credentials;
use caldav_wire::{
    http::Request,
    serve::{Session, handle},
};
use event::Events;
use time::Zones;

use crate::TaskStore;

/// The biggest request body taken: a calendar object, or a report.
const LIMIT: usize = 8 * 1024 * 1024;

/// Where it is mounted and what it calls itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Where the tree of calendars starts: `/dav`, no trailing slash.
    /// `/.well-known/caldav` always points here, and is always at the root.
    pub prefix: String,
    /// What a device calls the sign-in it asks for.
    pub realm: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            prefix: "/dav".into(),
            realm: "Task".into(),
        }
    }
}

struct App<E, Z, A> {
    store: Arc<TaskStore<E, Z>>,
    check: A,
    config: Config,
}

/// A router answering CalDAV for `store`. `check` is given the credentials
/// a device sent and answers with the name of the person they belong to, or
/// `None` to turn them away. Nothing is answered without it, except where
/// `/.well-known/caldav` points.
///
/// # Panics
///
/// When the prefix is empty or doesn't start with `/`.
pub fn router<E, Z, A>(store: Arc<TaskStore<E, Z>>, check: A, config: Config) -> Router
where
    E: Events + Send + Sync + 'static,
    Z: Zones + Send + Sync + 'static,
    A: Fn(&Credentials) -> Option<String> + Send + Sync + 'static,
{
    let prefix = config.prefix.trim_end_matches('/').to_string();
    assert!(prefix.starts_with('/'), "the prefix is a path, like /dav");
    let app = Arc::new(App { store, check, config });
    Router::new()
        .route("/.well-known/caldav", any(serve::<E, Z, A>))
        .route("/", any(serve::<E, Z, A>))
        .route(&prefix, any(serve::<E, Z, A>))
        .route(&format!("{prefix}/"), any(serve::<E, Z, A>))
        .route(&format!("{prefix}/{{*rest}}"), any(serve::<E, Z, A>))
        .with_state(app)
}

fn answer(reply: &caldav_wire::http::Response) -> Outgoing {
    let mut out = Outgoing::new(Body::from(reply.body.clone()));
    *out.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in &reply.headers {
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(name.as_str()), HeaderValue::from_str(value)) {
            out.headers_mut().append(name, value);
        }
    }
    out
}

fn status(code: StatusCode) -> Outgoing {
    let mut out = Outgoing::new(Body::empty());
    *out.status_mut() = code;
    out
}

async fn serve<E, Z, A>(State(app): State<Arc<App<E, Z, A>>>, incoming: Incoming) -> Outgoing
where
    E: Events + Send + Sync + 'static,
    Z: Zones + Send + Sync + 'static,
    A: Fn(&Credentials) -> Option<String> + Send + Sync + 'static,
{
    let (parts, body) = incoming.into_parts();
    let path = parts.uri.path();
    let prefix = app.config.prefix.trim_end_matches('/').to_string();
    let method = parts.method.as_str().to_ascii_uppercase();

    // A device that was given only the host asks the root, or the well-known
    // address, where the calendars are: that is answered before sign-in.
    if path == "/.well-known/caldav" || (path == "/" && method == "PROPFIND") {
        let session = Session {
            user: String::new(),
            prefix: prefix.clone(),
        };
        return answer(&caldav_wire::http::Response::new(301).with_header("Location", &session.root_href()));
    }

    let user = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(credentials)
        .and_then(|credentials| (app.check)(&credentials));
    let Some(user) = user else {
        let mut out = status(StatusCode::UNAUTHORIZED);
        let challenge = format!("Basic realm=\"{}\", charset=\"UTF-8\"", app.config.realm.replace('"', ""));
        if let Ok(challenge) = HeaderValue::from_str(&challenge) {
            out.headers_mut().insert(header::WWW_AUTHENTICATE, challenge);
        }
        return out;
    };

    let url = parts
        .uri
        .path_and_query()
        .map_or_else(|| path.to_string(), |target| target.as_str().to_string());
    let headers = parts
        .headers
        .iter()
        .filter_map(|(name, value)| Some((name.as_str().to_string(), value.to_str().ok()?.to_string())))
        .collect();
    let Ok(body) = to_bytes(body, LIMIT).await else {
        return status(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let request = Request {
        method,
        url,
        headers,
        body: body.to_vec(),
    };
    answer(&handle(&app.store.one_answer(), &Session { user, prefix }, &request))
}

/// What an `Authorization` header holds.
fn credentials(header: &str) -> Option<Credentials> {
    let (scheme, rest) = header.split_once(' ')?;
    let rest = rest.trim();
    if scheme.eq_ignore_ascii_case("bearer") {
        return Some(Credentials::Bearer { token: rest.to_string() });
    }
    if scheme.eq_ignore_ascii_case("basic") {
        let decoded = String::from_utf8(base64(rest)?).ok()?;
        let (user, password) = decoded.split_once(':')?;
        return Some(Credentials::Basic {
            user: user.to_string(),
            password: password.to_string(),
        });
    }
    None
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0_u32;
    let mut have = 0;
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push(u8::try_from((bits >> have) & 0xff).expect("masked to a byte"));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use caldav_wire::http::basic_auth;

    use super::*;

    #[test]
    fn what_a_client_sends_is_read_back() {
        for (user, password) in [("me", "pw"), ("a", "b:c"), ("Aladdin", "open sesame"), ("ünï", "p")] {
            assert_eq!(
                credentials(&basic_auth(user, password)),
                Some(Credentials::Basic {
                    user: user.into(),
                    password: password.into()
                })
            );
        }
        assert_eq!(credentials("Bearer abc"), Some(Credentials::Bearer { token: "abc".into() }));
        assert_eq!(credentials("Digest x"), None);
        assert_eq!(credentials("Basic !!!"), None);
    }
}
