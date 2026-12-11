use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

use crate::{AUDIENCE, Keys, Principal, Refusal, base64::encode_url, max_age, verify};

const ISSUER: &str = "https://auth.example.test";
const NOW: u64 = 1_800_000_000;

fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("a key from a seed")
}

fn jwk(kid: &str, pair: &Ed25519KeyPair) -> Value {
    json!({ "kty": "OKP", "crv": "Ed25519", "x": encode_url(pair.public_key().as_ref()), "kid": kid, "alg": "EdDSA", "use": "sig" })
}

fn keys() -> Keys {
    let set = json!({ "keys": [jwk("k1", &pair(1)), { "kty": "RSA", "kid": "rsa", "n": "x", "e": "AQAB" }] });
    Keys::from_jwks(&set.to_string()).expect("a JWKS")
}

fn claims() -> Value {
    json!({
        "iss": ISSUER, "aud": AUDIENCE, "sub": "user-1", "iat": NOW - 100, "exp": NOW + 800, "token_use": "access",
        "email": "ana@example.test", "orgs": [{ "id": "o1", "slug": "personal", "role": "owner" }, { "slug": "band" }]
    })
}

fn sign(header: Value, claims: &Value, with: &Ed25519KeyPair) -> String {
    let signed = format!(
        "{}.{}",
        encode_url(header.to_string().as_bytes()),
        encode_url(claims.to_string().as_bytes())
    );
    format!("{signed}.{}", encode_url(with.sign(signed.as_bytes()).as_ref()))
}

fn good(claims: &Value) -> String {
    sign(json!({ "alg": "EdDSA", "kid": "k1", "typ": "JWT" }), claims, &pair(1))
}

#[test]
fn a_token_the_issuer_signed_says_who_and_which_orgs() {
    let principal = verify(&good(&claims()), &keys(), ISSUER, NOW).expect("accepted");
    assert_eq!(
        principal,
        Principal {
            who: "ana@example.test".into(),
            orgs: vec!["personal".into(), "band".into()]
        }
    );
    assert!(principal.is_in("band") && !principal.is_in("church"));
}

#[test]
fn only_the_ed25519_keys_of_a_jwks_are_kept() {
    assert_eq!(keys().len(), 1);
    assert!(keys().has("k1") && !keys().has("rsa"));
    assert!(Keys::from_jwks("nope").is_err());
    assert_eq!(Keys::from_jwks("{}"), Err(crate::KeysError::NoKeys));
}

#[test]
fn a_token_signed_by_anyone_else_or_changed_after_signing_is_refused() {
    let stranger = sign(json!({ "alg": "EdDSA", "kid": "k1" }), &claims(), &pair(2));
    assert_eq!(verify(&stranger, &keys(), ISSUER, NOW), Err(Refusal::BadSignature));

    let token = good(&claims());
    let mut parts: Vec<&str> = token.split('.').collect();
    let other = encode_url(json!({ "sub": "me", "iss": ISSUER }).to_string().as_bytes());
    parts[1] = &other;
    assert_eq!(verify(&parts.join("."), &keys(), ISSUER, NOW), Err(Refusal::BadSignature));
}

#[test]
fn a_key_nobody_published_asks_the_caller_to_fetch_again() {
    let token = sign(json!({ "alg": "EdDSA", "kid": "k9" }), &claims(), &pair(9));
    assert_eq!(verify(&token, &keys(), ISSUER, NOW), Err(Refusal::UnknownKey { kid: "k9".into() }));
    let hs256 = sign(json!({ "alg": "HS256", "kid": "old" }), &claims(), &pair(1));
    assert_eq!(
        verify(&hs256, &keys(), ISSUER, NOW),
        Err(Refusal::UnknownKey { kid: "old".into() }),
        "a token from before the switch is not decided here"
    );
}

