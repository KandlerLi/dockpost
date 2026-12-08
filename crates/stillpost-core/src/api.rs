//! The core functions add-on views may call through the SDK. Every call is
//! checked against the permissions in the calling add-on's manifest.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use stillpost_addon::{Manifest, Permission};
use stillpost_model::{AccountId, Address, Email, Mailbox};

use crate::http::Transport;
use crate::{Core, Error};

/// The most emails one `mail.emails` call returns.
const MAX_PAGE: u64 = 500;

impl<T: Transport> Core<T> {
    /// Runs `method` for the add-on `manifest` describes, if its permissions allow it.
    pub fn addon_call(
        &self,
        manifest: &Manifest,
        method: &str,
        params: Value,
    ) -> Result<Value, Error> {
        let needed =
            required_permission(method).ok_or_else(|| Error::UnknownMethod(method.to_owned()))?;
        if !manifest.permissions.contains(&needed) {
            return Err(Error::NotPermitted(format!(
                "{} needs the {} permission to call {method}",
                manifest.id.as_str(),
                needed.as_str()
            )));
        }
        match method {
            "mail.accounts" => to_json(self.accounts()?.into_iter().map(|a| AccountView {
                id: a.id.0,
                name: a.name,
                server: a.server,
            })),
            "mail.mailboxes" => {
                let params: AccountParams = parse(method, params)?;
                let id = self.account(&AccountId(params.account))?.id;
                to_json(
                    self.cache()
                        .mailboxes(&id)?
                        .into_iter()
                        .map(MailboxView::from),
                )
            }
            "mail.emails" => {
                let params: EmailsParams = parse(method, params)?;
                let id = self.account(&AccountId(params.account))?.id;
                let emails = self.cache().emails_in_mailbox(
                    &id,
                    &params.mailbox,
                    params.offset,
                    params.limit.min(MAX_PAGE),
                )?;
                to_json(emails.into_iter().map(EmailView::from))
            }
            _ => Err(Error::UnknownMethod(method.to_owned())),
        }
    }
}

fn required_permission(method: &str) -> Option<Permission> {
    match method {
        "mail.accounts" | "mail.mailboxes" | "mail.emails" => Some(Permission::MailRead),
        _ => None,
    }
}

fn parse<P: for<'de> Deserialize<'de>>(method: &str, params: Value) -> Result<P, Error> {
    serde_json::from_value(params).map_err(|e| Error::InvalidParams(format!("{method}: {e}")))
}

fn to_json<V: Serialize>(views: impl Iterator<Item = V>) -> Result<Value, Error> {
    Ok(serde_json::to_value(views.collect::<Vec<_>>()).expect("views always serialize"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountParams {
    account: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmailsParams {
    account: String,
    mailbox: String,
    #[serde(default)]
    offset: u64,
    #[serde(default = "default_page")]
    limit: u64,
}

fn default_page() -> u64 {
    50
}

#[derive(Serialize)]
struct AccountView {
    id: String,
    name: String,
    server: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MailboxView {
    id: String,
    name: String,
    parent: Option<String>,
    role: Option<String>,
    sort_order: u32,
    total: u64,
    unread: u64,
}

impl From<Mailbox> for MailboxView {
    fn from(m: Mailbox) -> Self {
        Self {
            id: m.remote_id,
            name: m.name,
            parent: m.parent,
            role: m.role.map(|r| format!("{r:?}").to_lowercase()),
            sort_order: m.sort_order,
            total: m.total,
            unread: m.unread,
        }
    }
}

#[derive(Serialize)]
struct AddressView {
    name: Option<String>,
    email: String,
}

impl From<Address> for AddressView {
    fn from(a: Address) -> Self {
        Self {
            name: a.name,
            email: a.email,
        }
    }
}

#[derive(Serialize)]
struct FlagsView {
    seen: bool,
    flagged: bool,
    answered: bool,
    draft: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmailView {
    id: String,
    thread: String,
    mailboxes: Vec<String>,
    flags: FlagsView,
    from: Vec<AddressView>,
    to: Vec<AddressView>,
    subject: String,
    /// RFC 3339.
    received_at: String,
    preview: String,
    size: u64,
    has_attachment: bool,
}

impl From<Email> for EmailView {
    fn from(e: Email) -> Self {
        Self {
            id: e.remote_id,
            thread: e.thread,
            mailboxes: e.mailboxes,
            flags: FlagsView {
                seen: e.flags.seen,
                flagged: e.flags.flagged,
                answered: e.flags.answered,
                draft: e.flags.draft,
            },
            from: e.from.into_iter().map(AddressView::from).collect(),
            to: e.to.into_iter().map(AddressView::from).collect(),
            subject: e.subject,
            received_at: e.received_at.to_string(),
            preview: e.preview,
            size: e.size,
            has_attachment: e.has_attachment,
        }
    }
}
