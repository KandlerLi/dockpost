//! Keeping the cache in step with the server: a full sync the first time, then
//! only what changed (`/changes`), triggered by push (EventSource) where the
//! server offers it and by polling where it does not.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use stillpost_jmap::{
    CallId, ChangesResponse, EmailQuery, EmailSummary, GetResponse, Request, Response, Session,
};
use stillpost_model::{Account, AccountId, Mailbox};
use url::Url;

use crate::http::{HttpRequest, Method, Transport};
use crate::{Core, Credentials, Error, api_url, ensure_secure};

/// The newest emails fetched on the first sync; older ones are loaded on demand.
const INITIAL_EMAILS: u64 = 500;
/// Rounds of `/changes` per sync while the server reports more changes.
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

/// What a sync still has to do for one data type.
enum Step {
    Full,
    Changes(String),
}

enum Calls {
    Idle,
    Full(CallId),
    Changes {
        changes: CallId,
        created: CallId,
        updated: CallId,
    },
}

impl<T: Transport> Core<T> {
    /// Brings the cached mailboxes and emails of an account up to date.
    pub async fn sync_account(&self, id: &AccountId) -> Result<SyncReport, Error> {
        let account = self.account(id)?;
        let credentials = self.credentials(id, false).await?;
        match self.sync_with(&account, &credentials).await {
            Err(Error::Unauthorized) if matches!(credentials, Credentials::OAuth { .. }) => {
                let credentials = self.credentials(id, true).await?;
                self.sync_with(&account, &credentials).await
            }
            result => result,
        }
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
        let credentials = self.credentials(id, false).await?;
        let (_, session) = self.session(&account, &credentials).await?;
        let Some(url) = event_source_url(&session)? else {
            tokio::time::sleep(POLL_INTERVAL).await;
            return Ok(());
        };

        let (signal, mut changed) = tokio::sync::mpsc::channel::<()>(1);
        let mut parser = EventParser::default();
        let remote_id = account.remote_id.clone();
        let mut on_line = |line: &str| {
            if let Some((event, data)) = parser.line(line)
                && event == "state"
                && touches(&data, &remote_id)
            {
                // A full channel already holds a pending sync, which covers this change too.
                let _ = signal.try_send(());
            }
        };
        let request = HttpRequest {
            method: Method::Get,
            url,
            authorization: Some(credentials.authorization()),
            body: None,
        };
        let listen = self.http.listen(request, &mut on_line);
        tokio::pin!(listen);
        loop {
            tokio::select! {
                biased;
                Some(()) = changed.recv() => on_synced(self.sync_account(id).await?),
                status = &mut listen => {
                    if changed.try_recv().is_ok() {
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

    pub(crate) async fn session(
        &self,
        account: &Account,
        credentials: &Credentials,
    ) -> Result<(Url, Session), Error> {
        let url = Url::parse(&account.server)
            .map_err(|_| Error::InvalidServer(account.server.clone()))?;
        let (_, session) = self.fetch_session(url, credentials).await?;
        let api = api_url(&session)?;
        ensure_secure(&api)?;
        Ok((api, session))
    }

    async fn sync_with(
        &self,
        account: &Account,
        credentials: &Credentials,
    ) -> Result<SyncReport, Error> {
        let (api, _) = self.session(account, credentials).await?;
        let mut report = SyncReport::default();
        let mut mailboxes = Some(self.step(&account.id, MAILBOX)?);
        let mut emails = Some(self.step(&account.id, EMAIL)?);

        for _ in 0..MAX_ROUNDS {
            if mailboxes.is_none() && emails.is_none() {
                break;
            }
            let mut request = Request::new();
            let remote = account.remote_id.as_str();
            let mailbox_calls = plan_mailboxes(&mut request, remote, mailboxes.as_ref());
            let email_calls = plan_emails(&mut request, remote, emails.as_ref());
            let body = self
                .post(api.clone(), credentials, request.to_json())
                .await?;
            let response = Response::parse(&body)?;
            mailboxes = self.apply_mailboxes(&account.id, &response, mailbox_calls, &mut report)?;
            emails = self.apply_emails(&account.id, &response, email_calls, &mut report)?;
        }
        Ok(report)
    }

    fn step(&self, id: &AccountId, collection: &str) -> Result<Step, Error> {
        Ok(match self.cache().sync_state(id, collection)? {
            Some(state) => Step::Changes(state),
            None => Step::Full,
        })
    }

    fn apply_mailboxes(
        &self,
        id: &AccountId,
        response: &Response,
        calls: Calls,
        report: &mut SyncReport,
    ) -> Result<Option<Step>, Error> {
        match calls {
            Calls::Idle => Ok(None),
            Calls::Full(get) => {
                let result: GetResponse<stillpost_jmap::Mailbox> = response.get(&get)?;
                let mailboxes: Vec<Mailbox> =
                    result.list.into_iter().map(|m| m.into_model(id)).collect();
                let mut cache = self.cache();
                let gone: Vec<String> = cache
                    .mailboxes(id)?
                    .into_iter()
                    .map(|m| m.remote_id)
                    .filter(|cached| !mailboxes.iter().any(|m| &m.remote_id == cached))
                    .collect();
                cache.remove_mailboxes(id, &gone)?;
                cache.upsert_mailboxes(&mailboxes)?;
                cache.set_sync_state(id, MAILBOX, &result.state)?;
                report.mailboxes += mailboxes.len() + gone.len();
                Ok(None)
            }
            Calls::Changes {
                changes,
                created,
                updated,
            } => {
                let Some(changes) = changes_or_reset(response, &changes)? else {
                    return Ok(Some(Step::Full));
                };
                let mut changed: Vec<Mailbox> = Vec::new();
                for call in [created, updated] {
                    let result: GetResponse<stillpost_jmap::Mailbox> = response.get(&call)?;
                    changed.extend(result.list.into_iter().map(|m| m.into_model(id)));
                }
                let mut cache = self.cache();
                cache.upsert_mailboxes(&changed)?;
                cache.remove_mailboxes(id, &changes.destroyed)?;
                cache.set_sync_state(id, MAILBOX, &changes.new_state)?;
                report.mailboxes += changed.len() + changes.destroyed.len();
                Ok(changes
                    .has_more_changes
                    .then_some(Step::Changes(changes.new_state)))
            }
        }
    }

    fn apply_emails(
        &self,
        id: &AccountId,
        response: &Response,
        calls: Calls,
        report: &mut SyncReport,
    ) -> Result<Option<Step>, Error> {
        match calls {
            Calls::Idle => Ok(None),
            Calls::Full(get) => {
                let result: GetResponse<EmailSummary> = response.get(&get)?;
                let emails: Vec<_> = result.list.into_iter().map(|e| e.into_model(id)).collect();
                let mut cache = self.cache();
                cache.upsert_emails(&emails)?;
                cache.set_sync_state(id, EMAIL, &result.state)?;
                report.emails += emails.len();
                Ok(None)
            }
            Calls::Changes {
                changes,
                created,
                updated,
            } => {
                let Some(changes) = changes_or_reset(response, &changes)? else {
                    self.cache().remove_all_emails(id)?;
                    return Ok(Some(Step::Full));
                };
                let mut changed = Vec::new();
                for call in [created, updated] {
                    let result: GetResponse<EmailSummary> = response.get(&call)?;
                    changed.extend(result.list.into_iter().map(|e| e.into_model(id)));
                }
                let mut cache = self.cache();
                cache.upsert_emails(&changed)?;
                cache.remove_emails(id, &changes.destroyed)?;
                cache.set_sync_state(id, EMAIL, &changes.new_state)?;
                report.emails += changed.len() + changes.destroyed.len();
                Ok(changes
                    .has_more_changes
                    .then_some(Step::Changes(changes.new_state)))
            }
        }
    }
}

fn plan_mailboxes(request: &mut Request, account: &str, step: Option<&Step>) -> Calls {
    match step {
        None => Calls::Idle,
        Some(Step::Full) => Calls::Full(request.mailbox_get(account)),
        Some(Step::Changes(state)) => {
            let changes = request.mailbox_changes(account, state);
            let created = request.mailbox_get_by_reference(
                account,
                changes.reference("Mailbox/changes", "/created"),
            );
            let updated = request.mailbox_get_by_reference(
                account,
                changes.reference("Mailbox/changes", "/updated"),
            );
            Calls::Changes {
                changes,
                created,
                updated,
            }
        }
    }
}

fn plan_emails(request: &mut Request, account: &str, step: Option<&Step>) -> Calls {
    match step {
        None => Calls::Idle,
        Some(Step::Full) => {
            let query = request.email_query(
                account,
                &EmailQuery {
                    limit: INITIAL_EMAILS,
                    ..EmailQuery::default()
                },
            );
            Calls::Full(
                request.email_get_summaries(account, query.reference("Email/query", "/ids")),
            )
        }
        Some(Step::Changes(state)) => {
            let changes = request.email_changes(account, state);
            let created = request
                .email_get_summaries(account, changes.reference("Email/changes", "/created"));
            let updated = request
                .email_get_summaries(account, changes.reference("Email/changes", "/updated"));
            Calls::Changes {
                changes,
                created,
                updated,
            }
        }
    }
}

/// The changes, or `None` when the server can no longer compute them from our state.
fn changes_or_reset(response: &Response, call: &CallId) -> Result<Option<ChangesResponse>, Error> {
    match response.get(call) {
        Ok(changes) => Ok(Some(changes)),
        Err(stillpost_jmap::Error::Method { kind, .. }) if kind == "cannotCalculateChanges" => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

fn event_source_url(session: &Session) -> Result<Option<Url>, Error> {
    if session.event_source_url.is_empty() {
        return Ok(None);
    }
    let expanded = session
        .event_source_url
        .replace("{types}", "Email,Mailbox")
        .replace("{closeafter}", "no")
        .replace("{ping}", "60");
    let url = Url::parse(&expanded).map_err(|_| Error::InvalidServer(expanded.clone()))?;
    ensure_secure(&url)?;
    Ok(Some(url))
}

/// Whether a `state` event's data reports a mailbox or email change for the account.
fn touches(data: &str, remote_id: &str) -> bool {
    #[derive(Deserialize)]
    struct StateChange {
        #[serde(rename = "@type")]
        kind: String,
        changed: HashMap<String, HashMap<String, String>>,
    }
    serde_json::from_str::<StateChange>(data).is_ok_and(|change| {
        change.kind == "StateChange"
            && change
                .changed
                .get(remote_id)
                .is_some_and(|types| types.contains_key(EMAIL) || types.contains_key(MAILBOX))
    })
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

    #[test]
    fn notices_changes_for_this_account_only() {
        let change = |account: &str, kind: &str| {
            format!(r#"{{"@type":"StateChange","changed":{{"{account}":{{"{kind}":"s2"}}}}}}"#)
        };

        assert!(touches(&change("A13824", "Email"), "A13824"));
        assert!(touches(&change("A13824", "Mailbox"), "A13824"));
        assert!(!touches(&change("A13824", "CalendarEvent"), "A13824"));
        assert!(!touches(&change("other", "Email"), "A13824"));
        assert!(!touches("not json", "A13824"));
    }
}
