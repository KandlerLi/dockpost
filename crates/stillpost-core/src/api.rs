//! The core functions add-on views may call through the SDK. Every call is
//! checked against the permissions in the calling add-on's manifest.

use std::sync::PoisonError;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use stillpost_addon::{Manifest, Permission};
use stillpost_model::{AccountId, Address, Email, Mailbox};

use crate::addons::EmailUpdate;
use crate::http::Transport;
use crate::outbox::Message;
use crate::render::{self, Rendered};
use crate::{Core, Error, oauth};

/// The most emails one `mail.emails` call returns.
const MAX_PAGE: u64 = 500;
/// How many rendered messages stay servable; older URLs stop working.
const MAX_RENDERED: usize = 32;
/// What one add-on may keep in its storage.
const MAX_KEYS: u64 = 1000;
const MAX_STORED_BYTES: u64 = 1 << 20;
const MAX_KEY_LENGTH: usize = 200;

impl<T: Transport> Core<T> {
    /// Runs `method` for the add-on `manifest` describes, if its permissions allow it.
    pub async fn addon_call(
        &self,
        manifest: &Manifest,
        method: &str,
        params: Value,
    ) -> Result<Value, Error> {
        let needed = required_permission(method)?;
        if let Some(needed) = needed.filter(|p| !manifest.permissions.contains(p)) {
            return Err(Error::NotPermitted(format!(
                "{} needs the {} permission to call {method}",
                manifest.id.as_str(),
                needed.as_str()
            )));
        }
        match method {
            "mail.accounts" => to_json(
                self.accounts()?
                    .into_iter()
                    .filter(|a| a.uses("mail.store"))
                    .map(|a| AccountView {
                        id: a.id.0,
                        name: a.name,
                        server: a.server,
                    }),
            ),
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
            "mail.message" => {
                let params: EmailParams = parse(method, params)?;
                let message = self
                    .message(&AccountId(params.account), &params.email)
                    .await?;
                Ok(message.map_or(Value::Null, |(token, page)| {
                    serde_json::json!({
                        "url": format!("{}/{token}", render::message_origin()),
                        "remoteBlocked": page.remote_blocked,
                        "remoteAllowed": page.remote_allowed,
                    })
                }))
            }
            "mail.update" => {
                let params: UpdateParams = parse(method, params)?;
                let update = EmailUpdate {
                    mailboxes: params.mailboxes,
                    seen: params.seen,
                    flagged: params.flagged,
                };
                self.queue_update(&AccountId(params.account), &params.email, update)
                    .await?;
                Ok(Value::Null)
            }
            "mail.drafts" => {
                let params: AccountParams = parse(method, params)?;
                let drafts = self.cache().drafts(&AccountId(params.account))?;
                to_json(drafts.into_iter().map(|d| {
                    serde_json::json!({
                        "id": d.id,
                        "message": serde_json::from_str::<Value>(&d.message).unwrap_or(Value::Null),
                        "saved": d.saved,
                        "remoteId": d.remote_id,
                    })
                }))
            }
            "mail.saveDraft" => {
                let params: DraftParams = parse(method, params)?;
                let id = self
                    .save_draft(&AccountId(params.account), params.draft, params.message)
                    .await?;
                Ok(serde_json::json!({ "id": id }))
            }
            "mail.discardDraft" => {
                let params: DraftRef = parse(method, params)?;
                self.discard_draft(&AccountId(params.account), &params.draft)
                    .await?;
                Ok(Value::Null)
            }
            "mail.send" => {
                let params: DraftRef = parse(method, params)?;
                let queued = self
                    .send_draft(&AccountId(params.account), &params.draft)
                    .await?;
                Ok(serde_json::json!({ "queued": queued }))
            }
            "mail.outbox" => {
                let params: AccountParams = parse(method, params)?;
                to_json(self.outbox(&AccountId(params.account))?.into_iter())
            }
            "mail.retrySend" | "mail.editSend" => {
                let params: OutboxRef = parse(method, params)?;
                let edit = method == "mail.editSend";
                self.resolve(&AccountId(params.account), params.id, edit)
                    .await?;
                Ok(Value::Null)
            }
            "storage.get" => {
                let params: KeyParams = parse(method, params)?;
                let value = self
                    .cache()
                    .addon_value(manifest.id.as_str(), &params.key)?;
                Ok(value
                    .map(|v| serde_json::from_str(&v).expect("stored values are JSON"))
                    .unwrap_or(Value::Null))
            }
            "storage.set" => {
                let params: SetParams = parse(method, params)?;
                self.store(manifest.id.as_str(), &params.key, &params.value)?;
                Ok(Value::Null)
            }
            "mail.allowRemoteContent" => {
                let params: EmailParams = parse(method, params)?;
                let id = AccountId(params.account);
                let sender = self.sender(&id, &params.email)?.ok_or_else(|| {
                    Error::InvalidParams(format!("{method}: the email has no known sender"))
                })?;
                self.cache().allow_remote_content(&id, &sender)?;
                Ok(Value::Null)
            }
            calendar if calendar.starts_with("calendar.") => {
                self.calendar_call(method, params).await
            }
            tasks if tasks.starts_with("tasks.") => self.tasks_call(method, params).await,
            _ => Err(Error::UnknownMethod(method.to_owned())),
        }
    }

