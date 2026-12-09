//! Credentials live only in the OS keychain, one entry per account.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use keyring_core::Entry;
use serde::{Deserialize, Serialize};
use stillpost_model::AccountId;

use crate::Error;

const SERVICE: &str = "Stillpost";

/// A password or token. Its `Debug` output is redacted so it cannot reach a log by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Credentials {
    Basic {
        username: String,
        password: Secret,
    },
    #[serde(rename = "oauth")]
    OAuth {
        client_id: String,
        token_endpoint: String,
        revocation_endpoint: Option<String>,
        access_token: Secret,
        refresh_token: Option<Secret>,
        /// Seconds since the Unix epoch.
        expires_at: Option<u64>,
    },
}

impl Credentials {
    pub(crate) fn authorization(&self) -> String {
        use base64::Engine as _;
        match self {
            Self::Basic { username, password } => {
                let pair = format!("{username}:{}", password.expose());
                let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
                format!("Basic {encoded}")
            }
            Self::OAuth { access_token, .. } => format!("Bearer {}", access_token.expose()),
        }
    }

    /// True for OAuth credentials that expire within a minute and can be refreshed.
    pub(crate) fn expiring(&self, now: u64) -> bool {
        matches!(
            self,
            Self::OAuth { refresh_token: Some(_), expires_at: Some(at), .. } if *at <= now + 60
        )
    }
}

pub(crate) fn store(account: &AccountId, credentials: &Credentials) -> Result<(), Error> {
    let json = serde_json::to_string(credentials).expect("credentials always serialize");
    Entry::new(SERVICE, &account.0)?.set_password(&json)?;
    Ok(())
}

pub(crate) fn load(account: &AccountId) -> Result<Credentials, Error> {
    let json = match Entry::new(SERVICE, &account.0)?.get_password() {
        Err(keyring_core::Error::NoEntry) => return Err(Error::MissingCredentials),
        other => other?,
    };
    serde_json::from_str(&json).map_err(|_| Error::MissingCredentials)
}

pub(crate) fn delete(account: &AccountId) -> Result<(), Error> {
    match Entry::new(SERVICE, &account.0)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// The keychain entry of the cache's key; account IDs always contain a colon, so no
/// account's entry has this name.
const CACHE_KEY: &str = "cache-key";

/// The key the local cache is encrypted with, created on first use.
pub fn cache_key() -> Result<[u8; 32], Error> {
    let entry = Entry::new(SERVICE, CACHE_KEY)?;
    let stored = match entry.get_password() {
        Err(keyring_core::Error::NoEntry) => None,
        other => Some(other?),
    };
    if let Some(key) = stored
        .and_then(|s| URL_SAFE_NO_PAD.decode(s).ok())
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
    {
        return Ok(key);
    }
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|e| Error::Keychain(format!("no randomness: {e}")))?;
    entry.set_password(&URL_SAFE_NO_PAD.encode(key))?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_in_debug_output() {
        let credentials = Credentials::Basic {
            username: "jane@example.com".to_owned(),
            password: Secret::new("hunter2"),
        };

        let debug = format!("{credentials:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("jane@example.com"));
    }

    #[test]
    fn builds_a_basic_authorization_header() {
        let credentials = Credentials::Basic {
            username: "jane".to_owned(),
            password: Secret::new("pw"),
        };

        assert_eq!(credentials.authorization(), "Basic amFuZTpwdw==");
    }
}
