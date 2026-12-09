//! The calendar functions add-on views call through the SDK, on top of the occurrences
//! providers sync within the window ([ADR 5](../../../docs/decisions/0005-calendar-events-sync-as-occurrences-in-a-window.md)).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use stillpost_model::{Account, AccountId, Calendar, Date, Event, EventTime, Timestamp};

use crate::addons::calendar;
use crate::http::Transport;
use crate::{Core, Error};

const CALENDARS: &str = "calendar.store";
/// The longest range one `calendar.events` call covers.
const MAX_RANGE_DAYS: i64 = 62;

impl<T: Transport> Core<T> {
    pub(crate) async fn calendar_call(&self, method: &str, params: Value) -> Result<Value, Error> {
        let invalid = |e: serde_json::Error| Error::InvalidParams(format!("{method}: {e}"));
        match method {
            "calendar.calendars" => {
                let mut views = Vec::new();
                for account in self.calendar_accounts()? {
                    let calendars = self.cache().calendars(&account.id)?;
                    views.extend(calendars.into_iter().map(CalendarView::from));
                }
                Ok(to_value(views))
            }
            "calendar.events" => {
                let range: Range = serde_json::from_value(params).map_err(invalid)?;
                let (from, to) = range.parse()?;
                let mut events = Vec::new();
                for account in self.calendar_accounts()? {
                    events.extend(self.cache().events_between(&account.id, from, to)?);
                }
                events.sort_by_key(|e| start_key(&e.time));
                Ok(to_value(events.into_iter().map(EventView::from).collect()))
            }
            "calendar.create" => {
                let params: Create = serde_json::from_value(params).map_err(invalid)?;
                let account = self.calendar_account(&params.account)?;
                let details = params.event.into_wit()?;
                let mut provider = self
                    .provider(&account.provider)?
                    .start_calendar(self.http.clone(), &account)
                    .await?;
                let id = provider.create(&details).await?;
                self.sync_calendars(&account).await?;
                Ok(serde_json::json!({ "id": id }))
            }
            "calendar.update" => {
                let params: Update = serde_json::from_value(params).map_err(invalid)?;
                let account = self.calendar_account(&params.account)?;
                let details = params.event.into_wit()?;
                let mut provider = self
                    .provider(&account.provider)?
                    .start_calendar(self.http.clone(), &account)
                    .await?;
                provider
                    .update(&params.id, &details, params.scope.into())
                    .await?;
                self.sync_calendars(&account).await?;
                Ok(Value::Null)
            }
            "calendar.remove" => {
                let params: Remove = serde_json::from_value(params).map_err(invalid)?;
                let account = self.calendar_account(&params.account)?;
                let mut provider = self
                    .provider(&account.provider)?
                    .start_calendar(self.http.clone(), &account)
                    .await?;
                provider.remove(&params.id, params.scope.into()).await?;
                self.sync_calendars(&account).await?;
                Ok(Value::Null)
            }
            _ => Err(Error::UnknownMethod(method.to_owned())),
        }
    }

    fn calendar_accounts(&self) -> Result<Vec<Account>, Error> {
        Ok(self
            .accounts()?
            .into_iter()
            .filter(|a| a.uses(CALENDARS))
            .filter(|a| {
                self.provider(&a.provider)
                    .is_ok_and(|p| p.serves_calendars())
            })
            .collect())
    }

    fn calendar_account(&self, id: &str) -> Result<Account, Error> {
        let account = self.account(&AccountId(id.to_owned()))?;
        if !account.uses(CALENDARS) || !self.provider(&account.provider)?.serves_calendars() {
            return Err(Error::InvalidParams(format!(
                "{id} has no calendars in use"
            )));
        }
        Ok(account)
    }
}

fn to_value<V: Serialize>(views: Vec<V>) -> Value {
    serde_json::to_value(views).expect("views always serialize")
}

