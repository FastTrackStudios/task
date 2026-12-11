use std::sync::Arc;

use caldav::Credentials;
use issuer_token::{AUDIENCE, Keys};
use peer_config::Secrets;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

use super::*;
use crate::clock::ManualClock;

const ISSUER: &str = "https://auth.example.test";
const NOW: i64 = 1_800_000_000;

pub fn base64_url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |group, (at, byte)| group | (u32::from(*byte) << (16 - 8 * at)));
        for at in 0..=chunk.len() {
            out.push(ALPHABET[((group >> (18 - 6 * at)) & 63) as usize] as char);
        }
    }
    out
}

pub fn issuer_key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[5; 32]).expect("a key from a seed")
}

/// The issuer's published keys, with the one key.
pub fn published() -> Keys {
    let set = json!({ "keys": [{ "kty": "OKP", "crv": "Ed25519", "kid": "k1", "alg": "EdDSA", "use": "sig",
        "x": base64_url(issuer_key().public_key().as_ref()) }] });
    Keys::from_jwks(&set.to_string()).expect("a JWKS")
}

/// An access token the issuer would sign, for people in these orgs.
pub fn token(orgs: &[&str], kid: &str, exp: i64) -> String {
    let claims = json!({
        "iss": ISSUER, "aud": AUDIENCE, "sub": "user-1", "iat": NOW - 10, "exp": exp, "token_use": "access",
        "orgs": orgs.iter().map(|slug| json!({ "slug": slug })).collect::<Vec<Value>>()
    });
    let signed = format!(
        "{}.{}",
        base64_url(json!({ "alg": "EdDSA", "kid": kid }).to_string().as_bytes()),
        base64_url(claims.to_string().as_bytes())
    );
    format!("{signed}.{}", base64_url(issuer_key().sign(signed.as_bytes()).as_ref()))
}

pub fn secrets_with_iphone() -> (Secrets, String) {
    let mut secrets = Secrets::default();
    let password = peer_config::generate_password([3; 16]);
    secrets.add_app_password("iphone", &password).expect("added");
    (secrets, password)
}

pub fn authenticator(secrets: Secrets) -> (Authenticator, Arc<KeyCache>, Arc<ManualClock>) {
    let keys = Arc::new(KeyCache::new());
    keys.replace(published());
    let clock = Arc::new(ManualClock::at(NOW));
    let auth = Authenticator::new(
        "personal",
        "me",
        &format!("{ISSUER}/"),
        Arc::new(SharedSecrets::fixed(secrets)),
        keys.clone(),
        clock.clone(),
    );
    (auth, keys, clock)
}

fn basic(user: &str, password: &str) -> Credentials {
    Credentials::Basic {
        user: user.into(),
        password: password.into(),
    }
}

#[test]
fn a_device_signs_in_with_its_app_password_whatever_user_name_was_typed() {
    let (secrets, password) = secrets_with_iphone();
    let (auth, _, _) = authenticator(secrets);
    assert_eq!(auth.check(&basic("me", &password)), Some("me".into()));
    assert_eq!(auth.check(&basic("whatever", &password)), Some("me".into()));
    assert_eq!(
        auth.check(&basic("me", &password.replace('-', ""))),
        Some("me".into()),
        "typed without dashes"
    );
    assert_eq!(auth.check(&basic("me", "wrong")), None);
    assert_eq!(auth.check(&basic("me", "")), None);
}

#[test]
fn with_no_app_passwords_nobody_signs_in_by_password() {
    let (auth, _, _) = authenticator(Secrets::default());
    assert_eq!(auth.check(&basic("me", "")), None);
    assert_eq!(auth.check(&basic("me", "anything")), None);
}

#[test]
fn a_member_of_the_org_signs_in_with_the_issuers_token() {
    let (auth, _, _) = authenticator(Secrets::default());
    let bearer = |token: String| Credentials::Bearer { token };
    assert_eq!(
        auth.check(&bearer(token(&["personal", "band"], "k1", NOW + 600))),
        Some("me".into())
    );
    assert_eq!(
        auth.check(&bearer(token(&["band"], "k1", NOW + 600))),
        None,
        "not a member of this peer's org"
    );
    assert_eq!(auth.check(&bearer(token(&["personal"], "k1", NOW - 600))), None, "expired");
    assert_eq!(auth.check(&bearer("not-a-token".into())), None);
}

#[test]
fn a_token_with_a_key_nobody_published_is_refused_and_asks_for_the_keys_again() {
    let (auth, keys, _) = authenticator(Secrets::default());
    assert!(!keys.take_wanted());
    assert_eq!(
        auth.check(&Credentials::Bearer {
            token: token(&["personal"], "k2", NOW + 600)
        }),
        None
    );
    assert!(keys.take_wanted(), "a fresh fetch was asked for");
    assert!(!keys.take_wanted(), "once");
}

#[test]
fn a_peer_with_no_keys_yet_turns_tokens_away() {
    let (auth, keys, _) = authenticator(Secrets::default());
    keys.replace(Keys::default());
    assert_eq!(
        auth.check(&Credentials::Bearer {
            token: token(&["personal"], "k1", NOW + 600)
        }),
        None
    );
}

#[test]
fn an_authorization_header_is_read_as_basic_or_bearer() {
    assert_eq!(credentials_of("Bearer abc"), Some(Credentials::Bearer { token: "abc".into() }));
    assert_eq!(credentials_of("bearer abc"), Some(Credentials::Bearer { token: "abc".into() }));
    for (user, password) in [("me", "pw"), ("a", "b:c"), ("Aladdin", "open sesame"), ("ünï", "p")] {
        assert_eq!(credentials_of(&caldav_wire_basic(user, password)), Some(basic(user, password)));
    }
    assert_eq!(credentials_of("Digest x"), None);
    assert_eq!(credentials_of("Basic !!!"), None);
    assert_eq!(credentials_of("Basic"), None);
}

/// RFC 7617's header, written here so this test needs nothing else.
fn caldav_wire_basic(user: &str, password: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = format!("{user}:{password}").into_bytes();
    let mut out = String::from("Basic ");
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |n, (i, byte)| n | (u32::from(*byte) << (16 - 8 * i)));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

#[test]
fn a_header_is_checked_whole() {
    let (secrets, password) = secrets_with_iphone();
    let (auth, _, _) = authenticator(secrets);
    assert_eq!(auth.check_header(Some(&caldav_wire_basic("me", &password))), Some("me".into()));
    assert_eq!(auth.check_header(Some(&caldav_wire_basic("me", "nope"))), None);
    assert_eq!(auth.check_header(None), None);
}
