use serde_json::json;

use super::*;
use crate::attempt::base64_url_for_tests as base64_url;

fn issuer() -> Issuer {
    Issuer {
        issuer: "https://auth.example/".into(),
        client_id: "drive".into(),
    }
}

fn attempt() -> Attempt {
    let mut draws = ["v".repeat(64), "s".repeat(64)].into_iter();
    Attempt::new(|| draws.next().unwrap_or_default()).expect("an attempt")
}

#[test]
fn the_authorize_url_carries_the_s256_challenge_and_state_but_never_the_verifier() {
    let a = attempt();
    let url = authorize_url(&issuer(), "http://127.0.0.1:5000/auth/callback", &a);
    assert!(url.starts_with("https://auth.example/oauth2/authorize?response_type=code&client_id=drive&"));
    assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fauth%2Fcallback"));
    assert!(url.contains("scope=openid%20email%20profile%20offline_access"));
    assert!(url.contains(&format!("code_challenge={}&code_challenge_method=S256", a.challenge())));
    assert!(url.contains(&format!("state={}", a.state)));
    assert!(!url.contains(&a.verifier));
}

#[test]
fn the_challenge_is_the_sha256_of_the_verifier_in_base64url() {
    // Checked against Python's hashlib and base64.urlsafe_b64encode.
    let a = Attempt {
        verifier: "dBjftJeZ4CVP-mJ92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
        state: "s".repeat(32),
    };
    assert_eq!(a.challenge(), "ngF5GsXcbwljx6u133FFr3Xht9xooA_DuaX_3QwODtc");
    // RFC 4648's vectors, with the padding dropped.
    assert_eq!(base64_url(b"f"), "Zg");
    assert_eq!(base64_url(b"fo"), "Zm8");
    assert_eq!(base64_url(b"foo"), "Zm9v");
    assert_eq!(base64_url(b"foob"), "Zm9vYg");
    assert_eq!(base64_url(&[0xfb, 0xff]), "-_8");
}

#[test]
fn an_attempt_needs_randomness() {
    assert_eq!(Attempt::new(String::new), None);
    assert_eq!(Attempt::new(|| "short".into()), None);
    let a = attempt();
    assert_ne!(a.verifier, a.state);
}

#[test]
fn the_token_requests_are_form_bodies_of_the_node_named_client() {
    let a = attempt();
    let body = code_body("abc/1", "http://127.0.0.1:5000/auth/callback", &issuer(), &a);
    assert_eq!(
        body,
        format!(
            "grant_type=authorization_code&code=abc%2F1&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fauth%2Fcallback&client_id=drive&code_verifier={}",
            a.verifier
        )
    );
    assert_eq!(
        refresh_body("r e/f", &issuer()),
        "grant_type=refresh_token&refresh_token=r%20e%2Ff&client_id=drive"
    );
}

#[test]
fn a_callback_with_this_state_gives_its_code() {
    let state = "s".repeat(64);
    assert_eq!(
        parse_callback(&format!("?code=abc%2F1&state={state}"), Some(&state)),
        Ok("abc/1".to_string())
    );
}

#[test]
fn a_callback_with_another_state_is_refused_even_a_refusal() {
    for search in ["?code=abc&state=other", "?code=abc", "?error=access_denied&state=other"] {
        assert_eq!(parse_callback(search, Some("mine")), Err(CallbackError::StateMismatch), "{search}");
    }
    assert_eq!(parse_callback("?code=abc&state=mine", None), Err(CallbackError::NotStarted));
}

#[test]
fn a_callback_with_an_error_says_which_and_one_without_a_code_is_refused() {
    assert_eq!(
        parse_callback("?error=access_denied&state=mine", Some("mine")),
        Err(CallbackError::Denied)
    );
    assert_eq!(
        parse_callback("?code=abc&error=temporarily_unavailable&state=mine", Some("mine")),
        Err(CallbackError::Failed("temporarily_unavailable".into())),
        "an error wins over a code beside it"
    );
    assert_eq!(parse_callback("?state=mine", Some("mine")), Err(CallbackError::NoCode));
    assert_eq!(parse_callback("?code=&state=mine", Some("mine")), Err(CallbackError::NoCode));
}

