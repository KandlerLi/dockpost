use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::Error;

pub const CORE: &str = "urn:ietf:params:jmap:core";
pub const MAIL: &str = "urn:ietf:params:jmap:mail";

/// The JMAP session resource (RFC 8620, section 2).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub capabilities: HashMap<String, Value>,
    pub accounts: HashMap<String, Account>,
    pub primary_accounts: HashMap<String, String>,
    pub username: String,
    pub api_url: String,
    pub download_url: String,
    pub upload_url: String,
    pub event_source_url: String,
    pub state: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub is_personal: bool,
    pub is_read_only: bool,
    pub account_capabilities: HashMap<String, Value>,
}

impl Session {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.contains_key(capability)
    }

    /// The account the server suggests for mail, if it offers mail at all.
    pub fn primary_mail_account(&self) -> Option<&str> {
        self.primary_accounts.get(MAIL).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = r#"{
        "capabilities": {
            "urn:ietf:params:jmap:core": { "maxSizeUpload": 50000000, "maxCallsInRequest": 32 },
            "urn:ietf:params:jmap:mail": {},
            "urn:example:custom": {}
        },
        "accounts": {
            "A13824": {
                "name": "jane@example.com",
                "isPersonal": true,
                "isReadOnly": false,
                "accountCapabilities": { "urn:ietf:params:jmap:mail": { "maxMailboxDepth": 10 } }
            }
        },
        "primaryAccounts": { "urn:ietf:params:jmap:mail": "A13824" },
        "username": "jane@example.com",
        "apiUrl": "https://jmap.example.com/api/",
        "downloadUrl": "https://jmap.example.com/download/{accountId}/{blobId}/{name}?accept={type}",
        "uploadUrl": "https://jmap.example.com/upload/{accountId}/",
        "eventSourceUrl": "https://jmap.example.com/eventsource/?types={types}&closeafter={closeafter}&ping={ping}",
        "state": "75128aab4b1b",
        "unknownServerExtension": true
    }"#;

    #[test]
    fn parses_a_session() {
        let session = Session::parse(SESSION).unwrap();

        assert_eq!(session.api_url, "https://jmap.example.com/api/");
        assert_eq!(session.primary_mail_account(), Some("A13824"));
        assert!(session.supports(MAIL));
        assert!(!session.supports("urn:ietf:params:jmap:calendars"));
        assert!(session.accounts["A13824"].is_personal);
    }

    #[test]
    fn a_session_without_mail_has_no_primary_mail_account() {
        let json = SESSION.replace(r#""urn:ietf:params:jmap:mail": "A13824""#, "");
        let session = Session::parse(&json).unwrap();

        assert_eq!(session.primary_mail_account(), None);
    }

    #[test]
    fn rejects_a_session_without_an_api_url() {
        let json = SESSION.replace(r#""apiUrl""#, r#""somethingElse""#);

        assert!(matches!(Session::parse(&json), Err(Error::Json(_))));
    }
}
