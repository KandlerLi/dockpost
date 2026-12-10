//! The local SQLite cache of the mail model, which the UI reads from.
//!
//! Providers write what they sync; everything is keyed by account, and removing
//! an account removes all of its data.

mod addon_db;

use std::path::Path;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use stillpost_model::{
    Account, AccountId, Address, Attachment, Calendar, Contract, Date, Email, Event, EventTime,
    Flags, Mailbox, Role, Task, TaskList, Thread, TimeZone, Timestamp,
};

pub use addon_db::{AddonDatabase, Rows, Value};

/// The schema, one migration per entry; never edit an entry once released.
const EVENT_COLUMNS: &str = "account, remote_id, calendar, series, title, location, description,
    all_day, start_ms, end_ms, time_zone, busy";

fn event_row(row: &rusqlite::Row) -> rusqlite::Result<Event> {
    let instant = |index: usize| -> rusqlite::Result<Timestamp> {
        let ms: i64 = row.get(index)?;
        Timestamp::from_millisecond(ms).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Integer,
                e.into(),
            )
        })
    };
    let (start, end) = (instant(8)?, instant(9)?);
    let date = |t: Timestamp| t.to_zoned_datetime(TimeZone::UTC).date();
    let all_day: bool = row.get(7)?;
    Ok(Event {
        account: AccountId(row.get(0)?),
        remote_id: row.get(1)?,
        calendar: row.get(2)?,
        series: row.get(3)?,
        title: row.get(4)?,
        location: row.get(5)?,
        description: row.get(6)?,
        time: if all_day {
            EventTime::AllDay {
                start: date(start),
                end: date(end),
            }
        } else {
            EventTime::Timed { start, end }
        },
        time_zone: row.get(10)?,
        busy: row.get(11)?,
    })
}

/// A date as the instant its day starts in UTC, as the event table keeps all-day events.
fn midnight(date: Date) -> i64 {
    date.to_zoned_datetime(TimeZone::UTC)
        .map_or(0, |z| z.timestamp().as_millisecond())
}

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_mail.sql"),
    include_str!("../migrations/0002_account_server.sql"),
    include_str!("../migrations/0003_remote_content.sql"),
    include_str!("../migrations/0004_addon_storage.sql"),
    include_str!("../migrations/0005_outbox.sql"),
    include_str!("../migrations/0006_account_contracts.sql"),
    include_str!("../migrations/0007_calendar.sql"),
    include_str!("../migrations/0008_tasks.sql"),
];

/// A message being written. `message` is the core's JSON; the cache does not read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: String,
    pub account: AccountId,
    pub message: String,
    /// Its copy on the server, if one was saved.
    pub remote_id: Option<String>,
    /// The server's copy is the latest version.
    pub saved: bool,
    pub updated_at_ms: i64,
}

/// A change or message waiting for the server. `payload` is the core's JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub id: i64,
    pub account: AccountId,
    pub kind: String,
    pub payload: String,
    pub attempts: u32,
    pub error: Option<String>,
    /// The server refused it; it waits for the user instead of being retried.
    pub failed: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("the cache has schema version {found}, newer than this build's {supported}")]
    NewerSchema { found: usize, supported: usize },
    #[error("cannot replace the cache file: {0}")]
    Io(String),
    #[error("{0}")]
    TooLarge(String),
}

pub struct Cache {
    conn: Connection,
}

