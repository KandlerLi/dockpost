//! Keeping the cache in step with the server. The provider add-on says what
//! changed; the core stores it, and listens for push where the provider names a
//! channel, polling where it does not.

use std::time::Duration;

use stillpost_model::{Account, AccountId, TimeZone, Timestamp};

use crate::addons::{Changes, Instance, States, calendar};
use crate::http::{HttpRequest, Method, Transport};
use crate::{Core, Error};

/// Rounds of changes per sync while the provider reports more.
const MAX_ROUNDS: usize = 50;
const POLL_INTERVAL: Duration = Duration::from_secs(300);
const RETRY_MIN: Duration = Duration::from_secs(15);
const RETRY_MAX: Duration = Duration::from_secs(300);

const MAILBOX: &str = "Mailbox";
const EMAIL: &str = "Email";
const CALENDAR_EVENT: &str = "CalendarEvent";
const TASK: &str = "Task";

const DAY_MS: i64 = 86_400_000;

/// How many objects a sync created, updated or removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub mailboxes: usize,
    pub emails: usize,
    pub events: usize,
    pub tasks: usize,
}

/// The occurrences calendars sync (ADR 5): from 60 days before the current month starts
/// to 305 days after, 365 days in all.
pub(crate) fn calendar_window(now: Timestamp) -> calendar::Span {
    let month = now
        .to_zoned_datetime(TimeZone::UTC)
        .date()
        .first_of_month()
        .to_zoned_datetime(TimeZone::UTC)
        .map_or(now.as_millisecond(), |z| z.timestamp().as_millisecond());
    calendar::Span {
        start: month - 60 * DAY_MS,
        end: month + 305 * DAY_MS,
    }
}

impl<T: Transport> Core<T> {
    /// Brings the cached mail, calendars and tasks of an account up to date, as far as it
    /// uses them.
    pub async fn sync_account(&self, id: &AccountId) -> Result<SyncReport, Error> {
        let account = self.account(id)?;
        // A server may offer calendars before its provider add-on can serve them.
        let provider = self.provider(&account.provider)?;
        let calendars = account.uses("calendar.store") && provider.serves_calendars();
        let tasks = account.uses("tasks.store") && provider.serves_tasks();
        let mut report = if account.uses("mail.store") || !(calendars || tasks) {
            self.sync_mail(&account).await?
        } else {
            SyncReport::default()
        };
        if calendars {
            report.events = self.sync_calendars(&account).await?;
        }
        if tasks {
            report.tasks = self.sync_tasks(&account).await?;
        }
        Ok(report)
    }

    /// Brings the cached task lists and tasks up to date.
    pub(crate) async fn sync_tasks(&self, account: &Account) -> Result<usize, Error> {
        let id = &account.id;
        let mut provider = self
            .provider(&account.provider)?
            .start_tasks(self.http.clone(), account)
            .await?;
        let mut changed = 0;
        for _ in 0..MAX_ROUNDS {
            let state = self.cache().sync_state(id, TASK)?;
            let changes = provider.sync(state.as_deref()).await?;
            let lists: Vec<_> = changes
                .lists
                .into_iter()
                .map(|l| l.into_model(id))
                .collect();
            let tasks = changes
                .tasks
                .into_iter()
                .map(|t| t.into_model(id))
                .collect::<Result<Vec<_>, _>>()?;
            let mut cache = self.cache();
            cache.replace_task_lists(id, &lists)?;
            if changes.tasks_reset {
                cache.remove_all_tasks(id)?;
            }
            cache.remove_tasks(id, &changes.removed_tasks)?;
            cache.upsert_tasks(&tasks)?;
            match &changes.state {
                Some(state) => cache.set_sync_state(id, TASK, state)?,
                None => cache.remove_sync_state(id, TASK)?,
            }
            changed += tasks.len() + changes.removed_tasks.len();
            if !changes.more {
                break;
            }
        }
        Ok(changed)
    }

    /// Brings the cached calendars and the events within the window up to date.
    pub(crate) async fn sync_calendars(&self, account: &Account) -> Result<usize, Error> {
        let id = &account.id;
        let mut provider = self
            .provider(&account.provider)?
            .start_calendar(self.http.clone(), account)
            .await?;
        let window = calendar_window(Timestamp::now());
        let mut changed = 0;
        for _ in 0..MAX_ROUNDS {
            let state = self.cache().sync_state(id, CALENDAR_EVENT)?;
            let changes = provider.sync(state.as_deref(), window).await?;
            let calendars: Vec<_> = changes
                .calendars
                .into_iter()
                .map(|c| c.into_model(id))
                .collect();
            let events = changes
                .events
                .into_iter()
                .map(|e| e.into_model(id))
                .collect::<Result<Vec<_>, _>>()?;
            let mut cache = self.cache();
            cache.replace_calendars(id, &calendars)?;
            if changes.events_reset {
                cache.remove_all_events(id)?;
            }
            cache.remove_events(id, &changes.removed_events)?;
            cache.upsert_events(&events)?;
            match &changes.state {
                Some(state) => cache.set_sync_state(id, CALENDAR_EVENT, state)?,
                None => cache.remove_sync_state(id, CALENDAR_EVENT)?,
            }
            changed += events.len() + changes.removed_events.len();
            if !changes.more {
                break;
            }
        }
        Ok(changed)
    }

    async fn sync_mail(&self, account: &Account) -> Result<SyncReport, Error> {
        let id = &account.id;
        // Local changes first, so the server's answer already includes them.
        self.flush(id).await?;
        let mut provider = self
            .provider(&account.provider)?
            .start(self.http.clone(), account)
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
            self.apply(account, changes, &mut report)?;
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
        // Only mail has push so far; calendars are polled.
        if !account.uses("mail.store") {
            tokio::time::sleep(POLL_INTERVAL).await;
            return Ok(());
        }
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
            headers: Vec::new(),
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
