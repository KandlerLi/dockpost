//! Mapping from JMAP objects to the provider-neutral model.

use stillpost_model::{self as model, AccountId};

use crate::{EmailAddress, EmailBodyPart, EmailSummary, Mailbox, Session, Thread};

/// The JMAP capabilities an account can have, by the contract each stands for.
const CONTRACTS: &[(&str, &str)] = &[
    ("urn:ietf:params:jmap:mail", "mail.store"),
    ("urn:ietf:params:jmap:calendars", "calendar.store"),
    ("urn:ietf:params:jmap:contacts", "contacts.store"),
];

impl Session {
    /// The server's primary mail account, under the core's own ID for it and served by
    /// the add-on `provider`. `server` is the URL this session was fetched from.
    pub fn mail_account(
        &self,
        id: AccountId,
        provider: &str,
        server: &str,
    ) -> Option<model::Account> {
        let remote_id = self.primary_mail_account()?;
        let account = self.accounts.get(remote_id)?;
        let contracts = CONTRACTS
            .iter()
            .filter(|(capability, _)| account.account_capabilities.contains_key(*capability))
            .map(|(_, contract)| model::Contract {
                name: (*contract).to_owned(),
                enabled: true,
            })
            .collect();
        Some(model::Account {
            id,
            provider: provider.to_owned(),
            remote_id: remote_id.to_owned(),
            name: account.name.clone(),
            server: server.to_owned(),
            contracts,
        })
    }
}

impl Mailbox {
    pub fn into_model(self, account: &AccountId) -> model::Mailbox {
        model::Mailbox {
            account: account.clone(),
            remote_id: self.id,
            name: self.name,
            parent: self.parent_id,
            role: self.role.as_deref().and_then(role),
            sort_order: self.sort_order,
            total: self.total_emails,
            unread: self.unread_emails,
        }
    }
}

/// Roles from the IANA "JMAP Mailbox Roles" registry; the others have no model equivalent.
fn role(role: &str) -> Option<model::Role> {
    match role {
        "inbox" => Some(model::Role::Inbox),
        "archive" => Some(model::Role::Archive),
        "drafts" => Some(model::Role::Drafts),
        "sent" => Some(model::Role::Sent),
        "junk" => Some(model::Role::Junk),
        "trash" => Some(model::Role::Trash),
        _ => None,
    }
}

impl Thread {
    pub fn into_model(self, account: &AccountId) -> model::Thread {
        model::Thread {
            account: account.clone(),
            remote_id: self.id,
            emails: self.email_ids,
        }
    }
}

impl EmailSummary {
    pub fn into_model(self, account: &AccountId) -> model::Email {
        let mut mailboxes: Vec<String> = self
            .mailbox_ids
            .into_iter()
            .filter_map(|(id, member)| member.then_some(id))
            .collect();
        mailboxes.sort();
        let keyword = |name: &str| self.keywords.get(name) == Some(&true);

        model::Email {
            account: account.clone(),
            remote_id: self.id,
            thread: self.thread_id,
            mailboxes,
            flags: model::Flags {
                seen: keyword("$seen"),
                flagged: keyword("$flagged"),
                answered: keyword("$answered"),
                draft: keyword("$draft"),
            },
            from: addresses(self.from),
            to: addresses(self.to),
            subject: self.subject.unwrap_or_default(),
            received_at: self.received_at,
            preview: self.preview,
            size: self.size,
            has_attachment: self.has_attachment,
        }
    }
}

fn addresses(list: Option<Vec<EmailAddress>>) -> Vec<model::Address> {
    list.unwrap_or_default()
        .into_iter()
        .map(|a| model::Address {
            name: a.name,
            email: a.email,
        })
        .collect()
}