#[test]
fn the_algorithm_comes_from_the_key_not_from_the_header() {
    let forged = sign(json!({ "alg": "HS256", "kid": "k1" }), &claims(), &pair(1));
    assert_eq!(
        verify(&forged, &keys(), ISSUER, NOW),
        Err(Refusal::WrongAlgorithm { alg: "HS256".into() })
    );
    let unsigned = format!(
        "{}.{}.",
        encode_url(json!({ "alg": "none", "kid": "k1" }).to_string().as_bytes()),
        encode_url(claims().to_string().as_bytes())
    );
    assert_eq!(verify(&unsigned, &keys(), ISSUER, NOW), Err(Refusal::Unsigned));
}

#[test]
fn a_device_statement_is_not_an_access_token() {
    let statement = sign(
        json!({ "alg": "EdDSA", "kid": "k1", "typ": "device-statement+jwt" }),
        &claims(),
        &pair(1),
    );
    assert_eq!(verify(&statement, &keys(), ISSUER, NOW), Err(Refusal::DeviceStatement));
}

#[test]
fn the_claims_must_be_the_issuers_for_this_audience_and_current() {
    let check = |change: &dyn Fn(&mut Value)| {
        let mut claims = claims();
        change(&mut claims);
        verify(&good(&claims), &keys(), ISSUER, NOW)
    };
    assert_eq!(check(&|c| c["iss"] = json!("https://evil.test")), Err(Refusal::WrongIssuer));
    assert_eq!(check(&|c| c["aud"] = json!("fts-device")), Err(Refusal::WrongAudience));
    assert!(
        check(&|c| c["aud"] = json!(["other", AUDIENCE])).is_ok(),
        "one of several audiences"
    );
    assert_eq!(check(&|c| c["token_use"] = json!("refresh")), Err(Refusal::NotAnAccessToken));
    assert_eq!(check(&|c| c["sub"] = json!("")), Err(Refusal::NoSubject));
    assert_eq!(check(&|c| c["exp"] = json!(NOW - 61)), Err(Refusal::Expired));
    assert!(check(&|c| c["exp"] = json!(NOW - 59)).is_ok(), "a minute of skew");
    assert_eq!(check(&|c| c["iat"] = json!(NOW + 61)), Err(Refusal::NotYet));
    assert_eq!(check(&|c| c["nbf"] = json!(NOW + 600)), Err(Refusal::NotYet));
    assert_eq!(check(&|c| c["orgs"] = json!([])), Err(Refusal::NoOrgs));
    assert_eq!(
        check(&|c| {
            c.as_object_mut().expect("an object").remove("orgs");
        }),
        Err(Refusal::NoOrgs),
        "a third-party token carries none"
    );
    assert!(
        check(&|c| c["iss"] = json!(format!("{ISSUER}/"))).is_ok(),
        "a trailing slash is the same issuer"
    );
}

#[test]
fn who_is_the_email_else_the_name_else_the_subject() {
    let who = |change: &dyn Fn(&mut Value)| {
        let mut claims = claims();
        change(&mut claims);
        verify(&good(&claims), &keys(), ISSUER, NOW).expect("accepted").who
    };
    assert_eq!(who(&|_| {}), "ana@example.test");
    assert_eq!(who(&|c| c["email"] = json!("")), "user-1");
    assert_eq!(
        who(&|c| {
            c["email"] = json!("");
            c["name"] = json!("Ana");
        }),
        "Ana"
    );
}

#[test]
fn strings_that_are_not_tokens_are_refused() {
    for text in ["", "abc", "a.b", "a.b.c.d", "!!.!!.!!"] {
        assert_eq!(verify(text, &keys(), ISSUER, NOW), Err(Refusal::NotAToken), "{text:?}");
    }
}

#[test]
fn how_long_the_keys_are_good_for_comes_from_the_cache_header() {
    assert_eq!(max_age("public, max-age=300"), Some(300));
    assert_eq!(max_age("no-store"), None);
}
