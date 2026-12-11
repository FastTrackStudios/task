//! The secrets file: outside calendar credentials and app passwords.

use std::{collections::BTreeMap, fmt};

use caldav::Credentials;
use ring::digest;
use serde::{Deserialize, Serialize};

/// What a secret file holds for one outside account. Never printed: its
/// `Debug` hides the password and the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Secret {
    /// A user name and password, or an app password (iCloud, Fastmail, Nextcloud).
    Basic { user: String, password: String },
    /// An OAuth access token (Google).
    Bearer { token: String },
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Secret::Basic { user, .. } => write!(f, "Basic({user}, ****)"),
            Secret::Bearer { .. } => f.write_str("Bearer(****)"),
        }
    }
}

impl Secret {
    /// What the CalDAV client is handed when it is made.
    pub fn credentials(&self) -> Credentials {
        match self {
            Secret::Basic { user, password } => Credentials::Basic {
                user: user.clone(),
                password: password.clone(),
            },
            Secret::Bearer { token } => Credentials::Bearer { token: token.clone() },
        }
    }
}

/// A device's app password, as it is kept: the name it was made under and the
/// SHA-256 of the password. The password is long and random, so a hash with no
/// salt is as good as any; the file is also mode 0600.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPassword {
    pub name: String,
    /// `sha256:` and the hex of the digest.
    pub hash: String,
}

/// Why the secrets can't be read or changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretsError {
    #[error("the secrets file isn't valid: {0}")]
    Toml(String),
    #[error("there is already an app password named {0}")]
    NameTaken(String),
    #[error("there is no app password named {0}")]
    NoSuchAppPassword(String),
    #[error("a name is words with no spaces, like iphone")]
    BadName,
}

/// The whole secrets file.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    /// Each outside account's credential, by the `secret_ref` of its record.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<String, Secret>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    app_passwords: Vec<AppPassword>,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("accounts", &self.accounts.keys().collect::<Vec<_>>())
            .field(
                "app_passwords",
                &self.app_passwords.iter().map(|each| &each.name).collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// The 32 letters of base32, lower case: no 0, 1, 8 or 9 to mistake for o, l
/// or b.
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// A new app password from 16 random bytes (128 bits): 26 letters and digits
/// in groups of four, `xxxx-xxxx-xxxx-xxxx-xxxx-xxxx-xx`, easy to read off a screen and
/// type on a phone. The bytes come from the caller, so this stays pure.
pub fn generate_password(random: [u8; 16]) -> String {
    let mut bits = 0_u32;
    let mut have = 0;
    let mut letters = String::with_capacity(26);
    for byte in random {
        bits = (bits << 8) | u32::from(byte);
        have += 8;
        while have >= 5 {
            have -= 5;
            letters.push(ALPHABET[((bits >> have) & 31) as usize] as char);
        }
    }
    if have > 0 {
        letters.push(ALPHABET[((bits << (5 - have)) & 31) as usize] as char);
    }
    let mut out = String::with_capacity(32);
    for (at, letter) in letters.chars().enumerate() {
        if at > 0 && at % 4 == 0 {
            out.push('-');
        }
        out.push(letter);
    }
    out
}

/// What is typed is compared without dashes, spaces or case.
fn normalized(password: &str) -> String {
    password
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Whether two hashes are the same, taking as long either way.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0_u8, |different, (x, y)| different | (x ^ y)) == 0
}

fn hash_of(password: &str) -> String {
    let digest = digest::digest(&digest::SHA256, normalized(password).as_bytes());
    let mut out = String::from("sha256:");
    for byte in digest.as_ref() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

impl Secrets {
    /// The secrets in `text` (TOML; may be empty).
    ///
    /// # Errors
    ///
    /// [`SecretsError::Toml`] when it isn't a secrets file.
    pub fn parse(text: &str) -> Result<Secrets, SecretsError> {
        toml::from_str(text).map_err(|why| SecretsError::Toml(why.to_string()))
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        toml::to_string_pretty(self).expect("secrets are TOML")
    }

    /// The credential an account record names by its `secret_ref`.
    pub fn credentials(&self, secret_ref: &str) -> Option<Credentials> {
        self.accounts.get(secret_ref).map(Secret::credentials)
    }

    pub fn has_account(&self, secret_ref: &str) -> bool {
        self.accounts.contains_key(secret_ref)
    }

    /// Keep this credential under `secret_ref`, replacing the last.
    pub fn set_account(&mut self, secret_ref: &str, secret: Secret) {
        self.accounts.insert(secret_ref.to_string(), secret);
    }

    /// Forget a credential. Whether there was one.
    pub fn remove_account(&mut self, secret_ref: &str) -> bool {
        self.accounts.remove(secret_ref).is_some()
    }

    /// Keep a new app password under `name`, as its hash.
    ///
    /// # Errors
    ///
    /// [`SecretsError::BadName`] for a name with spaces or none,
    /// [`SecretsError::NameTaken`] for one in use.
    pub fn add_app_password(&mut self, name: &str, password: &str) -> Result<(), SecretsError> {
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains(':') {
            return Err(SecretsError::BadName);
        }
        if self.app_passwords.iter().any(|each| each.name == name) {
            return Err(SecretsError::NameTaken(name.to_string()));
        }
        self.app_passwords.push(AppPassword {
            name: name.to_string(),
            hash: hash_of(password),
        });
        Ok(())
    }

    /// Forget a device's app password: that device is signed out.
    ///
    /// # Errors
    ///
    /// [`SecretsError::NoSuchAppPassword`].
    pub fn remove_app_password(&mut self, name: &str) -> Result<(), SecretsError> {
        let before = self.app_passwords.len();
        self.app_passwords.retain(|each| each.name != name);
        if self.app_passwords.len() == before {
            return Err(SecretsError::NoSuchAppPassword(name.to_string()));
        }
        Ok(())
    }

    /// The names of the devices that have one.
    pub fn app_password_names(&self) -> Vec<&str> {
        self.app_passwords.iter().map(|each| each.name.as_str()).collect()
    }

    /// Whether `password` is the app password made for the device `name`. The
    /// comparison takes the same time whether or not it is right.
    pub fn app_password_is(&self, name: &str, password: &str) -> bool {
        let wanted = hash_of(password);
        self.app_passwords
            .iter()
            .filter(|each| each.name == name)
            .any(|each| same(&each.hash, &wanted))
    }

    /// The device `password` is the app password of, whatever the user name
    /// typed (a phone asks for one, and a person types anything).
    pub fn app_password_owner(&self, password: &str) -> Option<&str> {
        let wanted = hash_of(password);
        self.app_passwords
            .iter()
            .find(|each| same(&each.hash, &wanted))
            .map(|each| each.name.as_str())
    }
}

#[cfg(test)]
mod tests;