/// Where an event starts, for sorting: all-day events first on their day.
fn start_key(time: &EventTime) -> i64 {
    match time {
        EventTime::AllDay { start, .. } => start
            .to_zoned_datetime(stillpost_model::TimeZone::UTC)
            .map_or(0, |z| z.timestamp().as_millisecond()),
        EventTime::Timed { start, .. } => start.as_millisecond(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CalendarView {
    account: String,
    id: String,
    name: String,
    color: Option<String>,
    is_default: bool,
    read_only: bool,
}

impl From<Calendar> for CalendarView {
    fn from(c: Calendar) -> Self {
        Self {
            account: c.account.0,
            id: c.remote_id,
            name: c.name,
            color: c.color,
            is_default: c.is_default,
            read_only: c.read_only,
        }
    }
}

/// Times as text: an instant (RFC 3339, UTC) for timed events, a date for all-day ones.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EventView {
    account: String,
    id: String,
    calendar: String,
    series: Option<String>,
    title: String,
    location: String,
    description: String,
    all_day: bool,
    start: String,
    end: String,
    time_zone: Option<String>,
    busy: bool,
}

impl From<Event> for EventView {
    fn from(e: Event) -> Self {
        let (all_day, start, end) = match e.time {
            EventTime::AllDay { start, end } => (true, start.to_string(), end.to_string()),
            EventTime::Timed { start, end } => (false, start.to_string(), end.to_string()),
        };
        Self {
            account: e.account.0,
            id: e.remote_id,
            calendar: e.calendar,
            series: e.series,
            title: e.title,
            location: e.location,
            description: e.description,
            all_day,
            start,
            end,
            time_zone: e.time_zone,
            busy: e.busy,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Range {
    from: String,
    to: String,
}

impl Range {
    fn parse(&self) -> Result<(Timestamp, Timestamp), Error> {
        let instant = |text: &str| {
            text.parse::<Timestamp>()
                .map_err(|_| Error::InvalidParams(format!("calendar.events: {text} is no instant")))
        };
        let (from, to) = (instant(&self.from)?, instant(&self.to)?);
        let days = (to.as_millisecond() - from.as_millisecond()) / 86_400_000;
        if !(0..=MAX_RANGE_DAYS).contains(&days) {
            return Err(Error::InvalidParams(format!(
                "calendar.events covers 0 to {MAX_RANGE_DAYS} days"
            )));
        }
        Ok((from, to))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Details {
    calendar: String,
    title: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    all_day: bool,
    start: String,
    end: String,
    time_zone: Option<String>,
    #[serde(default = "busy")]
    busy: bool,
    recurrence: Option<Recurrence>,
}

fn busy() -> bool {
    true
}

impl Details {
    fn into_wit(self) -> Result<calendar::Details, Error> {
        let invalid = |what: &str| Error::InvalidParams(format!("calendar event: {what}"));
        let time = if self.all_day {
            let date = |text: &str| {
                text.parse::<Date>()
                    .map_err(|_| invalid("a date such as 2026-12-24"))
            };
            let (start, end) = (date(&self.start)?, date(&self.end)?);
            if end <= start {
                return Err(invalid("it ends after the day it starts"));
            }
            EventTime::AllDay { start, end }
        } else {
            let instant = |text: &str| {
                text.parse::<Timestamp>()
                    .map_err(|_| invalid("an instant such as 2026-12-24T09:00:00Z"))
            };
            let (start, end) = (instant(&self.start)?, instant(&self.end)?);
            if end < start {
                return Err(invalid("it ends after it starts"));
            }
            EventTime::Timed { start, end }
        };
        Ok(calendar::Details {
            calendar: self.calendar,
            title: self.title,
            location: self.location,
            description: self.description,
            time: calendar::Time::from_model(time),
            time_zone: self.time_zone,
            busy: self.busy,
            recurrence: self.recurrence.map(Recurrence::into_wit).transpose()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recurrence {
    frequency: Frequency,
    #[serde(default = "every")]
    interval: u32,
    until: Option<String>,
    count: Option<u32>,
}

fn every() -> u32 {
    1
}

impl Recurrence {
    fn into_wit(self) -> Result<calendar::Recurrence, Error> {
        if self.interval == 0 {
            return Err(Error::InvalidParams(
                "a recurrence interval is at least 1".into(),
            ));
        }
        if let Some(until) = &self.until
            && until.parse::<Date>().is_err()
        {
            return Err(Error::InvalidParams(format!("{until} is no date")));
        }
        Ok(calendar::Recurrence {
            frequency: match self.frequency {
                Frequency::Daily => calendar::Frequency::Daily,
                Frequency::Weekly => calendar::Frequency::Weekly,
                Frequency::Monthly => calendar::Frequency::Monthly,
                Frequency::Yearly => calendar::Frequency::Yearly,
            },
            interval: self.interval,
            until: self.until,
            count: self.count,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Occurrence,
    Series,
}

impl From<Scope> for calendar::Scope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::Occurrence => calendar::Scope::Occurrence,
            Scope::Series => calendar::Scope::Series,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    account: String,
    event: Details,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    account: String,
    id: String,
    event: Details,
    #[serde(default)]
    scope: Scope,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    account: String,
    id: String,
    #[serde(default)]
    scope: Scope,
}
