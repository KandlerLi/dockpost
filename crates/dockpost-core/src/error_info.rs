use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Error;

/// An error as the shell and views get it: a stable code to translate, the values its
/// message names, and the English message for codes a translation does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorInfo {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

impl ErrorInfo {
    pub fn new(code: &str, message: impl Into<String>, values: &[(&str, &str)]) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            values: values
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        }
    }
}

impl Error {
    /// The stable code views translate; changing one breaks their translations.
    pub fn code(&self) -> &'static str {
        match self {
            Error::InvalidServer(_) => "invalid-server",
            Error::InsecureServer(_) => "insecure-server",
            Error::CrossOriginRedirect(_) => "cross-origin-redirect",
            Error::Unauthorized => "unauthorized",
            Error::HttpStatus(_) => "http-status",
            Error::NothingOffered => "nothing-offered",
            Error::UnknownProvider(_) => "unknown-provider",
            Error::UnknownAccount(_) => "unknown-account",
            Error::MissingCredentials => "missing-credentials",
            Error::OAuthUnsupported(_) => "oauth-unsupported",
            Error::OAuth(_) => "oauth",
            Error::Http(_) => "network",
            Error::Keychain(_) => "keychain",
            Error::Cache(_) => "cache",
            Error::Jmap(_) => "unexpected-response",
            Error::Unreachable(_) => "unreachable",
            Error::NotPermitted(_) => "not-permitted",
            Error::Provider(_) => "provider",
            Error::UnknownMethod(_) => "unknown-method",
            Error::InvalidParams(_) => "invalid-params",
            Error::Addon(_) => "addon",
            Error::AddonInUse(_) => "addon-in-use",
            Error::BuiltInAddon(_) => "built-in-addon",
        }
    }

    /// The values the message names, so a translation can name them too. A `detail` comes
    /// from a lower layer and stays English.
    fn values(&self) -> Vec<(&'static str, String)> {
        let value = match self {
            Error::InvalidServer(s) | Error::InsecureServer(s) | Error::OAuthUnsupported(s) => {
                ("server", s.clone())
            }
            Error::CrossOriginRedirect(target) => ("target", target.clone()),
            Error::HttpStatus(status) => ("status", status.to_string()),
            Error::UnknownAccount(account) => ("account", account.clone()),
            Error::UnknownProvider(provider) => ("provider", provider.clone()),
            Error::AddonInUse(addon) | Error::BuiltInAddon(addon) => ("addon", addon.clone()),
            Error::UnknownMethod(method) | Error::InvalidParams(method) => {
                ("method", method.clone())
            }
            Error::Http(e) => ("detail", e.to_string()),
            Error::Cache(e) => ("detail", e.to_string()),
            Error::Jmap(e) => ("detail", e.to_string()),
            Error::OAuth(d)
            | Error::Keychain(d)
            | Error::Unreachable(d)
            | Error::NotPermitted(d)
            | Error::Provider(d)
            | Error::Addon(d) => ("detail", d.clone()),
            Error::Unauthorized | Error::NothingOffered | Error::MissingCredentials => {
                return Vec::new();
            }
        };
        vec![value]
    }
}

impl From<&Error> for ErrorInfo {
    fn from(error: &Error) -> Self {
        Self {
            code: error.code().into(),
            message: error.to_string(),
            values: error
                .values()
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        }
    }
}

impl From<Error> for ErrorInfo {
    fn from(error: Error) -> Self {
        Self::from(&error)
    }
}
