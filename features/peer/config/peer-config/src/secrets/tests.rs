use caldav::Credentials;

use super::*;

#[test]
fn a_generated_password_is_26_letters_in_groups_from_16_bytes() {
    let password = generate_password([0xab; 16]);
    assert_eq!(password.len(), 26 + 6, "26 letters and 6 dashes");
    assert!(password.chars().all(|c| c == '-' || ALPHABET.contains(&(c as u8))), "{password}");
    assert_ne!(password, generate_password([0xac; 16]));
    assert_eq!(password, generate_password([0xab; 16]), "the same bytes, the same password");
    assert_eq!(generate_password([0; 16]).replace('-', ""), "a".repeat(26));
    assert_eq!(
        generate_password([0xff; 16]).replace('-', "").chars().last(),
        Some('4'),
        "the last, short group is padded with zero bits"
    );
}

#[test]
fn an_app_password_is_kept_as_a_hash_and_checked_by_name() {
    let mut secrets = Secrets::default();
    let password = generate_password([7; 16]);
    secrets.add_app_password("iphone", &password).expect("added");
    let text = secrets.to_text();
    assert!(!text.contains(&password), "the password is not in the file:\n{text}");
    assert!(!text.contains(&password.replace('-', "")), "nor without its dashes");
    assert!(text.contains("sha256:"));

    assert!(secrets.app_password_is("iphone", &password));
    assert!(
        secrets.app_password_is("iphone", &password.to_uppercase().replace('-', " ")),
        "typed loosely"
    );
    assert!(!secrets.app_password_is("iphone", "wrong"));
    assert!(!secrets.app_password_is("ipad", &password), "another device's name");
    assert_eq!(secrets.app_password_owner(&password), Some("iphone"));
    assert_eq!(secrets.app_password_owner("wrong"), None);
}

#[test]
fn names_are_unique_words_and_a_device_can_be_signed_out() {
    let mut secrets = Secrets::default();
    secrets.add_app_password("iphone", "a").expect("added");
    assert_eq!(
        secrets.add_app_password("iphone", "b"),
        Err(SecretsError::NameTaken("iphone".into()))
    );
    for bad in ["", "my phone", "a:b"] {
        assert_eq!(secrets.add_app_password(bad, "c"), Err(SecretsError::BadName), "{bad:?}");
    }
    assert_eq!(secrets.app_password_names(), ["iphone"]);
    secrets.remove_app_password("iphone").expect("removed");
    assert!(!secrets.app_password_is("iphone", "a"));
    assert_eq!(
        secrets.remove_app_password("iphone"),
        Err(SecretsError::NoSuchAppPassword("iphone".into()))
    );
}

#[test]
fn account_credentials_come_back_by_their_secret_ref_and_survive_the_file() {
    let mut secrets = Secrets::default();
    secrets.set_account(
        "caldav/church",
        Secret::Basic {
            user: "ana".into(),
            password: "hunter2".into(),
        },
    );
    secrets.set_account("google/band", Secret::Bearer { token: "ya29.tok".into() });
    secrets.add_app_password("iphone", "pw").expect("added");

    let again = Secrets::parse(&secrets.to_text()).expect("read back");
    assert_eq!(again, secrets);
    assert_eq!(
        again.credentials("caldav/church"),
        Some(Credentials::Basic {
            user: "ana".into(),
            password: "hunter2".into()
        })
    );
    assert_eq!(
        again.credentials("google/band"),
        Some(Credentials::Bearer { token: "ya29.tok".into() })
    );
    assert_eq!(again.credentials("nobody"), None);
    assert!(again.has_account("caldav/church"));
    let mut again = again;
    assert!(again.remove_account("caldav/church"));
    assert!(!again.remove_account("caldav/church"));
}

#[test]
fn nothing_secret_is_printed() {
    let mut secrets = Secrets::default();
    secrets.set_account(
        "x",
        Secret::Basic {
            user: "ana".into(),
            password: "hunter2".into(),
        },
    );
    secrets.set_account("y", Secret::Bearer { token: "tok-123".into() });
    secrets.add_app_password("iphone", "pw").expect("added");
    let printed = format!("{secrets:?} {:?} {:?}", secrets.credentials("x"), secrets.credentials("y"));
    for secret in ["hunter2", "tok-123", "sha256"] {
        assert!(!printed.contains(secret), "{secret} was printed: {printed}");
    }
}

#[test]
fn an_empty_file_is_no_secrets_and_a_mistyped_one_is_refused() {
    assert_eq!(Secrets::parse("").expect("empty"), Secrets::default());
    assert!(matches!(Secrets::parse("surprise = 1"), Err(SecretsError::Toml(_))));
    assert!(matches!(
        Secrets::parse("[accounts.x]\nkind = \"oauth\""),
        Err(SecretsError::Toml(_))
    ));
}
