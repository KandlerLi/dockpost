//! One SQLite database per add-on, for the SQL the add-on sends. It reaches nothing
//! but its own file: no other database, no pragmas, bounded in size, time and results.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::hooks::{AuthAction, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, ToSql, params_from_iter};

use crate::{Error, hex, open_encrypted, readable, remove};

/// 4 KiB pages: 100 MiB.
const MAX_PAGES: u32 = 25_600;
const MAX_ROWS: usize = 10_000;
const MAX_RESULT_BYTES: usize = 16 << 20;
const MAX_TIME: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Value::Null => ValueRef::Null,
            Value::Integer(i) => ValueRef::Integer(*i),
            Value::Real(r) => ValueRef::Real(*r),
            Value::Text(t) => ValueRef::Text(t.as_bytes()),
            Value::Blob(b) => ValueRef::Blob(b),
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

pub struct AddonDatabase {
    conn: Connection,
    deadline: Arc<Mutex<Instant>>,
}

impl AddonDatabase {
    /// The add-on's database at `path`, encrypted with `key`; one the key cannot open
    /// starts empty, as the mail cache does.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self, Error> {
        let key = format!("x'{}'", hex(key));
        let conn = match open_encrypted(path, &key) {
            Ok(conn) => conn,
            Err(_) => {
                remove(path)?;
                open_encrypted(path, &key)?
            }
        };
        Self::guard(conn)
    }

    /// For tests: a database that lives as long as this value.
    pub fn open_in_memory() -> Result<Self, Error> {
        Self::guard(readable(Connection::open_in_memory()?)?)
    }

    fn guard(mut conn: Connection) -> Result<Self, Error> {
        conn.pragma_update(None, "max_page_count", MAX_PAGES)?;
        conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
        conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_RESULT_BYTES as i32)?;
        conn.authorizer(Some(
            |context: rusqlite::hooks::AuthContext<'_>| match context.action {
                AuthAction::Attach { .. }
                | AuthAction::Detach { .. }
                | AuthAction::Pragma { .. } => Authorization::Deny,
                AuthAction::Function { function_name }
                    if function_name.starts_with("sqlcipher") =>
                {
                    Authorization::Deny
                }
                _ => Authorization::Allow,
            },
        ))?;
        let deadline = Arc::new(Mutex::new(Instant::now()));
        let watched = Arc::clone(&deadline);
        conn.progress_handler(
            10_000,
            Some(move || Instant::now() > *watched.lock().unwrap_or_else(PoisonError::into_inner)),
        )?;
        Ok(Self { conn, deadline })
    }

    /// Runs one statement and returns how many rows it changed.
    pub fn execute(&self, sql: &str, params: &[Value]) -> Result<u64, Error> {
        self.start();
        let changed = self.conn.execute(sql, params_from_iter(params))?;
        Ok(changed as u64)
    }

    /// Runs one statement and returns its rows, up to a bound.
    pub fn query(&self, sql: &str, params: &[Value]) -> Result<Rows, Error> {
        self.start();
        let mut statement = self.conn.prepare(sql)?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let width = columns.len();
        let mut rows = statement.query(params_from_iter(params))?;
        let mut out = Rows {
            columns,
            rows: Vec::new(),
        };
        let mut bytes = 0;
        while let Some(row) = rows.next()? {
            if out.rows.len() == MAX_ROWS || bytes > MAX_RESULT_BYTES {
                return Err(Error::TooLarge(format!(
                    "a query may return at most {MAX_ROWS} rows and {} MiB",
                    MAX_RESULT_BYTES >> 20
                )));
            }
            let mut values = Vec::with_capacity(width);
            for i in 0..width {
                let value = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(i) => Value::Integer(i),
                    ValueRef::Real(r) => Value::Real(r),
                    ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                    ValueRef::Blob(b) => Value::Blob(b.to_vec()),
                };
                bytes += match &value {
                    Value::Text(t) => t.len(),
                    Value::Blob(b) => b.len(),
                    _ => 8,
                };
                values.push(value);
            }
            out.rows.push(values);
        }
        Ok(out)
    }

    fn start(&self) {
        *self.deadline.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now() + MAX_TIME;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> AddonDatabase {
        AddonDatabase::open_in_memory().unwrap()
    }

    #[test]
    fn an_add_on_keeps_its_own_tables() {
        let db = db();
        db.execute("CREATE TABLE note (id INTEGER PRIMARY KEY, text TEXT)", &[])
            .unwrap();
        db.execute(
            "INSERT INTO note (text) VALUES (?1)",
            &[Value::Text("hello".into())],
        )
        .unwrap();

        let rows = db.query("SELECT id, text FROM note", &[]).unwrap();

        assert_eq!(rows.columns, ["id", "text"]);
        assert_eq!(
            rows.rows,
            [vec![Value::Integer(1), Value::Text("hello".into())]]
        );
    }

    #[test]
    fn an_add_on_reaches_no_other_file_and_changes_no_setting() {
        let dir = std::env::temp_dir().join(format!("stillpost-addon-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let other = dir.join("other.db");
        let db = db();

        for sql in [
            format!("ATTACH DATABASE '{}' AS other", other.display()),
            format!("VACUUM INTO '{}'", other.display()),
            "PRAGMA max_page_count = 1000000".to_owned(),
            "PRAGMA key = 'x'".to_owned(),
            "SELECT sqlcipher_export('main')".to_owned(),
            "SELECT load_extension('/tmp/evil')".to_owned(),
        ] {
            assert!(db.execute(&sql, &[]).is_err(), "{sql} was allowed");
            assert!(db.query(&sql, &[]).is_err(), "{sql} was allowed");
        }
        assert!(!other.exists());
    }

    #[test]
    fn a_runaway_query_is_stopped() {
        let db = db();
        let start = Instant::now();

        let endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) \
                       SELECT count(*) FROM n";

        assert!(db.query(endless, &[]).is_err());
        assert!(start.elapsed() < MAX_TIME + Duration::from_secs(5));
    }
}
