//! Changes, drafts and messages wait in the cache until the server has them, so
//! nothing the user did is lost while offline. [`Core::flush`] replays them in order;
//! a retry after a lost answer never sends a message twice, because the provider
//! sends idempotently by `Message-ID`.

use serde::{Deserialize, Serialize};
use stillpost_cache::{Draft, Queued};
use stillpost_model::AccountId;

use crate::addons::{EmailUpdate, Outgoing, store};
use crate::http::Transport;
use crate::{Core, Error, ErrorInfo, oauth};

const UPDATE: &str = "update";
const SEND: &str = "send";
const REMOVE: &str = "remove";

/// A message as views write it, and as drafts and the outbox keep it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Message {
    #[serde(default)]
    pub to: Vec<Recipient>,
    #[serde(default)]
    pub cc: Vec<Recipient>,
    #[serde(default)]
    pub bcc: Vec<Recipient>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// The email this one answers.
    #[serde(default)]
    pub reply_to_email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    #[serde(default)]
    pub name: Option<String>,
    pub email: String,
}

/// A queued flag or mailbox change, with what it replaced so a refusal can restore it.
#[derive(Serialize, Deserialize)]
struct Change {
    email: String,
    mailboxes: Option<Vec<String>>,
    seen: Option<bool>,
    flagged: Option<bool>,
    before: Option<Before>,
}

#[derive(Serialize, Deserialize)]
struct Before {
    mailboxes: Vec<String>,
    seen: bool,
    flagged: bool,
}

#[derive(Serialize, Deserialize)]
struct Sending {
    message_id: String,
    message: Message,
    /// The server copy of the draft it was written as.
    draft: Option<String>,
}

/// One entry of the outbox, as views see it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: i64,
    pub subject: String,
    pub to: Vec<Recipient>,
    pub attempts: u32,
    pub error: Option<ErrorInfo>,
    pub failed: bool,
}

impl Error {
    /// Whether the same call may succeed later: the server or the network failed,
    /// not the request.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            Error::Unreachable(_)
                | Error::Http(_)
                | Error::Unauthorized
                | Error::MissingCredentials
                | Error::Addon(_)
        )
    }
}

impl<T: Transport> Core<T> {
    /// Queues a change to an email and shows it in the cache at once. The returned
    /// error is the server's refusal, if it answered right away.
    pub(crate) async fn queue_update(
        &self,
        id: &AccountId,
        email: &str,
        update: EmailUpdate,
    ) -> Result<(), Error> {
        {
            let mut cache = self.cache();
            let before = cache.email(id, email)?.map(|mut cached| {
                let before = Before {
                    mailboxes: cached.mailboxes.clone(),
                    seen: cached.flags.seen,
                    flagged: cached.flags.flagged,
                };
                if let Some(mailboxes) = &update.mailboxes {
                    cached.mailboxes = mailboxes.clone();
                }
                cached.flags.seen = update.seen.unwrap_or(cached.flags.seen);
                cached.flags.flagged = update.flagged.unwrap_or(cached.flags.flagged);
                (before, cached)
            });
            let before = match before {
                Some((before, cached)) => {
                    let from = (before.mailboxes.as_slice(), before.seen);
                    for (mailbox, total, unread) in
                        count_changes(from, (&cached.mailboxes, cached.flags.seen))
                    {
                        cache.adjust_counts(id, &mailbox, total, unread)?;
                    }
                    cache.upsert_emails(&[cached])?;
                    Some(before)
                }
                None => None,
            };
            let change = Change {
                email: email.to_owned(),
                mailboxes: update.mailboxes,
                seen: update.seen,
                flagged: update.flagged,
                before,
            };
            cache.enqueue(id, UPDATE, &to_json(&change))?;
        }
        self.flush_now(id).await
    }

    /// Keeps a draft locally, then tries to save it to the server. Returns its ID.
    pub(crate) async fn save_draft(
        &self,
        id: &AccountId,
        draft: Option<String>,
        message: Message,
    ) -> Result<String, Error> {
        self.account(id)?;
        let draft = {
            let cache = self.cache();
            let existing =
                match &draft {
                    Some(draft) => Some(cache.draft(id, draft)?.ok_or_else(|| {
                        Error::InvalidParams(format!("there is no draft {draft}"))
                    })?),
                    None => None,
                };
            let updated_at_ms = now_ms().max(existing.as_ref().map_or(0, |d| d.updated_at_ms + 1));
            let draft = Draft {
                id: match existing.as_ref() {
                    Some(d) => d.id.clone(),
                    None => oauth::random_token()?,
                },
                account: id.clone(),
                message: to_json(&message),
                remote_id: existing.and_then(|d| d.remote_id),
                saved: false,
                updated_at_ms,
            };
            cache.put_draft(&draft)?;
            draft.id
        };
        self.flush_now(id).await.map(|()| draft)
    }