    /// The rendered message a `mail.message` URL names, for the app to serve.
    pub fn rendered(&self, token: &str) -> Option<Rendered> {
        let pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        pages
            .iter()
            .find(|(t, _)| t == token)
            .map(|(_, page)| page.clone())
    }

    async fn message(
        &self,
        id: &AccountId,
        email: &str,
    ) -> Result<Option<(String, Rendered)>, Error> {
        let account = self.account(id)?;
        let remote_allowed = match self.sender(id, email)? {
            Some(sender) => self.cache().remote_content_allowed(id, &sender)?,
            None => false,
        };
        let mut provider = self
            .provider(&account.provider)?
            .start(self.http.clone(), &account)
            .await?;
        let Some(body) = provider.body(email).await? else {
            return Ok(None);
        };
        let page = render::message(body.html.as_deref(), body.text.as_deref(), remote_allowed);
        let token = oauth::random_token()?;
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        if pages.len() == MAX_RENDERED {
            pages.pop_front();
        }
        pages.push_back((token.clone(), page.clone()));
        Ok(Some((token, page)))
    }

    /// Keeps `value` under the add-on's `key`; `null` removes it.
    fn store(&self, addon: &str, key: &str, value: &Value) -> Result<(), Error> {
        let invalid = |reason: String| Err(Error::InvalidParams(format!("storage.set: {reason}")));
        if key.is_empty() || key.len() > MAX_KEY_LENGTH {
            return invalid(format!("a key has 1 to {MAX_KEY_LENGTH} bytes"));
        }
        let cache = self.cache();
        if value.is_null() {
            return Ok(cache.set_addon_value(addon, key, None)?);
        }
        let json = value.to_string();
        let old = cache.addon_value(addon, key)?;
        let (keys, bytes) = cache.addon_usage(addon)?;
        let keys = keys + u64::from(old.is_none());
        let bytes = bytes - old.map_or(0, |v| v.len() as u64) + json.len() as u64;
        if keys > MAX_KEYS || bytes > MAX_STORED_BYTES {
            return invalid(format!(
                "an add-on stores at most {MAX_KEYS} keys and {} KiB",
                MAX_STORED_BYTES >> 10
            ));
        }
        Ok(cache.set_addon_value(addon, key, Some(&json))?)
    }

    fn sender(&self, id: &AccountId, email: &str) -> Result<Option<String>, Error> {
        let email = self.cache().email(id, email)?;
        Ok(email
            .and_then(|e| e.from.into_iter().next())
            .map(|a| a.email))
    }
}

/// The permission `method` needs: none for an add-on's own storage.
fn required_permission(method: &str) -> Result<Option<Permission>, Error> {
    Ok(match method {
        "mail.accounts" | "mail.mailboxes" | "mail.emails" | "mail.message" | "mail.drafts"
        | "mail.outbox" => Some(Permission::MailRead),
        "mail.update"
        | "mail.allowRemoteContent"
        | "mail.saveDraft"
        | "mail.discardDraft"
        | "mail.editSend" => Some(Permission::MailWrite),
        "mail.send" | "mail.retrySend" => Some(Permission::MailSend),
        "calendar.calendars" | "calendar.events" => Some(Permission::CalendarRead),
        "calendar.create" | "calendar.update" | "calendar.remove" => {
            Some(Permission::CalendarWrite)
        }
        "tasks.lists" | "tasks.tasks" => Some(Permission::TasksRead),
        "tasks.create" | "tasks.update" | "tasks.remove" => Some(Permission::TasksWrite),
        "storage.get" | "storage.set" => None,
        _ => return Err(Error::UnknownMethod(method.to_owned())),
    })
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
struct EmailParams {
    account: String,
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftParams {
    account: String,
    #[serde(default)]
    draft: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftRef {
    account: String,
    draft: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutboxRef {
    account: String,
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyParams {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    key: String,
    value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateParams {
    account: String,
    email: String,
    mailboxes: Option<Vec<String>>,
    seen: Option<bool>,
    flagged: Option<bool>,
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
