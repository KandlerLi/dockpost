use std::collections::HashMap;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CallId, MAIL, Request};

/// The most bytes of each body part the server sends; longer parts arrive truncated.
const MAX_BODY_VALUE_BYTES: u64 = 4 << 20;

/// The properties [`EmailSummary`] reads, for message lists.
pub const EMAIL_SUMMARY_PROPERTIES: &[&str] = &[
    "id",
    "blobId",
    "threadId",
    "mailboxIds",
    "keywords",
    "from",
    "to",
    "subject",
    "receivedAt",
    "preview",
    "size",
    "hasAttachment",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub role: Option<String>,
    pub sort_order: u32,
    pub total_emails: u64,
    pub unread_emails: u64,
    pub total_threads: u64,
    pub unread_threads: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EmailAddress {
    pub name: Option<String>,
    pub email: String,
}

/// Display-only properties may be missing: some servers omit them for some messages,
/// and one such message must not fail the whole list.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailSummary {
    pub id: String,
    pub blob_id: String,
    pub thread_id: String,
    pub mailbox_ids: HashMap<String, bool>,
    #[serde(default)]
    pub keywords: HashMap<String, bool>,
    pub from: Option<Vec<EmailAddress>>,
    pub to: Option<Vec<EmailAddress>>,
    pub subject: Option<String>,
    pub received_at: Timestamp,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub has_attachment: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub email_ids: Vec<String>,
}

/// A body part from an email's `attachments` property.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailBodyPart {
    pub part_id: Option<String>,
    pub blob_id: Option<String>,
    pub size: u64,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub media_type: String,
    pub disposition: Option<String>,
    pub cid: Option<String>,
}

/// The parts of an email to display, with their decoded text (RFC 8621, section 4.1.4).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailBody {
    pub id: String,
    #[serde(default)]
    pub html_body: Vec<EmailBodyPart>,
    #[serde(default)]
    pub text_body: Vec<EmailBodyPart>,
    #[serde(default)]
    pub body_values: HashMap<String, EmailBodyValue>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailBodyValue {
    pub value: String,
    #[serde(default)]
    pub is_truncated: bool,
}

impl EmailBody {
    /// The HTML to show, if the message has any HTML part.
    pub fn html(&self) -> Option<String> {
        self.joined(&self.html_body, "text/html")
    }

    /// The plain text to show, if the message has any text part.
    pub fn text(&self) -> Option<String> {
        self.joined(&self.text_body, "text/plain")
    }

    fn joined(&self, parts: &[EmailBodyPart], media_type: &str) -> Option<String> {
        let values: Vec<&str> = parts
            .iter()
            .filter(|p| p.media_type.eq_ignore_ascii_case(media_type))
            .filter_map(|p| self.body_values.get(p.part_id.as_deref()?))
            .map(|v| v.value.as_str())
            .collect();
        (!values.is_empty()).then(|| values.join("\n"))
    }
}

/// The result of a `Foo/get` call.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetResponse<T> {
    pub account_id: String,
    pub state: String,
    pub list: Vec<T>,
    pub not_found: Vec<String>,
}

/// The result of a `Foo/changes` call.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesResponse {
    pub account_id: String,
    pub old_state: String,
    pub new_state: String,
    pub has_more_changes: bool,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub destroyed: Vec<String>,
}

/// The result of a `Foo/query` call.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResponse {
    pub account_id: String,
    pub query_state: String,
    pub can_calculate_changes: bool,
    pub position: u64,
    pub ids: Vec<String>,
    pub total: Option<u64>,
}

/// One page of a mailbox's messages, newest first.
#[derive(Debug, Clone, Default)]
pub struct EmailQuery {
    pub in_mailbox: Option<String>,
    pub collapse_threads: bool,
    pub position: u64,
    pub limit: u64,
}

/// Changes to one email; `None` leaves a property as it is.
#[derive(Debug, Clone, Default)]
pub struct EmailUpdate {
    /// Replaces the email's mailboxes, which moves it.
    pub mailboxes: Option<Vec<String>>,
    pub seen: Option<bool>,
    pub flagged: Option<bool>,
}