impl EmailBodyPart {
    /// `None` for a multipart container, which has no content of its own to download.
    pub fn into_model(self) -> Option<model::Attachment> {
        let inline = self.cid.is_some() && self.disposition.as_deref() != Some("attachment");
        Some(model::Attachment {
            remote_id: self.blob_id?,
            name: self.name,
            media_type: self.media_type,
            size: self.size,
            inline,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;

    fn account() -> AccountId {
        AccountId("local-1".to_owned())
    }

    #[test]
    fn maps_the_primary_mail_account() {
        let session = Session::parse(
            &json!({
                "capabilities": {},
                "accounts": {
                    "A13824": {
                        "name": "jane@example.com", "isPersonal": true,
                        "isReadOnly": false, "accountCapabilities": {
                            "urn:ietf:params:jmap:mail": {},
                            "urn:ietf:params:jmap:contacts": {},
                            "urn:example:custom": {}
                        }
                    }
                },
                "primaryAccounts": { "urn:ietf:params:jmap:mail": "A13824" },
                "username": "jane@example.com",
                "apiUrl": "https://jmap.example.com/api/",
                "downloadUrl": "", "uploadUrl": "", "eventSourceUrl": "", "state": "s"
            })
            .to_string(),
        )
        .unwrap();

        let account = session
            .mail_account(
                account(),
                "stillpost.jmap",
                "https://jmap.example.com/jmap/session",
            )
            .unwrap();
        assert_eq!(account.provider, "stillpost.jmap");
        assert!(account.uses("mail.store") && account.uses("contacts.store"));
        assert_eq!(account.contracts.len(), 2);
        assert_eq!(account.remote_id, "A13824");
        assert_eq!(account.name, "jane@example.com");
        assert_eq!(account.server, "https://jmap.example.com/jmap/session");
    }

    #[test]
    fn maps_a_mailbox_and_ignores_roles_the_model_lacks() {
        let mailbox = |role: Option<&str>| Mailbox {
            id: "m1".to_owned(),
            name: "Inbox".to_owned(),
            parent_id: None,
            role: role.map(str::to_owned),
            sort_order: 1,
            total_emails: 10,
            unread_emails: 3,
            total_threads: 8,
            unread_threads: 2,
        };

        let inbox = mailbox(Some("inbox")).into_model(&account());
        assert_eq!(inbox.role, Some(model::Role::Inbox));
        assert_eq!((inbox.total, inbox.unread), (10, 3));
        assert_eq!(inbox.account, account());
        assert_eq!(
            mailbox(Some("subscribed")).into_model(&account()).role,
            None
        );
    }

    #[test]
    fn maps_an_email_summary() {
        let summary = EmailSummary {
            id: "e1".to_owned(),
            blob_id: "b1".to_owned(),
            thread_id: "t1".to_owned(),
            mailbox_ids: HashMap::from([
                ("m2".to_owned(), true),
                ("m1".to_owned(), true),
                ("m3".to_owned(), false),
            ]),
            keywords: HashMap::from([("$seen".to_owned(), true), ("$flagged".to_owned(), true)]),
            from: Some(vec![EmailAddress {
                name: Some("Joe Bloggs".to_owned()),
                email: "joe@example.com".to_owned(),
            }]),
            to: None,
            subject: None,
            received_at: "2026-12-08T09:30:00Z".parse().unwrap(),
            preview: "Shall we meet at noon?".to_owned(),
            size: 1840,
            has_attachment: false,
        };

        let email = summary.into_model(&account());
        assert_eq!(email.remote_id, "e1");
        assert_eq!(email.thread, "t1");
        assert_eq!(email.mailboxes, ["m1", "m2"]);
        assert!(email.flags.seen && email.flags.flagged);
        assert!(!email.flags.answered && !email.flags.draft);
        assert_eq!(email.from[0].email, "joe@example.com");
        assert!(email.to.is_empty());
        assert_eq!(email.subject, "");
    }

    #[test]
    fn maps_a_thread() {
        let thread = Thread {
            id: "t1".to_owned(),
            email_ids: vec!["e1".to_owned(), "e2".to_owned()],
        };

        assert_eq!(thread.into_model(&account()).emails, ["e1", "e2"]);
    }

    #[test]
    fn maps_attachments_and_skips_containers() {
        let part = |blob: Option<&str>, disposition: &str, cid: Option<&str>| EmailBodyPart {
            part_id: Some("2".to_owned()),
            blob_id: blob.map(str::to_owned),
            size: 2048,
            name: Some("logo.png".to_owned()),
            media_type: "image/png".to_owned(),
            disposition: Some(disposition.to_owned()),
            cid: cid.map(str::to_owned),
        };

        let file = part(Some("b2"), "attachment", Some("logo@example.com"))
            .into_model()
            .unwrap();
        assert_eq!(file.remote_id, "b2");
        assert!(!file.inline);
        assert!(
            part(Some("b3"), "inline", Some("logo@example.com"))
                .into_model()
                .unwrap()
                .inline
        );
        assert_eq!(part(None, "inline", None).into_model(), None);
    }
}
