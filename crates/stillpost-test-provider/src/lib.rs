//! A provider for the add-on host's tests: the account's remote id picks how it
//! misbehaves (`loop`, `allocate`); any other id syncs nothing, successfully. Signing in
//! offers `org.example.tickets`, a contract that is not mail. `database` counts its
//! syncs in its own database and reports the count as a mailbox's `total`, and whether
//! reaching another database failed as its `unread` (1).
//!
//! Its calendar keeps events in its own database and expands recurring ones the way a
//! server would: every occurrence `<series>/<n>`, one day, week, month (30 days) or year
//! (365 days) apart.

wit_bindgen::generate!({ world: "mail-and-calendar-provider", path: "../../wit" });

use exports::stillpost::provider::account::{self, SignedIn};
use exports::stillpost::provider::calendar_store as calendar;
use exports::stillpost::provider::mail_store::{self as store, Account, Changes, Error, States};
use stillpost::provider::{database, http};

struct Test;

impl account::Guest for Test {
    /// The server's answer to a PROPFIND is the account's name; the core keeps credentials to itself.
    fn sign_in(server: String) -> Result<SignedIn, account::Error> {
        let mut request = http::Request {
            method: http::Method::Other("PROPFIND".to_owned()),
            url: server.clone(),
            headers: vec![("Authorization".to_owned(), "Basic forged".to_owned())],
            body: None,
        };
        if !matches!(http::send(&request), Err(http::Error::NotPermitted(_))) {
            return Err(account::Error::Failed(
                "the core let a provider set authorization".into(),
            ));
        }
        request.headers = vec![("depth".to_owned(), "0".to_owned())];
        let response =
            http::send(&request).map_err(|e| account::Error::Failed(format!("{e:?}")))?;
        match response.status {
            200 => Ok(SignedIn {
                remote_id: "me".to_owned(),
                name: response.body.trim().to_owned(),
                server,
                contracts: vec!["org.example.tickets".to_owned()],
            }),
            401 => Err(account::Error::Unauthorized),
            status => Err(account::Error::Failed(format!("HTTP {status}"))),
        }
    }
}

impl store::Guest for Test {
    fn sync(account: Account, states: States) -> Result<Changes, Error> {
        match account.remote_id.as_str() {
            "loop" => loop {
                std::hint::black_box(());
            },
            "database" => {
                database::execute("CREATE TABLE IF NOT EXISTS visit (at INTEGER)", &[])
                    .map_err(Error::Failed)?;
                database::execute("INSERT INTO visit VALUES (1)", &[]).map_err(Error::Failed)?;
                let rows =
                    database::query("SELECT count(*) FROM visit", &[]).map_err(Error::Failed)?;
                let Some(database::Value::Integer(count)) = rows.rows[0].first().cloned() else {
                    return Err(Error::Failed("no count".to_owned()));
                };
                let escaped = database::query("SELECT * FROM account", &[]).is_ok()
                    || database::execute("ATTACH DATABASE 'cache.db' AS cache", &[]).is_ok();
                Ok(Changes {
                    mailboxes_complete: false,
                    mailboxes: vec![store::Mailbox {
                        id: "visits".to_owned(),
                        name: "visits".to_owned(),
                        parent: None,
                        role: None,
                        sort_order: 0,
                        total: count as u64,
                        unread: u64::from(!escaped),
                    }],
                    removed_mailboxes: Vec::new(),
                    emails_reset: false,
                    emails: Vec::new(),
                    removed_emails: Vec::new(),
                    states,
                    more: false,
                })
            }
            "allocate" => {
                let mut held = Vec::new();
                loop {
                    held.push(std::hint::black_box(vec![1_u8; 1 << 20]));
                }
            }
            _ => Ok(Changes {
                mailboxes_complete: false,
                mailboxes: Vec::new(),
                removed_mailboxes: Vec::new(),
                emails_reset: false,
                emails: Vec::new(),
                removed_emails: Vec::new(),
                states,
                more: false,
            }),
        }
    }

    fn body(_: Account, _: String) -> Result<Option<store::MessageBody>, Error> {
        Ok(None)
    }

    fn update(_: Account, _: String, _: store::EmailUpdate) -> Result<(), Error> {
        Ok(())
    }

    fn save_draft(_: Account, _: store::Outgoing) -> Result<String, Error> {
        Ok(String::new())
    }

    fn submit(_: Account, _: store::Outgoing) -> Result<(), Error> {
        Ok(())
    }

    fn remove(_: Account, _: String) -> Result<(), Error> {
        Ok(())
    }

    fn push_url(_: Account) -> Result<Option<String>, Error> {
        Ok(None)
    }

    fn is_change(_: Account, _: String, _: String) -> bool {
        false
    }
}

const DAY: i64 = 86_400_000;

