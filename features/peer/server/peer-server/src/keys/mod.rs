//! The central auth issuer's published keys, kept for checking its tokens.
//!
//! Every request is checked against keys already in memory ([`KeyCache`]); a
//! background task ([`keep_fresh`]) fetches them (discovery, then the JWKS),
//! keeps them on disk so a peer restarted with the issuer unreachable still
//! checks tokens, and fetches again when they are due (the JWKS's
//! `max-age`, between a minute and an hour) or when a token named a key not
//! known (at most once a minute). A failed fetch keeps the keys it has.

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use issuer_token::{Keys, max_age};
use tokio::sync::Notify;

/// The fewest seconds between two fetches, and the most a set of keys is
/// trusted without one.
const LEAST: u64 = 60;
const MOST: u64 = 3600;

/// The JWKS as the issuer answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The JSON document.
    pub body: String,
    /// What `Cache-Control: max-age` said, in seconds.
    pub max_age: Option<u64>,
}

/// Something that gets the issuer's JWKS. The real one speaks HTTPS
/// ([`HttpFetch`]); a test answers from memory.
pub trait Fetch: Send + Sync {
    fn fetch(&self) -> impl Future<Output = Result<Fetched, String>> + Send;
}

/// The keys in memory, and whether a token has asked for fresher ones.
#[derive(Default)]
pub struct KeyCache {
    keys: RwLock<Keys>,
    wanted: AtomicBool,
    wake: Notify,
}

impl KeyCache {
    pub fn new() -> KeyCache {
        KeyCache::default()
    }

    /// Start from the keys kept on disk, if there are any.
    pub fn from_file(path: &Path) -> KeyCache {
        let cache = KeyCache::new();
        if let Some(keys) = std::fs::read_to_string(path).ok().and_then(|text| Keys::from_jwks(&text).ok()) {
            cache.replace(keys);
        }
        cache
    }

    /// The keys as they are now.
    pub fn keys(&self) -> Keys {
        self.keys.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn replace(&self, keys: Keys) {
        *self.keys.write().unwrap_or_else(std::sync::PoisonError::into_inner) = keys;
    }

    /// A token named a key that isn't here: ask for the keys again.
    pub fn want_fresh(&self) {
        self.wanted.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub(crate) fn take_wanted(&self) -> bool {
        self.wanted.swap(false, Ordering::SeqCst)
    }
}

/// Fetch once and keep what came: in memory, and at `file`. Returns how long
/// until it should be done again.
///
/// # Errors
///
/// What went wrong, in words, when the keys couldn't be fetched or read; the
/// keys already held are kept.
pub async fn refresh(cache: &KeyCache, fetch: &impl Fetch, file: Option<&Path>) -> Result<Duration, String> {
    let fetched = fetch.fetch().await?;
    let keys = Keys::from_jwks(&fetched.body).map_err(|why| why.to_string())?;
    if let Some(file) = file {
        // A copy that can't be kept only costs a fetch at the next start.
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(file, &fetched.body);
    }
    cache.replace(keys);
    Ok(Duration::from_secs(
        fetched.max_age.map_or(MOST, |seconds| seconds.clamp(LEAST, MOST)),
    ))
}

/// Keep the cache fresh for as long as the program runs: fetch at once, then
/// when due, or when a token asked, and never twice within a minute.
pub async fn keep_fresh(cache: Arc<KeyCache>, fetch: impl Fetch, file: Option<PathBuf>) {
    let least = Duration::from_secs(LEAST);
    loop {
        let due = match refresh(&cache, &fetch, file.as_deref()).await {
            Ok(due) => due,
            Err(why) => {
                tracing::warn!(keys.why = %why, keys.kept = cache.keys().len(), "the issuer's keys couldn't be fetched; the kept ones are used");
                least
            }
        };
        tokio::time::sleep(least).await;
        // A token that asked during that minute is remembered by the `Notify`.
        let _ = tokio::time::timeout(due.saturating_sub(least), cache.wake.notified()).await;
        cache.take_wanted();
    }
}

/// The real fetch: discovery (`/.well-known/openid-configuration`, whose
/// `issuer` must be the one configured) for the JWKS address, else the
/// issuer's own path.
pub struct HttpFetch {
    issuer: String,
    client: reqwest::Client,
}

impl HttpFetch {
    /// # Errors
    ///
    /// When the TLS setup can't be made.
    pub fn new(issuer: &str) -> Result<HttpFetch, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|why| why.without_url().to_string())?;
        Ok(HttpFetch {
            issuer: issuer.trim_end_matches('/').to_string(),
            client,
        })
    }
}

impl Fetch for HttpFetch {
    async fn fetch(&self) -> Result<Fetched, String> {
        let issuer = &self.issuer;
        let discovered = match self.client.get(format!("{issuer}/.well-known/openid-configuration")).send().await {
            Ok(answer) if answer.status().is_success() => {
                let text = answer.text().await.map_err(|why| why.without_url().to_string())?;
                let document: serde_json::Value = serde_json::from_str(&text).map_err(|why| why.to_string())?;
                if let Some(said) = document["issuer"].as_str()
                    && said.trim_end_matches('/') != issuer
                {
                    return Err(format!("discovery names another issuer ({said})"));
                }
                document["jwks_uri"].as_str().map(str::to_string)
            }
            _ => None,
        };
        let uri = discovered.unwrap_or_else(|| format!("{issuer}/auth/jwt/jwks"));
        let answer = self
            .client
            .get(&uri)
            .send()
            .await
            .map_err(|why| format!("the issuer is unreachable: {}", why.without_url()))?;
        if !answer.status().is_success() {
            return Err(format!("the JWKS answered {}", answer.status()));
        }
        let max_age = answer
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
            .and_then(max_age);
        let body = answer.text().await.map_err(|why| why.without_url().to_string())?;
        Ok(Fetched { body, max_age })
    }
}

#[cfg(test)]
mod tests;