/// The result of a `Foo/set` call, as far as updates go.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetResponse {
    pub new_state: Option<String>,
    #[serde(default)]
    pub updated: Option<HashMap<String, Value>>,
    #[serde(default)]
    pub not_updated: Option<HashMap<String, SetError>>,
    #[serde(default)]
    pub created: Option<HashMap<String, Value>>,
    #[serde(default)]
    pub not_created: Option<HashMap<String, SetError>>,
    #[serde(default)]
    pub not_destroyed: Option<HashMap<String, SetError>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SetError {
    #[serde(rename = "type")]
    pub kind: String,
    pub description: Option<String>,
}

impl SetResponse {
    /// Why the server refused to update `id`, if it did.
    pub fn refused(&self, id: &str) -> Option<&SetError> {
        self.not_updated.as_ref()?.get(id)
    }

    /// The server's ID for the object created as `key`, or why it refused to create it.
    pub fn created_id(&self, key: &str) -> Result<String, SetError> {
        if let Some(error) = self.not_created.as_ref().and_then(|n| n.get(key)) {
            return Err(error.clone());
        }
        self.created
            .as_ref()
            .and_then(|c| c.get(key)?.get("id")?.as_str().map(str::to_owned))
            .ok_or_else(|| SetError {
                kind: "serverFail".to_owned(),
                description: Some(format!("the server did not report creating {key}")),
            })
    }

    /// Why the server refused to destroy `id`; a missing object counts as destroyed.
    pub fn destroy_refused(&self, id: &str) -> Option<&SetError> {
        self.not_destroyed
            .as_ref()?
            .get(id)
            .filter(|e| e.kind != "notFound")
    }
}

impl Request {
    pub fn mailbox_get(&mut self, account_id: &str) -> CallId {
        self.using(MAIL);
        self.call(
            "Mailbox/get",
            json!({ "accountId": account_id, "ids": null }),
        )
    }

    /// `Mailbox/get` for the IDs another call returns in the same request, such as
    /// `changes.reference("Mailbox/changes", "/created")`.
    pub fn mailbox_get_by_reference(&mut self, account_id: &str, ids: Value) -> CallId {
        self.using(MAIL);
        self.call(
            "Mailbox/get",
            json!({ "accountId": account_id, "#ids": ids }),
        )
    }

    pub fn mailbox_changes(&mut self, account_id: &str, since_state: &str) -> CallId {
        self.using(MAIL);
        self.call(
            "Mailbox/changes",
            json!({ "accountId": account_id, "sinceState": since_state }),
        )
    }

    pub fn email_query(&mut self, account_id: &str, query: &EmailQuery) -> CallId {
        self.using(MAIL);
        let filter = query
            .in_mailbox
            .as_ref()
            .map(|id| json!({ "inMailbox": id }));
        self.call(
            "Email/query",
            json!({
                "accountId": account_id,
                "filter": filter,
                "sort": [{ "property": "receivedAt", "isAscending": false }],
                "collapseThreads": query.collapse_threads,
                "position": query.position,
                "limit": query.limit,
                "calculateTotal": true,
            }),
        )
    }

    /// `Email/get` for the IDs another call returns in the same request: pass
    /// `query.reference("Email/query", "/ids")` or
    /// `changes.reference("Email/changes", "/updated")`.
    pub fn email_get_summaries(&mut self, account_id: &str, ids: Value) -> CallId {
        self.using(MAIL);
        self.call(
            "Email/get",
            json!({
                "accountId": account_id,
                "#ids": ids,
                "properties": EMAIL_SUMMARY_PROPERTIES,
            }),
        )
    }

    pub fn email_changes(&mut self, account_id: &str, since_state: &str) -> CallId {
        self.using(MAIL);
        self.call(
            "Email/changes",
            json!({ "accountId": account_id, "sinceState": since_state }),
        )
    }

    /// The displayable body of one email: its HTML and text parts with decoded values.
    pub fn email_get_body(&mut self, account_id: &str, id: &str) -> CallId {
        self.using(MAIL);
        self.call(
            "Email/get",
            json!({
                "accountId": account_id,
                "ids": [id],
                "properties": ["id", "htmlBody", "textBody", "bodyValues"],
                "fetchHTMLBodyValues": true,
                "fetchTextBodyValues": true,
                "maxBodyValueBytes": MAX_BODY_VALUE_BYTES,
            }),
        )
    }