#[test]
fn components_round_trip_like_a_browsers() {
    assert_eq!(encode_component("a b/c?d=é"), "a%20b%2Fc%3Fd%3D%C3%A9");
    assert_eq!(parse_callback("?code=a%20b%2Fc&state=s", Some("s")), Ok("a b/c".to_string()));
    assert_eq!(
        parse_callback("?code=100%&state=s", Some("s")),
        Ok("100%".to_string()),
        "a malformed escape stays as it is"
    );
}

#[test]
fn a_node_says_who_it_is_which_orgs_and_where_to_sign_in() {
    let signed_in = node_info(&json!({
        "signed_in": true, "who": "ana@example.org", "default": "family",
        "orgs": ["family", "band"], "auth": {"issuer": "https://auth.example", "client_id": "drive"}
    }));
    assert!(signed_in.signed_in);
    assert_eq!(signed_in.who.as_deref(), Some("ana@example.org"));
    assert_eq!(signed_in.orgs, ["family", "band"]);
    assert_eq!(
        signed_in.issuer,
        Some(Issuer {
            issuer: "https://auth.example".into(),
            client_id: "task".into()
        }),
        "the node's own client (`drive`) is not the one Task signs in as"
    );

    let signed_out = node_info(&json!({"signed_in": false, "auth": null, "orgs": [], "default": ""}));
    assert_eq!(signed_out, NodeInfo::default(), "no issuer named");
    assert_eq!(
        signed_out.issuer_or_default(),
        Issuer {
            issuer: "https://auth.fasttrackstudio.app".into(),
            client_id: "task".into()
        },
        "the production issuer, as the one client"
    );
    assert_eq!(signed_in.issuer_or_default().issuer, "https://auth.example");
    assert_eq!(node_info(&json!("not an object")), NodeInfo::default());
}

#[test]
fn a_nodes_addresses_come_from_the_one_it_is_given() {
    assert_eq!(sync_url("https://drive.example"), "wss://drive.example/sync");
    assert_eq!(sync_url("https://drive.example/"), "wss://drive.example/sync");
    assert_eq!(sync_url("http://127.0.0.1:8096"), "ws://127.0.0.1:8096/sync");
    assert_eq!(sync_url("ws://127.0.0.1:8096/sync"), "ws://127.0.0.1:8096/sync");
    assert_eq!(sync_url("drive.example"), "wss://drive.example/sync");
    assert_eq!(orgs_url("wss://drive.example/sync"), "https://drive.example/orgs");
    assert_eq!(orgs_url("http://127.0.0.1:8096/"), "http://127.0.0.1:8096/orgs");
}

#[test]
fn tokens_are_read_from_the_issuers_answer_and_a_refresh_that_does_not_rotate_keeps_the_old_one() {
    let answer = json!({"access_token": "a1", "refresh_token": "r1", "expires_in": 900});
    let tokens = refreshed(&issuer(), 200, &answer, 1_000, None).expect("tokens");
    assert_eq!(
        (tokens.access_token.as_str(), tokens.refresh_token.as_deref(), tokens.expires_at),
        ("a1", Some("r1"), 1_900)
    );

    let no_rotation = json!({"access_token": "a2"});
    let again = refreshed(&issuer(), 200, &no_rotation, 2_000, Some("r1")).expect("tokens");
    assert_eq!(again.refresh_token.as_deref(), Some("r1"));
    assert_eq!(again.expires_at, 5_600, "an answer with no lifetime is the issuer's hour");

    assert!(refreshed(&issuer(), 200, &json!({}), 0, None).is_err(), "no access token");
}