impl Cache {
    /// Opens the cache at `path`, encrypted with `key`. A cache from before encryption is
    /// encrypted in place; one that `key` cannot open, because the key was lost, is
    /// replaced by an empty cache, which syncs again.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self, Error> {
        let key = format!("x'{}'", hex(key));
        let conn = match open_encrypted(path, &key) {
            Ok(conn) => conn,
            Err(_) if readable(Connection::open(path)?).is_ok() => {
                encrypt(path, &key)?;
                open_encrypted(path, &key)?
            }
            Err(_) => {
                remove(path)?;
                open_encrypted(path, &key)?
            }
        };
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, Error> {
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn schema_version(&self) -> Result<usize, Error> {
        schema_version(&self.conn)
    }

    /// Stores the account. Contracts it newly offers start as the account says; the
    /// user's choice for the others stays.
    pub fn upsert_account(&mut self, account: &Account) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO account (id, provider, remote_id, name, server) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET
                provider = excluded.provider, remote_id = excluded.remote_id,
                name = excluded.name, server = excluded.server",
            params![
                account.id.0,
                account.provider,
                account.remote_id,
                account.name,
                account.server
            ],
        )?;
        let chosen = contracts(&tx, &account.id)?;
        tx.execute(
            "DELETE FROM account_contract WHERE account = ?1",
            [&account.id.0],
        )?;
        for contract in &account.contracts {
            let enabled = chosen
                .iter()
                .find(|c| c.name == contract.name)
                .map_or(contract.enabled, |c| c.enabled);
            tx.execute(
                "INSERT INTO account_contract (account, contract, enabled) VALUES (?1, ?2, ?3)",
                params![account.id.0, contract.name, enabled],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn accounts(&self) -> Result<Vec<Account>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, provider, remote_id, name, server FROM account ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(Account {
                id: AccountId(row.get(0)?),
                provider: row.get(1)?,
                remote_id: row.get(2)?,
                name: row.get(3)?,
                server: row.get(4)?,
                contracts: Vec::new(),
            })
        })?;
        let mut accounts: Vec<Account> = rows.collect::<Result<_, _>>()?;
        for account in &mut accounts {
            account.contracts = contracts(&self.conn, &account.id)?;
        }
        Ok(accounts)
    }

    /// Switches one of the contracts an account offers on or off; false if it offers none
    /// by that name.
    pub fn set_contract(
        &self,
        account: &AccountId,
        contract: &str,
        enabled: bool,
    ) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE account_contract SET enabled = ?3 WHERE account = ?1 AND contract = ?2",
            params![account.0, contract, enabled],
        )?;
        Ok(changed == 1)
    }

    /// Removes the account and everything cached for it.
    pub fn remove_account(&self, account: &AccountId) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM account WHERE id = ?1", [&account.0])?;
        Ok(())
    }

    pub fn allow_remote_content(&self, account: &AccountId, sender: &str) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO remote_content_sender (account, email) VALUES (?1, ?2)",
            params![account.0, sender],
        )?;
        Ok(())
    }

    pub fn remote_content_allowed(&self, account: &AccountId, sender: &str) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM remote_content_sender WHERE account = ?1 AND email = ?2)",
            params![account.0, sender],
            |row| row.get(0),
        )?)
    }

    pub fn addon_value(&self, addon: &str, key: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM addon_storage WHERE addon = ?1 AND key = ?2",
                params![addon, key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Stores `value` under `key`, or removes the key when `value` is `None`.
    pub fn set_addon_value(
        &self,
        addon: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), Error> {
        match value {
            Some(value) => self.conn.execute(
                "INSERT INTO addon_storage (addon, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (addon, key) DO UPDATE SET value = excluded.value",
                params![addon, key, value],
            )?,
            None => self.conn.execute(
                "DELETE FROM addon_storage WHERE addon = ?1 AND key = ?2",
                params![addon, key],
            )?,
        };
        Ok(())
    }

    /// Forgets every key an add-on stored.
    pub fn remove_addon_values(&self, addon: &str) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM addon_storage WHERE addon = ?1", [addon])?;
        Ok(())
    }

    /// How many keys an add-on stores, and their values' total length in bytes.
    pub fn addon_usage(&self, addon: &str) -> Result<(u64, u64), Error> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(LENGTH(CAST(value AS BLOB))), 0)
             FROM addon_storage WHERE addon = ?1",
            [addon],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn put_draft(&self, draft: &Draft) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO draft (id, account, message, remote_id, saved, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (account, id) DO UPDATE SET message = excluded.message,
                remote_id = excluded.remote_id, saved = excluded.saved,
                updated_at_ms = excluded.updated_at_ms",
            params![
                draft.id,
                draft.account.0,
                draft.message,
                draft.remote_id,
                draft.saved,
                draft.updated_at_ms
            ],
        )?;
        Ok(())
    }

    /// The account's drafts, most recently changed first.
    pub fn drafts(&self, account: &AccountId) -> Result<Vec<Draft>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT id, account, message, remote_id, saved, updated_at_ms FROM draft
             WHERE account = ?1 ORDER BY updated_at_ms DESC",
        )?;
        let rows = statement.query_map([&account.0], |row| {
            Ok(Draft {
                id: row.get(0)?,
                account: AccountId(row.get(1)?),
                message: row.get(2)?,
                remote_id: row.get(3)?,
                saved: row.get(4)?,
                updated_at_ms: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn draft(&self, account: &AccountId, id: &str) -> Result<Option<Draft>, Error> {
        Ok(self.drafts(account)?.into_iter().find(|d| d.id == id))
    }

    /// Records the server copy of a draft, unless the draft changed since `updated_at_ms`.
    pub fn draft_saved(
        &self,
        account: &AccountId,
        id: &str,
        updated_at_ms: i64,
        remote_id: &str,
    ) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE draft SET remote_id = ?4, saved = updated_at_ms = ?3
             WHERE account = ?1 AND id = ?2",
            params![account.0, id, updated_at_ms, remote_id],
        )?;
        Ok(())
    }

    pub fn remove_draft(&self, account: &AccountId, id: &str) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM draft WHERE account = ?1 AND id = ?2",
            params![account.0, id],
        )?;
        Ok(())
    }

    pub fn enqueue(&self, account: &AccountId, kind: &str, payload: &str) -> Result<i64, Error> {
        self.conn.execute(
            "INSERT INTO outbox (account, kind, payload) VALUES (?1, ?2, ?3)",
            params![account.0, kind, payload],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Everything waiting for the account's server, oldest first, failed entries included.
    pub fn outbox(&self, account: &AccountId) -> Result<Vec<Queued>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT id, account, kind, payload, attempts, error, failed FROM outbox
             WHERE account = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map([&account.0], |row| {
            Ok(Queued {
                id: row.get(0)?,
                account: AccountId(row.get(1)?),
                kind: row.get(2)?,
                payload: row.get(3)?,
                attempts: row.get(4)?,
                error: row.get(5)?,
                failed: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn dequeue(&self, id: i64) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Counts a failed attempt; `failed` stops retries until [`Cache::retry`].
    pub fn attempt_failed(&self, id: i64, error: &str, failed: bool) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE outbox SET attempts = attempts + 1, error = ?2, failed = ?3 WHERE id = ?1",
            params![id, error, failed],
        )?;
        Ok(())
    }

    pub fn retry(&self, id: i64) -> Result<(), Error> {
        self.conn
            .execute("UPDATE outbox SET failed = 0 WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn sync_state(
        &self,
        account: &AccountId,
        collection: &str,
    ) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT state FROM sync_state WHERE account = ?1 AND collection = ?2",
                params![account.0, collection],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_sync_state(
        &self,
        account: &AccountId,
        collection: &str,
        state: &str,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO sync_state (account, collection, state) VALUES (?1, ?2, ?3)
             ON CONFLICT (account, collection) DO UPDATE SET state = excluded.state",
            params![account.0, collection, state],
        )?;
        Ok(())
    }

    pub fn remove_sync_state(&self, account: &AccountId, collection: &str) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM sync_state WHERE account = ?1 AND collection = ?2",
            params![account.0, collection],
        )?;
        Ok(())
    }

    pub fn upsert_mailboxes(&mut self, mailboxes: &[Mailbox]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for m in mailboxes {
            tx.execute(
                "INSERT INTO mailbox
                    (account, remote_id, name, parent, role, sort_order, total, unread)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (account, remote_id) DO UPDATE SET
                    name = excluded.name, parent = excluded.parent, role = excluded.role,
                    sort_order = excluded.sort_order, total = excluded.total,
                    unread = excluded.unread",
                params![
                    m.account.0,
                    m.remote_id,
                    m.name,
                    m.parent,
                    m.role.map(role_name),
                    m.sort_order,
                    m.total,
                    m.unread
                ],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// Shifts a mailbox's counts by a local change until the next sync brings the server's.
    pub fn adjust_counts(
        &mut self,
        account: &AccountId,
        mailbox: &str,
        total: i64,
        unread: i64,
    ) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE mailbox SET total = MAX(total + ?3, 0), unread = MAX(unread + ?4, 0)
             WHERE account = ?1 AND remote_id = ?2",
            params![account.0, mailbox, total, unread],
        )?;
        Ok(())
    }

    pub fn mailboxes(&self, account: &AccountId) -> Result<Vec<Mailbox>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT remote_id, name, parent, role, sort_order, total, unread FROM mailbox
             WHERE account = ?1 ORDER BY sort_order, name",
        )?;
        let rows = stmt.query_map([&account.0], |row| {
            Ok(Mailbox {
                account: account.clone(),
                remote_id: row.get(0)?,
                name: row.get(1)?,
                parent: row.get(2)?,
                role: role(row, 3)?,
                sort_order: row.get(4)?,
                total: row.get(5)?,
                unread: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_mailboxes(&mut self, account: &AccountId, ids: &[String]) -> Result<(), Error> {
        self.remove(
            account,
            "DELETE FROM mailbox WHERE account = ?1 AND remote_id = ?2",
            ids,
        )
    }

    /// Makes `calendars` the account's complete set, dropping the events of any other.
    pub fn replace_calendars(
        &mut self,
        account: &AccountId,
        calendars: &[Calendar],
    ) -> Result<(), Error> {
        let gone: Vec<String> = self
            .calendars(account)?
            .into_iter()
            .map(|c| c.remote_id)
            .filter(|cached| !calendars.iter().any(|c| &c.remote_id == cached))
            .collect();
        let tx = self.conn.transaction()?;
        for id in &gone {
            tx.execute(
                "DELETE FROM calendar WHERE account = ?1 AND remote_id = ?2",
                params![account.0, id],
            )?;
            tx.execute(
                "DELETE FROM event WHERE account = ?1 AND calendar = ?2",
                params![account.0, id],
            )?;
        }
        for c in calendars {
            tx.execute(
                "INSERT INTO calendar (account, remote_id, name, color, is_default, read_only)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (account, remote_id) DO UPDATE SET
                    name = excluded.name, color = excluded.color,
                    is_default = excluded.is_default, read_only = excluded.read_only",
                params![
                    account.0,
                    c.remote_id,
                    c.name,
                    c.color,
                    c.is_default,
                    c.read_only
                ],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn calendars(&self, account: &AccountId) -> Result<Vec<Calendar>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT remote_id, name, color, is_default, read_only FROM calendar
             WHERE account = ?1 ORDER BY is_default DESC, name",
        )?;
        let rows = statement.query_map([&account.0], |row| {
            Ok(Calendar {
                account: account.clone(),
                remote_id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                is_default: row.get(3)?,
                read_only: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn upsert_events(&mut self, events: &[Event]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for e in events {
            let (all_day, start, end) = match e.time {
                EventTime::AllDay { start, end } => (true, midnight(start), midnight(end)),
                EventTime::Timed { start, end } => {
                    (false, start.as_millisecond(), end.as_millisecond())
                }
            };
            tx.execute(
                "INSERT OR REPLACE INTO event (account, remote_id, calendar, series, title,
                    location, description, all_day, start_ms, end_ms, time_zone, busy)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    e.account.0,
                    e.remote_id,
                    e.calendar,
                    e.series,
                    e.title,
                    e.location,
                    e.description,
                    all_day,
                    start,
                    end,
                    e.time_zone,
                    e.busy
                ],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn remove_events(&mut self, account: &AccountId, ids: &[String]) -> Result<(), Error> {
        self.remove(
            account,
            "DELETE FROM event WHERE account = ?1 AND remote_id = ?2",
            ids,
        )
    }

    /// Removes every cached event of an account, before a full resync.
    pub fn remove_all_events(&self, account: &AccountId) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM event WHERE account = ?1", [&account.0])?;
        Ok(())
    }

    pub fn event(&self, account: &AccountId, id: &str) -> Result<Option<Event>, Error> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {EVENT_COLUMNS} FROM event WHERE account = ?1 AND remote_id = ?2"),
                params![account.0, id],
                event_row,
            )
            .optional()?)
    }

    /// The events of an account that overlap `from` to `to`, earliest first. All-day
    /// events count from midnight UTC with a day's margin: the view places them by date.
    pub fn events_between(
        &self,
        account: &AccountId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Event>, Error> {
        const DAY: i64 = 86_400_000;
        let mut statement = self.conn.prepare(&format!(
            "SELECT {EVENT_COLUMNS} FROM event WHERE account = ?1
               AND start_ms < ?3 + all_day * {DAY} AND end_ms > ?2 - all_day * {DAY}
             ORDER BY start_ms, remote_id"
        ))?;
        let rows = statement.query_map(
            params![account.0, from.as_millisecond(), to.as_millisecond()],
            event_row,
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps exactly `lists` for the account, dropping the tasks of every other list.
    pub fn replace_task_lists(
        &mut self,
        account: &AccountId,
        lists: &[TaskList],
    ) -> Result<(), Error> {
        let gone: Vec<String> = self
            .task_lists(account)?
            .into_iter()
            .map(|l| l.remote_id)
            .filter(|cached| !lists.iter().any(|l| &l.remote_id == cached))
            .collect();
        let tx = self.conn.transaction()?;
        for id in &gone {
            tx.execute(
                "DELETE FROM task_list WHERE account = ?1 AND remote_id = ?2",
                params![account.0, id],
            )?;
            tx.execute(
                "DELETE FROM task WHERE account = ?1 AND list = ?2",
                params![account.0, id],
            )?;
        }
        for l in lists {
            tx.execute(
                "INSERT INTO task_list (account, remote_id, name, is_default) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (account, remote_id) DO UPDATE SET
                    name = excluded.name, is_default = excluded.is_default",
                params![account.0, l.remote_id, l.name, l.is_default],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn task_lists(&self, account: &AccountId) -> Result<Vec<TaskList>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT remote_id, name, is_default FROM task_list
             WHERE account = ?1 ORDER BY is_default DESC, name",
        )?;
        let rows = statement.query_map([&account.0], |row| {
            Ok(TaskList {
                account: account.clone(),
                remote_id: row.get(0)?,
                name: row.get(1)?,
                is_default: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn upsert_tasks(&mut self, tasks: &[Task]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for t in tasks {
            tx.execute(
                "INSERT OR REPLACE INTO task (account, remote_id, list, title, notes, due, done, important)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    t.account.0,
                    t.remote_id,
                    t.list,
                    t.title,
                    t.notes,
                    t.due.map(|d| d.to_string()),
                    t.done,
                    t.important
                ],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn remove_tasks(&mut self, account: &AccountId, ids: &[String]) -> Result<(), Error> {
        self.remove(
            account,
            "DELETE FROM task WHERE account = ?1 AND remote_id = ?2",
            ids,
        )
    }

    /// Removes every cached task of an account, before a full resync.
    pub fn remove_all_tasks(&self, account: &AccountId) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM task WHERE account = ?1", [&account.0])?;
        Ok(())
    }

    pub fn task(&self, account: &AccountId, id: &str) -> Result<Option<Task>, Error> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {TASK_COLUMNS} FROM task WHERE account = ?1 AND remote_id = ?2"),
                params![account.0, id],
                task_row,
            )
            .optional()?)
    }

    /// An account's tasks, open ones first, each by due day (none last), then title.
    pub fn tasks(&self, account: &AccountId, include_done: bool) -> Result<Vec<Task>, Error> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {TASK_COLUMNS} FROM task WHERE account = ?1 AND (?2 OR NOT done)
             ORDER BY done, due IS NULL, due, title, remote_id"
        ))?;
        let rows = statement.query_map(params![account.0, include_done], task_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn upsert_emails(&mut self, emails: &[Email]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for e in emails {
            upsert_email(&tx, e)?;
        }
        Ok(tx.commit()?)
    }

    /// Removes every cached email of an account, before a full resync.
    pub fn remove_all_emails(&self, account: &AccountId) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM email WHERE account = ?1", [&account.0])?;
        Ok(())
    }

    /// Removes emails with their mailbox memberships, addresses and attachments.
    pub fn remove_emails(&mut self, account: &AccountId, ids: &[String]) -> Result<(), Error> {
        self.remove(
            account,
            "DELETE FROM email WHERE account = ?1 AND remote_id = ?2",
            ids,
        )
    }

    pub fn email(&self, account: &AccountId, id: &str) -> Result<Option<Email>, Error> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {EMAIL_COLUMNS} FROM email WHERE account = ?1 AND remote_id = ?2"),
                params![account.0, id],
                |row| email_row(account, row),
            )
            .optional()?;
        row.map(|email| self.complete(email)).transpose()
    }

    /// One page of a mailbox, newest first.
    pub fn emails_in_mailbox(
        &self,
        account: &AccountId,
        mailbox: &str,
        offset: u64,
        limit: u64,
    ) -> Result<Vec<Email>, Error> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {EMAIL_COLUMNS} FROM email
             JOIN email_mailbox m ON m.account = email.account AND m.email = email.remote_id
             WHERE email.account = ?1 AND m.mailbox = ?2
             ORDER BY received_at_ms DESC, remote_id LIMIT ?3 OFFSET ?4"
        ))?;
        let rows = stmt.query_map(params![account.0, mailbox, limit, offset], |row| {
            email_row(account, row)
        })?;
        rows.map(|email| self.complete(email?)).collect()
    }

    /// Replaces the attachments cached for an email.
    pub fn set_attachments(
        &mut self,
        account: &AccountId,
        email: &str,
        attachments: &[Attachment],
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM attachment WHERE account = ?1 AND email = ?2",
            params![account.0, email],
        )?;
        for (position, a) in attachments.iter().enumerate() {
            tx.execute(
                "INSERT INTO attachment
                    (account, email, position, remote_id, name, media_type, size, inline)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    account.0,
                    email,
                    position,
                    a.remote_id,
                    a.name,
                    a.media_type,
                    a.size,
                    a.inline
                ],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn attachments(&self, account: &AccountId, email: &str) -> Result<Vec<Attachment>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT remote_id, name, media_type, size, inline FROM attachment
             WHERE account = ?1 AND email = ?2 ORDER BY position",
        )?;
        let rows = stmt.query_map(params![account.0, email], |row| {
            Ok(Attachment {
                remote_id: row.get(0)?,
                name: row.get(1)?,
                media_type: row.get(2)?,
                size: row.get(3)?,
                inline: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Stores a thread; a thread without emails is removed.
    pub fn upsert_thread(&mut self, thread: &Thread) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM thread_email WHERE account = ?1 AND thread = ?2",
            params![thread.account.0, thread.remote_id],
        )?;
        for (position, email) in thread.emails.iter().enumerate() {
            tx.execute(
                "INSERT INTO thread_email (account, thread, position, email)
                 VALUES (?1, ?2, ?3, ?4)",
                params![thread.account.0, thread.remote_id, position, email],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn thread(&self, account: &AccountId, id: &str) -> Result<Option<Thread>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT email FROM thread_email WHERE account = ?1 AND thread = ?2 ORDER BY position",
        )?;
        let emails = stmt
            .query_map(params![account.0, id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok((!emails.is_empty()).then(|| Thread {
            account: account.clone(),
            remote_id: id.to_owned(),
            emails,
        }))
    }

    fn remove(&mut self, account: &AccountId, sql: &str, ids: &[String]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(sql, params![account.0, id])?;
        }
        Ok(tx.commit()?)
    }

    /// Fills in the mailboxes and addresses an email row does not carry.
    fn complete(&self, mut email: Email) -> Result<Email, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT mailbox FROM email_mailbox WHERE account = ?1 AND email = ?2 ORDER BY mailbox",
        )?;
        email.mailboxes = stmt
            .query_map(params![email.account.0, email.remote_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;

        let mut stmt = self.conn.prepare_cached(
            "SELECT field, name, address FROM email_address
             WHERE account = ?1 AND email = ?2 ORDER BY field, position",
        )?;
        let rows = stmt.query_map(params![email.account.0, email.remote_id], |row| {
            let field: String = row.get(0)?;
            let address = Address {
                name: row.get(1)?,
                email: row.get(2)?,
            };
            Ok((field, address))
        })?;
        for row in rows {
            let (field, address) = row?;
            match field.as_str() {
                "from" => email.from.push(address),
                _ => email.to.push(address),
            }
        }
        Ok(email)
    }
}

fn open_encrypted(path: &Path, key: &str) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "key", key)?;
    readable(conn)
}

/// The connection, if its database can be read: a wrong key fails here, not on open.
fn readable(conn: Connection) -> rusqlite::Result<Connection> {
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
    Ok(conn)
}

/// Copies a plain cache into an encrypted file, then puts that in its place.
fn encrypt(path: &Path, key: &str) -> Result<(), Error> {
    let encrypted = path.with_extension("encrypting");
    remove(&encrypted)?;
    let plain = Connection::open(path)?;
    let version = schema_version(&plain)?;
    plain.execute(
        "ATTACH DATABASE ?1 AS encrypted KEY ?2",
        params![encrypted.to_string_lossy(), key],
    )?;
    plain.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
    plain.pragma_update(Some("encrypted"), "user_version", version)?;
    plain.execute_batch("DETACH DATABASE encrypted")?;
    plain.close().map_err(|(_, e)| e)?;
    remove(path)?;
    std::fs::rename(&encrypted, path).map_err(io)?;
    Ok(())
}

/// Deletes a database with its write-ahead log, which would otherwise apply to the next.
fn remove(path: &Path) -> Result<(), Error> {
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
            _ => {}
        }
    }
    Ok(())
}

fn io(error: std::io::Error) -> Error {
    Error::Io(error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn schema_version(conn: &Connection) -> Result<usize, Error> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version).unwrap_or(usize::MAX))
}

fn migrate(conn: &mut Connection) -> Result<(), Error> {
    let found = schema_version(conn)?;
    if found > MIGRATIONS.len() {
        return Err(Error::NewerSchema {
            found,
            supported: MIGRATIONS.len(),
        });
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(found) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index + 1)?;
        tx.commit()?;
    }
    Ok(())
}

const EMAIL_COLUMNS: &str = "email.remote_id, thread, seen, flagged, answered, draft, subject,
    received_at_ms, preview, size, has_attachment";

fn email_row(account: &AccountId, row: &Row) -> rusqlite::Result<Email> {
    let received_at_ms: i64 = row.get(7)?;
    Ok(Email {
        account: account.clone(),
        remote_id: row.get(0)?,
        thread: row.get(1)?,
        mailboxes: Vec::new(),
        flags: Flags {
            seen: row.get(2)?,
            flagged: row.get(3)?,
            answered: row.get(4)?,
            draft: row.get(5)?,
        },
        from: Vec::new(),
        to: Vec::new(),
        subject: row.get(6)?,
        received_at: Timestamp::from_millisecond(received_at_ms)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(7, Type::Integer, e.into()))?,
        preview: row.get(8)?,
        size: row.get(9)?,
        has_attachment: row.get(10)?,
    })
}

fn upsert_email(tx: &Transaction, e: &Email) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO email
            (account, remote_id, thread, seen, flagged, answered, draft, subject,
             received_at_ms, preview, size, has_attachment)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (account, remote_id) DO UPDATE SET
            thread = excluded.thread, seen = excluded.seen, flagged = excluded.flagged,
            answered = excluded.answered, draft = excluded.draft, subject = excluded.subject,
            received_at_ms = excluded.received_at_ms, preview = excluded.preview,
            size = excluded.size, has_attachment = excluded.has_attachment",
        params![
            e.account.0,
            e.remote_id,
            e.thread,
            e.flags.seen,
            e.flags.flagged,
            e.flags.answered,
            e.flags.draft,
            e.subject,
            e.received_at.as_millisecond(),
            e.preview,
            e.size,
            e.has_attachment
        ],
    )?;

    let key = params![e.account.0, e.remote_id];
    tx.execute(
        "DELETE FROM email_mailbox WHERE account = ?1 AND email = ?2",
        key,
    )?;
    tx.execute(
        "DELETE FROM email_address WHERE account = ?1 AND email = ?2",
        key,
    )?;
    for mailbox in &e.mailboxes {
        tx.execute(
            "INSERT INTO email_mailbox (account, email, mailbox) VALUES (?1, ?2, ?3)",
            params![e.account.0, e.remote_id, mailbox],
        )?;
    }
    for (field, list) in [("from", &e.from), ("to", &e.to)] {
        for (position, a) in list.iter().enumerate() {
            tx.execute(
                "INSERT INTO email_address (account, email, field, position, name, address)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![e.account.0, e.remote_id, field, position, a.name, a.email],
            )?;
        }
    }
    Ok(())
}

fn contracts(conn: &Connection, account: &AccountId) -> rusqlite::Result<Vec<Contract>> {
    conn.prepare(
        "SELECT contract, enabled FROM account_contract WHERE account = ?1 ORDER BY contract",
    )?
    .query_map([&account.0], |row| {
        Ok(Contract {
            name: row.get(0)?,
            enabled: row.get(1)?,
        })
    })?
    .collect()
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Inbox => "inbox",
        Role::Archive => "archive",
        Role::Drafts => "drafts",
        Role::Sent => "sent",
        Role::Junk => "junk",
        Role::Trash => "trash",
    }
}

fn role(row: &Row, index: usize) -> rusqlite::Result<Option<Role>> {
    let Some(name) = row.get_ref(index)?.as_str_or_null()? else {
        return Ok(None);
    };
    let role = match name {
        "inbox" => Role::Inbox,
        "archive" => Role::Archive,
        "drafts" => Role::Drafts,
        "sent" => Role::Sent,
        "junk" => Role::Junk,
        "trash" => Role::Trash,
        other => return Err(unknown(index, "role", other)),
    };
    Ok(Some(role))
}

fn unknown(index: usize, what: &str, value: &str) -> rusqlite::Error {
    let message = format!("unknown {what} {value:?}");
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, message.into())
}

#[cfg(test)]
mod tests;

const TASK_COLUMNS: &str = "account, remote_id, list, title, notes, due, done, important";

fn task_row(row: &Row) -> rusqlite::Result<Task> {
    let due: Option<String> = row.get(5)?;
    let due = due
        .map(|d| {
            d.parse()
                .map_err(|e| rusqlite::Error::FromSqlConversionFailure(5, Type::Text, Box::new(e)))
        })
        .transpose()?;
    Ok(Task {
        account: AccountId(row.get(0)?),
        remote_id: row.get(1)?,
        list: row.get(2)?,
        title: row.get(3)?,
        notes: row.get(4)?,
        due,
        done: row.get(6)?,
        important: row.get(7)?,
    })
}
