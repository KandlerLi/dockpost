//! Saving drafts and sending (RFC 8621, sections 4.6 and 7).

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{CallId, EmailAddress, MAIL, Request};

pub const SUBMISSION: &str = "urn:ietf:params:jmap:submission";

/// Who the user can send as.
#[derive(Debug, Clone, Deserialize)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub email: String,
}

/// A text message to create, as a draft or for sending.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    /// Without angle brackets.
    pub message_id: String,
    pub from: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub text: String,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
}

/// The headers a reply takes from the email it answers.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyHeaders {
    pub id: String,
    #[serde(default)]
    pub message_id: Option<Vec<String>>,
    #[serde(default)]
    pub references: Option<Vec<String>>,
}

impl ReplyHeaders {
    /// `In-Reply-To` and `References` for a reply to this email (RFC 5322, section 3.6.4).
    pub fn for_reply(&self) -> (Vec<String>, Vec<String>) {
        let parent = self.message_id.clone().unwrap_or_default();
        let mut references = self.references.clone().unwrap_or_default();
        references.extend(parent.iter().cloned());
        (parent, references)
    }
}

/// An email found by its `Message-ID`, with what tells whether it went out.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub id: String,
    #[serde(default)]
    pub keywords: std::collections::HashMap<String, bool>,
}

impl Sent {
    pub fn is_draft(&self) -> bool {
        self.keywords.get("$draft").copied().unwrap_or(false)
    }
}

fn addresses(list: &[EmailAddress]) -> Value {
    Value::Array(
        list.iter()
            .map(|a| json!({ "name": a.name, "email": a.email }))
            .collect(),
    )
}

impl Draft {
    /// The `Email/set` create object for this message as a draft in `mailbox`.
    pub fn to_email(&self, mailbox: &str) -> Value {
        let mut email = Map::new();
        email.insert("mailboxIds".into(), json!({ mailbox: true }));
        email.insert("keywords".into(), json!({ "$draft": true, "$seen": true }));
        email.insert("messageId".into(), json!([self.message_id]));
        email.insert("from".into(), addresses(&self.from));
        email.insert("to".into(), addresses(&self.to));
        if !self.cc.is_empty() {
            email.insert("cc".into(), addresses(&self.cc));
        }
        if !self.bcc.is_empty() {
            email.insert("bcc".into(), addresses(&self.bcc));
        }
        if !self.in_reply_to.is_empty() {
            email.insert("inReplyTo".into(), json!(self.in_reply_to));
            email.insert("references".into(), json!(self.references));
        }
        email.insert("subject".into(), json!(self.subject));
        email.insert(
            "bodyValues".into(),
            json!({ "body": { "value": self.text } }),
        );
        email.insert(
            "textBody".into(),
            json!([{ "partId": "body", "type": "text/plain" }]),
        );
        Value::Object(email)
    }
}

impl Request {
    pub fn identity_get(&mut self, account_id: &str) -> CallId {
        self.using(SUBMISSION);
        self.call(
            "Identity/get",
            json!({ "accountId": account_id, "ids": null }),
        )
    }

    /// The emails with this `Message-ID`, with the keywords that tell drafts from sent mail.
    pub fn email_find_message_id(
        &mut self,
        account_id: &str,
        message_id: &str,
    ) -> (CallId, CallId) {
        self.using(MAIL);
        let query = self.call(
            "Email/query",
            json!({
                "accountId": account_id,
                "filter": { "header": ["Message-ID", format!("<{message_id}>")] },
            }),
        );
        let get = self.call(
            "Email/get",
            json!({
                "accountId": account_id,
                "#ids": query.reference("Email/query", "/ids"),
                "properties": ["id", "keywords"],
            }),
        );
        (query, get)
    }

    pub fn email_get_reply_headers(&mut self, account_id: &str, id: &str) -> CallId {
        self.using(MAIL);
        self.call(
            "Email/get",
            json!({
                "accountId": account_id,
                "ids": [id],
                "properties": ["id", "messageId", "references"],
            }),
        )
    }

    /// Creates `email` (`"#new"` in later calls) and destroys `destroy`, in one `Email/set`.
    pub fn email_create(
        &mut self,
        account_id: &str,
        email: Option<Value>,
        destroy: &[String],
    ) -> CallId {
        self.using(MAIL);
        let create = email.map(|email| json!({ "new": email }));
        self.call(
            "Email/set",
            json!({ "accountId": account_id, "create": create, "destroy": destroy }),
        )
    }

    pub fn email_submission_query(&mut self, account_id: &str, email_id: &str) -> CallId {
        self.using(SUBMISSION);
        self.call(
            "EmailSubmission/query",
            json!({ "accountId": account_id, "filter": { "emailIds": [email_id] } }),
        )
    }

    /// Submits `email_id` (or `"#new"`), then moves it from `drafts` to `sent` as a sent message.
    pub fn email_submit(
        &mut self,
        account_id: &str,
        identity_id: &str,
        email_id: &str,
        drafts: &str,
        sent: &str,
    ) -> CallId {
        self.using(SUBMISSION);
        let mut moved = Map::new();
        moved.insert(format!("mailboxIds/{drafts}"), Value::Null);
        moved.insert(format!("mailboxIds/{sent}"), json!(true));
        moved.insert("keywords/$draft".into(), Value::Null);
        self.call(
            "EmailSubmission/set",
            json!({
                "accountId": account_id,
                "create": { "send": { "identityId": identity_id, "emailId": email_id } },
                "onSuccessUpdateEmail": { "#send": moved },
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_carries_the_thread_headers() {
        let parent = ReplyHeaders {
            id: "e1".into(),
            message_id: Some(vec!["b@example.com".into()]),
            references: Some(vec!["a@example.com".into()]),
        };
        let (in_reply_to, references) = parent.for_reply();
        let draft = Draft {
            message_id: "c@example.com".into(),
            to: vec![EmailAddress {
                name: None,
                email: "joe@example.com".into(),
            }],
            subject: "Re: Hello".into(),
            text: "Hi".into(),
            in_reply_to,
            references,
            ..Draft::default()
        };

        let email = draft.to_email("drafts-id");

        assert_eq!(email["inReplyTo"], json!(["b@example.com"]));
        assert_eq!(
            email["references"],
            json!(["a@example.com", "b@example.com"])
        );
        assert_eq!(email["messageId"], json!(["c@example.com"]));
        assert_eq!(email["keywords"]["$draft"], true);
        assert_eq!(email["bodyValues"]["body"]["value"], "Hi");
        assert!(email.get("cc").is_none());
    }

    #[test]
    fn a_submission_moves_the_message_to_sent() {
        let mut request = Request::new();
        request.email_submit("A1", "id1", "#new", "drafts", "sent");

        let body: Value = serde_json::from_str(&request.to_json()).unwrap();
        let call = &body["methodCalls"][0][1];
        assert_eq!(call["create"]["send"]["emailId"], "#new");
        assert_eq!(
            call["onSuccessUpdateEmail"]["#send"],
            json!({ "mailboxIds/drafts": null, "mailboxIds/sent": true, "keywords/$draft": null })
        );
        assert!(
            body["using"]
                .as_array()
                .unwrap()
                .contains(&json!(SUBMISSION))
        );
    }
}