#[test]
fn only_an_explicit_invalid_grant_rejects_the_refresh() {
    let invalid = json!({"error": "invalid_grant"});
    assert!(TokenError::response(400, &invalid).rejected_grant);
    assert!(TokenError::response(401, &invalid).rejected_grant);
    assert!(!TokenError::response(503, &invalid).rejected_grant);
    assert!(!TokenError::response(401, &json!({"error": "invalid_client"})).rejected_grant);
    assert!(!TokenError::response(429, &serde_json::Value::Null).rejected_grant);
    assert!(!TokenError::unavailable("offline").rejected_grant);
}

#[test]
fn tokens_say_when_to_refresh() {
    let tokens = |refresh: Option<&str>| Tokens {
        issuer: "https://auth.example".into(),
        client_id: "drive".into(),
        access_token: "a".into(),
        refresh_token: refresh.map(str::to_string),
        expires_at: 1_000,
    };
    assert_eq!(tokens(Some("r")).next(100, 60), Refreshed::Fresh);
    assert_eq!(tokens(Some("r")).next(950, 60), Refreshed::Ask("r".into()));
    assert_eq!(tokens(None).next(950, 60), Refreshed::UntilItRunsOut);
    assert_eq!(tokens(None).next(1_000, 60), Refreshed::SignedOut);
}

#[test]
fn which_org_opens_is_the_chosen_one_if_still_mine_else_the_default_else_the_first() {
    let info = |orgs: &[&str], default: &str| NodeInfo {
        orgs: orgs.iter().map(ToString::to_string).collect(),
        default: default.into(),
        ..NodeInfo::default()
    };
    assert_eq!(pick_org("band", &info(&["family", "band"], "family")), Pick::Org("band".into()));
    assert_eq!(pick_org("gone", &info(&["family", "band"], "family")), Pick::Org("family".into()));
    assert_eq!(pick_org("", &info(&["band", "family"], "")), Pick::Org("band".into()));
    assert_eq!(pick_org("band", &info(&[], "")), Pick::None);
}

#[test]
fn a_session_and_its_tokens_never_print_a_token_and_signing_out_keeps_the_place() {
    let session = Session {
        node: "https://drive.example".into(),
        org: "family".into(),
        who: Some("ana@example.org".into()),
        tokens: Some(Tokens {
            issuer: "https://auth.example".into(),
            client_id: "drive".into(),
            access_token: "SECRET-ACCESS".into(),
            refresh_token: Some("SECRET-REFRESH".into()),
            expires_at: 5,
        }),
        account: Some(AccountId {
            issuer: "https://auth.example".into(),
            subject: "u-1".into(),
        }),
    };
    let printed = format!("{session:?} {:?} {:?}", session.tokens, attempt());
    assert!(!printed.contains("SECRET"), "{printed}");
    assert!(!printed.contains(&"v".repeat(64)), "{printed}");
    assert!(session.is_signed_in());
    let ended = session.ended();
    assert!(!ended.is_signed_in(), "the issuer ended it");
    assert_eq!(
        (&ended.account, &ended.who),
        (&session.account, &session.who),
        "and the same person's documents stay open"
    );
    let out = session.signed_out();
    assert_eq!(out.account, None);
    assert!(!out.is_signed_in());
    assert_eq!(
        (out.node.as_str(), out.org.as_str(), out.who),
        ("https://drive.example", "family", None)
    );
    assert_eq!(Session::default().org_or_personal(), "personal");
    let json = serde_json::to_string(&session).expect("json");
    assert_eq!(serde_json::from_str::<Session>(&json).expect("back"), session);
    let older = r#"{"node":"","org":"family","who":null,"tokens":null}"#;
    assert_eq!(
        serde_json::from_str::<Session>(older).expect("one kept before accounts").account,
        None
    );
}