    /// Drops a draft here and, once the server is reachable, there.
    pub(crate) async fn discard_draft(&self, id: &AccountId, draft: &str) -> Result<(), Error> {
        {
            let cache = self.cache();
            if let Some(remote) = cache.draft(id, draft)?.and_then(|d| d.remote_id) {
                cache.enqueue(id, REMOVE, &to_json(&remote))?;
            }
            cache.remove_draft(id, draft)?;
        }
        self.flush_now(id).await
    }

    /// Moves a draft into the outbox and tries to send it. Returns whether it is still
    /// waiting there, such as while offline.
    pub(crate) async fn send_draft(&self, id: &AccountId, draft: &str) -> Result<bool, Error> {
        let account = self.account(id)?;
        let entry = {
            let cache = self.cache();
            let stored = cache
                .draft(id, draft)?
                .ok_or_else(|| Error::InvalidParams(format!("there is no draft {draft}")))?;
            let message: Message = from_json(&stored.message);
            if message.to.is_empty() && message.cc.is_empty() && message.bcc.is_empty() {
                return Err(Error::InvalidParams(
                    "mail.send: the message has no recipient".into(),
                ));
            }
            let domain = account
                .name
                .rsplit_once('@')
                .map_or("stillpost.invalid", |(_, d)| d);
            let sending = Sending {
                message_id: format!("{}@{domain}", oauth::random_token()?),
                message,
                draft: stored.remote_id,
            };
            let entry = cache.enqueue(id, SEND, &to_json(&sending))?;
            cache.remove_draft(id, draft)?;
            entry
        };
        self.flush_now(id).await?;
        Ok(self.cache().outbox(id)?.iter().any(|q| q.id == entry))
    }

    /// The messages waiting to be sent, failed ones included.
    pub(crate) fn outbox(&self, id: &AccountId) -> Result<Vec<QueuedMessage>, Error> {
        let queued = self.cache().outbox(id)?;
        Ok(queued
            .into_iter()
            .filter(|q| q.kind == SEND)
            .map(|q| {
                let sending: Sending = from_json(&q.payload);
                QueuedMessage {
                    id: q.id,
                    subject: sending.message.subject,
                    to: sending.message.to,
                    attempts: q.attempts,
                    // Entries from before error codes hold only the message.
                    error: q.error.map(|e| {
                        serde_json::from_str(&e).unwrap_or(ErrorInfo::new("unknown", e, &[]))
                    }),
                    failed: q.failed,
                }
            })
            .collect())
    }

    /// Tries a refused message again, or turns it back into a draft to edit.
    pub(crate) async fn resolve(
        &self,
        id: &AccountId,
        entry: i64,
        edit: bool,
    ) -> Result<(), Error> {
        {
            let cache = self.cache();
            let queued = cache
                .outbox(id)?
                .into_iter()
                .find(|q| q.id == entry && q.kind == SEND)
                .ok_or_else(|| {
                    Error::InvalidParams(format!("there is no outgoing message {entry}"))
                })?;
            if !edit {
                cache.retry(entry)?;
            } else {
                let sending: Sending = from_json(&queued.payload);
                cache.put_draft(&Draft {
                    id: oauth::random_token()?,
                    account: id.clone(),
                    message: to_json(&sending.message),
                    remote_id: sending.draft,
                    saved: false,
                    updated_at_ms: now_ms(),
                })?;
                cache.dequeue(entry)?;
            }
        }
        self.flush_now(id).await
    }