    /// `Email/set` with one patch (RFC 8620, section 5.3).
    pub fn email_set_update(&mut self, account_id: &str, id: &str, update: &EmailUpdate) -> CallId {
        self.using(MAIL);
        let keyword = |on: bool| if on { json!(true) } else { Value::Null };
        let mut patch = serde_json::Map::new();
        if let Some(mailboxes) = &update.mailboxes {
            let ids: serde_json::Map<_, _> =
                mailboxes.iter().map(|m| (m.clone(), json!(true))).collect();
            patch.insert("mailboxIds".to_owned(), Value::Object(ids));
        }
        if let Some(seen) = update.seen {
            patch.insert("keywords/$seen".to_owned(), keyword(seen));
        }
        if let Some(flagged) = update.flagged {
            patch.insert("keywords/$flagged".to_owned(), keyword(flagged));
        }
        self.call(
            "Email/set",
            json!({ "accountId": account_id, "update": { id: patch } }),
        )
    }

    /// `Thread/get` for the IDs another call returns in the same request, such as
    /// `emails.reference("Email/get", "/list/*/threadId")`.
    pub fn thread_get(&mut self, account_id: &str, ids: Value) -> CallId {
        self.using(MAIL);
        self.call(
            "Thread/get",
            json!({ "accountId": account_id, "#ids": ids }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CORE, Response};

    #[test]
    fn queries_a_mailbox_and_fetches_summaries_in_one_request() {
        let mut request = Request::new();
        let query = request.email_query(
            "A13824",
            &EmailQuery {
                in_mailbox: Some("inbox-id".to_owned()),
                collapse_threads: true,
                position: 0,
                limit: 50,
            },
        );
        request.email_get_summaries("A13824", query.reference("Email/query", "/ids"));

        let body: Value = serde_json::from_str(&request.to_json()).unwrap();
        assert_eq!(body["using"], json!([CORE, MAIL]));
        assert_eq!(
            body["methodCalls"][0][1]["filter"],
            json!({ "inMailbox": "inbox-id" })
        );
        assert_eq!(body["methodCalls"][1][0], "Email/get");
        assert_eq!(
            body["methodCalls"][1][1]["#ids"],
            json!({ "resultOf": "c0", "name": "Email/query", "path": "/ids" })
        );
        assert_eq!(
            body["methodCalls"][1][1]["properties"],
            json!(EMAIL_SUMMARY_PROPERTIES)
        );
    }

    #[test]
    fn joins_the_html_and_text_parts_of_a_body() {
        let body: EmailBody = serde_json::from_value(json!({
            "id": "e1",
            "htmlBody": [
                { "partId": "1", "size": 10, "type": "text/html" },
                { "partId": "2", "blobId": "b2", "size": 99, "type": "image/png" },
                { "partId": "3", "size": 10, "type": "TEXT/HTML" }
            ],
            "textBody": [{ "partId": "4", "size": 5, "type": "text/plain" }],
            "bodyValues": {
                "1": { "value": "<p>Hi</p>", "isTruncated": false },
                "3": { "value": "<p>Bye</p>" },
                "4": { "value": "Hi" }
            }
        }))
        .unwrap();

        assert_eq!(body.html().as_deref(), Some("<p>Hi</p>\n<p>Bye</p>"));
        assert_eq!(body.text().as_deref(), Some("Hi"));
    }

    #[test]
    fn fetches_changed_emails_by_reference() {
        let mut request = Request::new();
        let changes = request.email_changes("A13824", "s1");
        request.email_get_summaries("A13824", changes.reference("Email/changes", "/updated"));

        let body: Value = serde_json::from_str(&request.to_json()).unwrap();
        assert_eq!(
            body["methodCalls"][1][1]["#ids"],
            json!({ "resultOf": "c0", "name": "Email/changes", "path": "/updated" })
        );
    }

    #[test]
    fn reads_mailboxes_query_results_and_summaries() {
        let mut request = Request::new();
        let mailboxes = request.mailbox_get("A13824");
        let query = request.email_query("A13824", &EmailQuery::default());
        let emails = request.email_get_summaries("A13824", query.reference("Email/query", "/ids"));

        let response = Response::parse(
            r#"{
                "methodResponses": [
                    ["Mailbox/get", {
                        "accountId": "A13824", "state": "m1", "notFound": [],
                        "list": [{
                            "id": "inbox-id", "name": "Inbox", "parentId": null, "role": "inbox",
                            "sortOrder": 1, "totalEmails": 2, "unreadEmails": 1,
                            "totalThreads": 2, "unreadThreads": 1,
                            "myRights": {}, "isSubscribed": true
                        }]
                    }, "c0"],
                    ["Email/query", {
                        "accountId": "A13824", "queryState": "q1", "canCalculateChanges": true,
                        "position": 0, "ids": ["e1"], "total": 1
                    }, "c1"],
                    ["Email/get", {
                        "accountId": "A13824", "state": "e-state", "notFound": [],
                        "list": [{
                            "id": "e1", "blobId": "b1", "threadId": "t1",
                            "mailboxIds": { "inbox-id": true }, "keywords": {},
                            "from": [{ "name": "Joe Bloggs", "email": "joe@example.com" }],
                            "to": [{ "name": null, "email": "jane@example.com" }],
                            "subject": "Lunch?", "receivedAt": "2026-12-08T09:30:00Z",
                            "preview": "Shall we meet at noon?", "size": 1840, "hasAttachment": false
                        }]
                    }, "c2"]
                ],
                "sessionState": "75128aab4b1b"
            }"#,
        )
        .unwrap();

        let mailboxes: GetResponse<Mailbox> = response.get(&mailboxes).unwrap();
        assert_eq!(mailboxes.list[0].role.as_deref(), Some("inbox"));
        assert_eq!(mailboxes.list[0].unread_emails, 1);

        let query: QueryResponse = response.get(&query).unwrap();
        assert_eq!((query.ids, query.total), (vec!["e1".to_owned()], Some(1)));

        let emails: GetResponse<EmailSummary> = response.get(&emails).unwrap();
        let email = &emails.list[0];
        assert!(email.keywords.is_empty());
        assert_eq!(email.received_at.to_string(), "2026-12-08T09:30:00Z");
        assert_eq!(email.from.as_ref().unwrap()[0].email, "joe@example.com");
        assert_eq!(email.to.as_ref().unwrap()[0].name, None);
    }

    #[test]
    fn tolerates_summaries_without_display_properties() {
        let summary: EmailSummary = serde_json::from_value(json!({
            "id": "e1", "blobId": "b1", "threadId": "t1",
            "mailboxIds": { "inbox-id": true }, "receivedAt": "2026-12-01T09:00:00Z"
        }))
        .unwrap();

        assert_eq!(summary.preview, "");
        assert_eq!(summary.subject, None);
        assert!(summary.keywords.is_empty());
    }

    #[test]
    fn reads_changes() {
        let mut request = Request::new();
        let changes = request.mailbox_changes("A13824", "m1");
        let response = Response::parse(
            r#"{
                "methodResponses": [
                    ["Mailbox/changes", {
                        "accountId": "A13824", "oldState": "m1", "newState": "m2",
                        "hasMoreChanges": false, "created": ["new-id"], "updated": [],
                        "destroyed": ["old-id"], "updatedProperties": null
                    }, "c0"]
                ],
                "sessionState": "75128aab4b1b"
            }"#,
        )
        .unwrap();

        let changes: ChangesResponse = response.get(&changes).unwrap();
        assert_eq!(changes.new_state, "m2");
        assert_eq!(changes.created, ["new-id"]);
        assert_eq!(changes.destroyed, ["old-id"]);
    }

    #[test]
    fn an_update_patches_only_what_it_names() {
        let mut request = Request::new();
        request.email_set_update(
            "A1",
            "e1",
            &EmailUpdate {
                mailboxes: Some(vec!["archive".to_owned()]),
                seen: Some(false),
                flagged: None,
            },
        );

        let body: Value = serde_json::from_str(&request.to_json()).unwrap();
        assert_eq!(
            body["methodCalls"][0][1],
            json!({ "accountId": "A1", "update": { "e1": {
                "mailboxIds": { "archive": true }, "keywords/$seen": null
            } } })
        );
    }

    #[test]
    fn names_the_reason_an_update_was_refused() {
        let response: SetResponse = serde_json::from_value(json!({
            "accountId": "A1", "oldState": "1", "newState": "1", "updated": null,
            "notUpdated": { "e1": { "type": "notFound", "description": null } }
        }))
        .unwrap();

        assert_eq!(response.refused("e1").unwrap().kind, "notFound");
        assert!(response.refused("e2").is_none());
    }
}
