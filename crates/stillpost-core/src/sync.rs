//! Keeping the cache in step with the server. The provider add-on says what
//! changed; the core stores it, and listens for push where the provider names a
//! channel, polling where it does not.

use std::time::Duration;

use stillpost_model::{Account, AccountId};

use crate::addons::{Changes, Instance, States};
use crate::http::{HttpRequest, Method, Transport};
use crate::{Core, Error};

/// Rounds of changes per sync while the provider reports more.
const MAX_ROUNDS: usize = 50;
const POLL_INTERVAL: Duration = Duration::from_secs(300);
const RETRY_MIN: Duration = Duration::from_secs(15);
const RETRY_MAX: Duration = Duration::from_secs(300);

const MAILBOX: &str = "Mailbox";
const EMAIL: &str = "Email";

/// How many objects a sync created, updated or removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub mailboxes: usize,
    pub emails: usize,
}

impl<T: Transport> Core<T> {
    /// Brings the cached mailboxes and emails of an account up to date.
    pub async fn sync_account(&self, id: &AccountId) -> Result<SyncReport, Error> {
        // Local changes first, so the server's answer already includes them.
        self.flush(id).await?;
        let account = self.account(id)?;
        let mut provider = self
            .provider(&account.provider)?
            .start(self.http.clone(), &account)
            .await?;
        let mut report = SyncReport::default();
        for _ in 0..MAX_ROUNDS {
            let states = {
                let cache = self.cache();
                States {
                    mailboxes: cache.sync_state(id, MAILBOX)?,
                    emails: cache.sync_state(id, EMAIL)?,
                }
            };
            let changes = provider.sync(&states).await?;
            let more = changes.more;
            self.apply(&account, changes, &mut report)?;
            if !more {
                break;
            }
        }
        Ok(report)
    }

    fn apply(
        &self,
        account: &Account,
        changes: Changes,
        report: &mut SyncReport,
    ) -> Result<(), Error> {
        let id = &account.id;
        let mailboxes: Vec<_> = changes
            .mailboxes
            .into_iter()
            .map(|m| m.into_model(id))
            .collect();
        let emails = changes
            .emails
            .into_iter()
            .map(|e| e.into_model(id))
            .collect::<Result<Vec<_>, _>>()?;

        let mut cache = self.cache();
        let mut removed_mailboxes = changes.removed_mailboxes;
        if changes.mailboxes_complete {
            removed_mailboxes.extend(
                cache
                    .mailboxes(id)?
                    .into_iter()
                    .map(|m| m.remote_id)
                    .filter(|cached| !mailboxes.iter().any(|m| &m.remote_id == cached)),
            );
        }
        cache.remove_mailboxes(id, &removed_mailboxes)?;
        cache.upsert_mailboxes(&mailboxes)?;
        if changes.emails_reset {
            cache.remove_all_emails(id)?;
        }
        cache.remove_emails(id, &changes.removed_emails)?;
        cache.upsert_emails(&emails)?;
        for (collection, state) in [
            (MAILBOX, changes.states.mailboxes),
            (EMAIL, changes.states.emails),
        ] {
            match state {
                Some(state) => cache.set_sync_state(id, collection, &state)?,
                None => cache.remove_sync_state(id, collection)?,
            }
        }
        report.mailboxes += mailboxes.len() + removed_mailboxes.len();
        report.emails += emails.len() + changes.removed_emails.len();
        Ok(())
    }

    /// Syncs the account, then keeps syncing whenever the server reports a change,
    /// until the account is removed. `on_sync` hears of every sync and every failure.
    /// Failures fall back to retries with a growing delay; every retry starts with a
    /// sync, so nothing waits for push.
    pub async fn watch(
        &self,
        id: &AccountId,
        on_sync: &mut (dyn FnMut(Result<SyncReport, &Error>) + Send),
    ) -> Error {
        let mut delay = RETRY_MIN;
        loop {
            match self.watch_once(id, &mut |report| on_sync(Ok(report))).await {
                Ok(()) => delay = RETRY_MIN,
                Err(error @ (Error::UnknownAccount(_) | Error::MissingCredentials)) => {
                    return error;
                }
                Err(error) => {
                    on_sync(Err(&error));
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(RETRY_MAX);
                }
            }
        }
    }

    /// One sync, then one push connection: returns when the server closes it.
    pub(crate) async fn watch_once(
        &self,
        id: &AccountId,
        on_synced: &mut (dyn FnMut(SyncReport) + Send),
    ) -> Result<(), Error> {
        on_synced(self.sync_account(id).await?);

        let account = self.account(id)?;
        let mut provider = self
            .provider(&account.provider)?
            .start(self.http.clone(), &account)
            .await?;
        let Some(url) = provider.push_url().await? else {
            tokio::time::sleep(POLL_INTERVAL).await;
            return Ok(());
        };
        let request = HttpRequest {
            method: Method::Get,
            authorization: provider.authorization(&url)?,
            url,
            body: None,
        };

        let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut parser = EventParser::default();
        let mut on_line = |line: &str| {
            if let Some(event) = parser.line(line) {
                let _ = events.send(event);
            }
        };
        let listen = self.http.listen(request, &mut on_line);
        tokio::pin!(listen);
        loop {
            tokio::select! {
                biased;
                Some(first) = received.recv() => {
                    if changed(&mut provider, first, &mut received).await? {
                        on_synced(self.sync_account(id).await?);
                    }
                }
                status = &mut listen => {
                    if let Ok(first) = received.try_recv()
                        && changed(&mut provider, first, &mut received).await?
                    {
                        on_synced(self.sync_account(id).await?);
                    }
                    return match status? {
                        200 => Ok(()),
                        401 | 403 => Err(Error::Unauthorized),
                        status => Err(Error::HttpStatus(status)),
                    };
                }
            }
        }
    }
}

/// Whether `first` or any event queued behind it reports a change: one sync covers them all.
async fn changed<T: Transport>(
    provider: &mut Instance<T>,
    first: (String, String),
    queued: &mut tokio::sync::mpsc::UnboundedReceiver<(String, String)>,
) -> Result<bool, Error> {
    let mut changed = provider.is_change(&first.0, &first.1).await?;
    while let Ok((event, data)) = queued.try_recv() {
        changed |= provider.is_change(&event, &data).await?;
    }
    Ok(changed)
}

/// Server-sent events, line by line (WHATWG HTML, "Server-sent events").
#[derive(Default)]
struct EventParser {
    event: String,
    data: String,
}

impl EventParser {
    /// Returns `(event, data)` when a blank line completes an event.
    fn line(&mut self, line: &str) -> Option<(String, String)> {
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data);
            if data.is_empty() {
                return None;
            }
            let event = if event.is_empty() {
                "message".to_owned()
            } else {
                event
            };
            return Some((event, data));
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = value.to_owned(),
            "data" => {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(value);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_sent_events() {
        let mut parser = EventParser::default();
        let lines = [
            ": keep-alive",
            "event: state",
            "data: {\"a\":",
            "data: 1}",
            "",
            "",
            "data: plain",
            "",
        ];
        let events: Vec<_> = lines.iter().filter_map(|l| parser.line(l)).collect();

        assert_eq!(
            events,
            [
                ("state".to_owned(), "{\"a\":\n1}".to_owned()),
                ("message".to_owned(), "plain".to_owned())
            ]
        );
    }
}