impl calendar::Guest for Test {
    fn sync(
        _: calendar::Account,
        _: Option<String>,
        window: calendar::Span,
    ) -> Result<calendar::Changes, calendar::Error> {
        let rows = query(
            "SELECT id, calendar, title, start, end, step, count FROM event",
            &[],
        )?;
        let mut events = Vec::new();
        for row in rows.rows {
            let [id, calendar, title, start, end, step, count] = row.as_slice() else {
                continue;
            };
            let (id, calendar, title) = (text(id), text(calendar), text(title));
            let (start, end, step, count) = (int(start), int(end), int(step), int(count));
            for n in 0..count {
                let excluded = query(
                    "SELECT 1 FROM excluded WHERE series = ?1 AND n = ?2",
                    &[
                        database::Value::Text(id.clone()),
                        database::Value::Integer(n),
                    ],
                )?;
                let (from, to) = (start + n * step, end + n * step);
                if !excluded.rows.is_empty() || to <= window.start || from >= window.end {
                    continue;
                }
                events.push(calendar::Event {
                    id: if step == 0 {
                        id.clone()
                    } else {
                        format!("{id}/{n}")
                    },
                    calendar: calendar.clone(),
                    series: (step != 0).then(|| id.clone()),
                    title: title.clone(),
                    location: String::new(),
                    description: String::new(),
                    time: calendar::Time::Timed(calendar::Span {
                        start: from,
                        end: to,
                    }),
                    time_zone: Some("Europe/Berlin".to_owned()),
                    busy: true,
                });
            }
        }
        let calendar = |id: &str, name: &str, is_default| calendar::Calendar {
            id: id.to_owned(),
            name: name.to_owned(),
            color: Some("#3555e0".to_owned()),
            is_default,
            read_only: !is_default,
        };
        Ok(calendar::Changes {
            calendars: vec![
                calendar("personal", "Personal", true),
                calendar("holidays", "Holidays", false),
            ],
            events_reset: true,
            events,
            removed_events: Vec::new(),
            state: Some(window.start.to_string()),
            more: false,
        })
    }

    fn create(_: calendar::Account, event: calendar::Details) -> Result<String, calendar::Error> {
        let calendar::Time::Timed(span) = event.time else {
            return Err(calendar::Error::Failed("timed events only".to_owned()));
        };
        let (step, count) = match &event.recurrence {
            None => (0, 1),
            Some(r) => {
                let days = match r.frequency {
                    calendar::Frequency::Daily => 1,
                    calendar::Frequency::Weekly => 7,
                    calendar::Frequency::Monthly => 30,
                    calendar::Frequency::Yearly => 365,
                };
                (
                    days * DAY * i64::from(r.interval),
                    i64::from(r.count.unwrap_or(10)),
                )
            }
        };
        let id = format!(
            "e{}",
            int(&query("SELECT count(*) + 1 FROM event", &[])?.rows[0][0])
        );
        execute(
            "INSERT INTO event VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            &[
                database::Value::Text(id.clone()),
                database::Value::Text(event.calendar),
                database::Value::Text(event.title),
                database::Value::Integer(span.start),
                database::Value::Integer(span.end),
                database::Value::Integer(step),
                database::Value::Integer(count),
            ],
        )?;
        Ok(id)
    }

    /// Renames the event or its whole series; occurrences cannot be changed alone here.
    fn update(
        _: calendar::Account,
        event: String,
        details: calendar::Details,
        scope: calendar::Scope,
    ) -> Result<(), calendar::Error> {
        let series = event.split('/').next().unwrap_or_default().to_owned();
        if event.contains('/') && scope == calendar::Scope::Occurrence {
            return Err(calendar::Error::Failed("one occurrence alone".to_owned()));
        }
        execute(
            "UPDATE event SET title = ?1 WHERE id = ?2",
            &[
                database::Value::Text(details.title),
                database::Value::Text(series),
            ],
        )
    }

    fn remove(
        _: calendar::Account,
        event: String,
        scope: calendar::Scope,
    ) -> Result<(), calendar::Error> {
        match (event.split_once('/'), scope) {
            (Some((series, n)), calendar::Scope::Occurrence) => execute(
                "INSERT INTO excluded VALUES (?1, ?2)",
                &[
                    database::Value::Text(series.to_owned()),
                    database::Value::Integer(n.parse().unwrap_or(-1)),
                ],
            ),
            (found, _) => execute(
                "DELETE FROM event WHERE id = ?1",
                &[database::Value::Text(
                    found.map_or(event.as_str(), |(s, _)| s).to_owned(),
                )],
            ),
        }
    }
}

/// Runs a statement once the calendar's tables exist.
fn execute(sql: &str, params: &[database::Value]) -> Result<(), calendar::Error> {
    query("SELECT 1", &[])?;
    database::execute(sql, params)
        .map(drop)
        .map_err(calendar::Error::Failed)
}

fn query(sql: &str, params: &[database::Value]) -> Result<database::Rows, calendar::Error> {
    for table in [
        "CREATE TABLE IF NOT EXISTS event \
         (id TEXT, calendar TEXT, title TEXT, start INTEGER, end INTEGER, step INTEGER, count INTEGER)",
        "CREATE TABLE IF NOT EXISTS excluded (series TEXT, n INTEGER)",
    ] {
        database::execute(table, &[]).map_err(calendar::Error::Failed)?;
    }
    database::query(sql, params).map_err(calendar::Error::Failed)
}

fn text(value: &database::Value) -> String {
    match value {
        database::Value::Text(text) => text.clone(),
        _ => String::new(),
    }
}

fn int(value: &database::Value) -> i64 {
    match value {
        database::Value::Integer(n) => *n,
        _ => 0,
    }
}

export!(Test);