    /// Flushes now; being offline is no error, as everything stays queued. Returns the
    /// first refusal from the server.
    async fn flush_now(&self, id: &AccountId) -> Result<(), Error> {
        match self.flush(id).await {
            Ok(refusals) => refusals.into_iter().next().map_or(Ok(()), Err),
            Err(error) if error.is_temporary() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Saves changed drafts, then replays the outbox in order. Stops at the first
    /// temporary failure and returns it; refusals are dealt with and returned in a list.
    pub(crate) async fn flush(&self, id: &AccountId) -> Result<Vec<Error>, Error> {
        let _one_at_a_time = self.flushing.lock().await;
        let (drafts, queued) = {
            let cache = self.cache();
            let drafts: Vec<Draft> = cache.drafts(id)?.into_iter().filter(|d| !d.saved).collect();
            let queued: Vec<Queued> = cache
                .outbox(id)?
                .into_iter()
                .filter(|q| !q.failed)
                .collect();
            (drafts, queued)
        };
        if drafts.is_empty() && queued.is_empty() {
            return Ok(Vec::new());
        }
        let account = self.account(id)?;
        let mut provider = self
            .provider(&account.provider)?
            .start(self.http.clone(), &account)
            .await?;
        let mut refusals = Vec::new();

        for draft in drafts {
            let message: Message = from_json(&draft.message);
            let outgoing = outgoing(
                &draft_message_id(&draft, &account.name),
                message,
                draft.remote_id.clone(),
            );
            match provider.save_draft(&outgoing).await {
                Ok(remote) => {
                    self.cache()
                        .draft_saved(id, &draft.id, draft.updated_at_ms, &remote)?
                }
                Err(error) if error.is_temporary() => return Err(error),
                // Kept locally; the next flush tries again.
                Err(error) => refusals.push(error),
            }
        }

        for entry in queued {
            let result = match entry.kind.as_str() {
                UPDATE => {
                    let change: Change = from_json(&entry.payload);
                    let update = EmailUpdate {
                        mailboxes: change.mailboxes.clone(),
                        seen: change.seen,
                        flagged: change.flagged,
                    };
                    provider
                        .update(&change.email, &update)
                        .await
                        .inspect_err(|error| {
                            if !error.is_temporary() {
                                // The server wins: show the email as it still is there.
                                let _ = self.restore(id, &change);
                            }
                        })
                }
                SEND => {
                    let sending: Sending = from_json(&entry.payload);
                    provider
                        .submit(&outgoing(
                            &sending.message_id,
                            sending.message,
                            sending.draft,
                        ))
                        .await
                }
                REMOVE => provider.remove(&from_json::<String>(&entry.payload)).await,
                other => Err(Error::Provider(format!("unknown outbox entry {other}"))),
            };
            match result {
                Ok(()) => self.cache().dequeue(entry.id)?,
                Err(error) if error.is_temporary() => {
                    self.cache().attempt_failed(
                        entry.id,
                        &to_json(&ErrorInfo::from(&error)),
                        false,
                    )?;
                    return Err(error);
                }
                Err(error) if entry.kind == SEND => {
                    // Never dropped: it waits for the user to retry or edit it.
                    self.cache().attempt_failed(
                        entry.id,
                        &to_json(&ErrorInfo::from(&error)),
                        true,
                    )?;
                    refusals.push(error);
                }
                Err(error) => {
                    self.cache().dequeue(entry.id)?;
                    refusals.push(error);
                }
            }
        }
        Ok(refusals)
    }

    fn restore(&self, id: &AccountId, change: &Change) -> Result<(), Error> {
        let (Some(before), mut cache) = (&change.before, self.cache()) else {
            return Ok(());
        };
        if let Some(mut cached) = cache.email(id, &change.email)? {
            let to = (before.mailboxes.as_slice(), before.seen);
            for (mailbox, total, unread) in
                count_changes((&cached.mailboxes, cached.flags.seen), to)
            {
                cache.adjust_counts(id, &mailbox, total, unread)?;
            }
            cached.mailboxes = before.mailboxes.clone();
            cached.flags.seen = before.seen;
            cached.flags.flagged = before.flagged;
            cache.upsert_emails(&[cached])?;
        }
        Ok(())
    }
}

/// A draft keeps one `Message-ID` across saves; sending gives the message a new one.
fn draft_message_id(draft: &Draft, account_name: &str) -> String {
    let domain = account_name
        .rsplit_once('@')
        .map_or("stillpost.invalid", |(_, d)| d);
    format!("draft-{}@{domain}", draft.id)
}

fn outgoing(message_id: &str, message: Message, draft: Option<String>) -> Outgoing {
    let list = |recipients: Vec<Recipient>| {
        recipients
            .into_iter()
            .map(|r| store::Address {
                name: r.name,
                email: r.email,
            })
            .collect()
    };
    Outgoing {
        message_id: message_id.to_owned(),
        from: None,
        to: list(message.to),
        cc: list(message.cc),
        bcc: list(message.bcc),
        subject: message.subject,
        text: message.text,
        reply_to_email: message.reply_to_email,
        draft,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn to_json<V: Serialize>(value: &V) -> String {
    serde_json::to_string(value).expect("outbox entries always serialize")
}

/// Entries are written only by this module.
fn from_json<V: for<'de> Deserialize<'de>>(json: &str) -> V {
    serde_json::from_str(json).expect("outbox entries are written by the core")
}

/// How each mailbox's total and unread count change when an email goes from `from` to
/// `to`, each its mailboxes and whether it is read: leaving or joining a mailbox, or being
/// read or unread in one it stays in.
fn count_changes(from: (&[String], bool), to: (&[String], bool)) -> Vec<(String, i64, i64)> {
    let unread = |seen: bool| i64::from(!seen);
    let mut changes = Vec::new();
    for mailbox in from.0 {
        if !to.0.contains(mailbox) {
            changes.push((mailbox.clone(), -1, -unread(from.1)));
        } else if from.1 != to.1 {
            changes.push((mailbox.clone(), 0, unread(to.1) - unread(from.1)));
        }
    }
    for mailbox in to.0 {
        if !from.0.contains(mailbox) {
            changes.push((mailbox.clone(), 1, unread(to.1)));
        }
    }
    changes
}