#[test]
fn every_platform_signs_in_as_the_task_client_whatever_the_node_names() {
    for client in [json!("drive"), json!("other"), json!(null)] {
        let info = node_info(&json!({"auth": {"issuer": "https://auth.example", "client_id": client}}));
        let issuer = info.issuer_or_default();
        assert_eq!(issuer.client_id, CLIENT_ID);
        let url = authorize_url(&issuer, "http://127.0.0.1:5000/auth/callback", &attempt());
        assert!(url.contains("&client_id=task&"), "{url}");
    }
    assert_eq!(Issuer::task(DEFAULT_ISSUER).client_id, "task");
}

#[test]
fn a_device_with_no_drive_of_its_own_uses_the_hosted_node() {
    let local = "http://127.0.0.1:8096";
    assert_eq!(default_node(None, false, local), "https://drive.fasttrackstudio.app", "an iPhone");
    assert_eq!(default_node(Some(""), false, local), HOSTED_NODE, "an empty DRIVE_NODE is unset");
    assert_eq!(default_node(Some("  "), false, local), HOSTED_NODE);
    assert_eq!(default_node(None, true, local), local, "a computer with a Drive agent keeps it");
    assert_eq!(
        default_node(Some(" http://10.0.0.5:8096 "), true, local),
        "http://10.0.0.5:8096",
        "DRIVE_NODE wins"
    );
    assert_eq!(default_node(Some("http://10.0.0.5:8096"), false, local), "http://10.0.0.5:8096");
    assert_eq!(sync_url(HOSTED_NODE), "wss://drive.fasttrackstudio.app/sync");
}

#[test]
fn config_json_is_read_and_its_paths_join_the_origin() {
    let config = parse_config(r#"{"drive": "/studio/api", "callback": "/app/auth/callback"}"#).expect("a config");
    assert_eq!(config.drive, "/studio/api");
    let origin = "https://task.fasttrackstudio.app";
    assert_eq!(api_base(origin, Some(&config)), "https://task.fasttrackstudio.app/studio/api");
    assert_eq!(
        callback_url(origin, Some(&config)),
        "https://task.fasttrackstudio.app/app/auth/callback"
    );
    // The node's addresses under that base, as Drive serves them (`--api-at`).
    assert_eq!(
        orgs_url(&api_base(origin, Some(&config))),
        "https://task.fasttrackstudio.app/studio/api/orgs"
    );
    assert_eq!(
        sync_url(&api_base(origin, Some(&config))),
        "wss://task.fasttrackstudio.app/studio/api/sync"
    );

    let absolute = parse_config(r#"{"drive": "https://drive.example/api/", "callback": "https://task.example/cb"}"#).expect("a config");
    assert_eq!(
        api_base(origin, Some(&absolute)),
        "https://drive.example/api",
        "a full address is kept"
    );
    assert_eq!(callback_url(origin, Some(&absolute)), "https://task.example/cb");

    assert_eq!(
        on_origin("http://localhost:8080/", "studio/api"),
        "http://localhost:8080/studio/api"
    );
}

#[test]
fn a_page_with_no_config_uses_its_own_origin_and_the_app_callback() {
    let origin = "http://localhost:8080";
    assert_eq!(api_base(origin, None), origin);
    assert_eq!(callback_url(origin, None), "http://localhost:8080/app/auth/callback");
    let only_drive = parse_config(r#"{"drive": "/studio/api"}"#).expect("a config");
    assert_eq!(only_drive.callback, "/app/auth/callback", "the callback has a default");
    assert_eq!(
        parse_config("<!doctype html><title>Task</title>"),
        None,
        "a dev server answers every path with the page"
    );
    assert_eq!(parse_config(r#"{"drive": ""}"#), None);
    assert_eq!(parse_config(r#"{}"#), None);
}

#[test]
fn the_state_an_answer_carries_names_its_attempt() {
    assert_eq!(crate::callback_state("?code=c&state=ab12").as_deref(), Some("ab12"));
    assert_eq!(crate::callback_state("?state=ab12&code=c").as_deref(), Some("ab12"));
    assert_eq!(crate::callback_state("?code=c"), None);
    assert_eq!(crate::callback_state("?code=c&state="), None);
}
