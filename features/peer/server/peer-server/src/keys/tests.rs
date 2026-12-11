use std::sync::Mutex;

use futures_executor::block_on;
use issuer_token::Keys;

use super::*;

/// An issuer that answers from memory, and counts how often it was asked.
struct Memory {
    answers: Mutex<Vec<Result<Fetched, String>>>,
    asked: Mutex<usize>,
}

impl Memory {
    fn answering(answers: Vec<Result<Fetched, String>>) -> Memory {
        Memory {
            answers: Mutex::new(answers),
            asked: Mutex::new(0),
        }
    }
}

impl Fetch for Memory {
    async fn fetch(&self) -> Result<Fetched, String> {
        *self.asked.lock().expect("a count") += 1;
        self.answers.lock().expect("answers").remove(0)
    }
}

fn jwks(kid: &str) -> String {
    let key = crate::auth::tests::issuer_key();
    use ring::signature::KeyPair;
    format!(
        r#"{{"keys":[{{"kty":"OKP","crv":"Ed25519","kid":"{kid}","alg":"EdDSA","use":"sig","x":"{}"}}]}}"#,
        crate::auth::tests::base64_url(key.public_key().as_ref())
    )
}

fn answer(kid: &str, max_age: Option<u64>) -> Result<Fetched, String> {
    Ok(Fetched { body: jwks(kid), max_age })
}

#[test]
fn a_fetch_replaces_the_keys_and_says_when_to_fetch_again() {
    let cache = KeyCache::new();
    assert!(cache.keys().is_empty());
    let issuer = Memory::answering(vec![
        answer("k1", Some(300)),
        answer("k2", None),
        answer("k3", Some(5)),
        answer("k4", Some(86_400)),
    ]);
    assert_eq!(block_on(refresh(&cache, &issuer, None)), Ok(Duration::from_secs(300)));
    assert!(cache.keys().has("k1"));
    assert_eq!(
        block_on(refresh(&cache, &issuer, None)),
        Ok(Duration::from_secs(3600)),
        "no max-age: an hour at most"
    );
    assert!(
        cache.keys().has("k2") && !cache.keys().has("k1"),
        "the issuer drops old keys on purpose"
    );
    assert_eq!(
        block_on(refresh(&cache, &issuer, None)),
        Ok(Duration::from_secs(60)),
        "never more than once a minute"
    );
    assert_eq!(
        block_on(refresh(&cache, &issuer, None)),
        Ok(Duration::from_secs(3600)),
        "an hour at most"
    );
}

#[test]
fn a_fetch_that_fails_or_answers_nonsense_keeps_the_keys_held() {
    let cache = KeyCache::new();
    let issuer = Memory::answering(vec![
        answer("k1", None),
        Err("the issuer is unreachable".into()),
        Ok(Fetched {
            body: "<html>".into(),
            max_age: None,
        }),
    ]);
    block_on(refresh(&cache, &issuer, None)).expect("fetched");
    assert!(block_on(refresh(&cache, &issuer, None)).is_err());
    assert!(block_on(refresh(&cache, &issuer, None)).is_err());
    assert!(cache.keys().has("k1"), "still checking tokens");
}

#[test]
fn the_keys_are_kept_on_disk_so_a_peer_restarted_offline_still_checks_tokens() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("data/issuer-keys.json");
    let cache = KeyCache::new();
    let issuer = Memory::answering(vec![answer("k1", None)]);
    block_on(refresh(&cache, &issuer, Some(&file))).expect("fetched");
    assert!(file.is_file());

    let restarted = KeyCache::from_file(&file);
    assert!(restarted.keys().has("k1"));
    assert_eq!(
        Keys::from_jwks(&std::fs::read_to_string(&file).expect("kept"))
            .expect("a JWKS")
            .len(),
        1
    );
    assert!(
        KeyCache::from_file(&dir.path().join("nothing.json")).keys().is_empty(),
        "no copy yet"
    );
}

#[test]
fn asking_for_fresh_keys_is_remembered_once() {
    let cache = KeyCache::new();
    assert!(!cache.take_wanted());
    cache.want_fresh();
    cache.want_fresh();
    assert!(cache.take_wanted());
    assert!(!cache.take_wanted());
}
