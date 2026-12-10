//! Notebook: an example provider add-on. It serves the `tasks.store` contract from the
//! add-on's own SQLite database, so it needs no server: signing in only names the account,
//! and every sync hands the core the whole list. A provider for a real server does the same
//! through the `http` import, and keeps a sync state to send only what changed.

wit_bindgen::generate!({ world: "tasks-provider", path: "../../wit" });

use exports::stillpost::provider::account::{self, SignedIn};
use exports::stillpost::provider::tasks_store::{
    self, Account, Changes, Details, Error, Task, TaskList,
};
use stillpost::provider::database::{self, Value};

struct Notebook;

/// Every account has one list.
const LIST: &str = "notebook";

impl account::Guest for Notebook {
    /// Nothing to check: the account is a page in this add-on's database.
    fn sign_in(server: String) -> Result<SignedIn, account::Error> {
        Ok(SignedIn {
            remote_id: "notebook".to_owned(),
            name: "Notebook".to_owned(),
            server,
            contracts: vec!["tasks.store".to_owned()],
        })
    }
}

fn failed(e: String) -> Error {
    Error::Failed(e)
}

fn text(value: &Value) -> String {
    match value {
        Value::Text(t) => t.clone(),
        _ => String::new(),
    }
}

fn setup(account: &Account) -> Result<(), Error> {
    database::execute(
        "CREATE TABLE IF NOT EXISTS task (account TEXT, id INTEGER PRIMARY KEY, title TEXT, \
         notes TEXT, due TEXT, done INTEGER, important INTEGER)",
        &[],
    )
    .map_err(failed)?;
    let rows = database::query(
        "SELECT count(*) FROM task WHERE account = ?",
        &[Value::Text(account.remote_id.clone())],
    )
    .map_err(failed)?;
    if matches!(rows.rows[0][0], Value::Integer(0)) {
        insert(account, "Welcome to the notebook", false)?;
    }
    Ok(())
}

fn insert(account: &Account, title: &str, important: bool) -> Result<String, Error> {
    database::execute(
        "INSERT INTO task (account, title, notes, due, done, important) VALUES (?, ?, '', NULL, 0, ?)",
        &[
            Value::Text(account.remote_id.clone()),
            Value::Text(title.to_owned()),
            Value::Integer(important.into()),
        ],
    )
    .map_err(failed)?;
    let rows = database::query("SELECT last_insert_rowid()", &[]).map_err(failed)?;
    match rows.rows[0][0] {
        Value::Integer(id) => Ok(id.to_string()),
        _ => Err(failed("no row id".to_owned())),
    }
}

/// The values `details` sets, in the order the UPDATE below names them.
fn values(details: &Details) -> Vec<Value> {
    vec![
        Value::Text(details.title.clone()),
        Value::Text(details.notes.clone()),
        details.due.clone().map_or(Value::Null, Value::Text),
        Value::Integer(details.done.into()),
        Value::Integer(details.important.into()),
    ]
}

impl tasks_store::Guest for Notebook {
    /// Always everything: the list, and every task with `tasks_reset`.
    fn sync(account: Account, _state: Option<String>) -> Result<Changes, Error> {
        setup(&account)?;
        let rows = database::query(
            "SELECT id, title, notes, due, done, important FROM task WHERE account = ?",
            &[Value::Text(account.remote_id.clone())],
        )
        .map_err(failed)?;
        let tasks = rows
            .rows
            .iter()
            .map(|row| Task {
                id: match row[0] {
                    Value::Integer(id) => id.to_string(),
                    _ => String::new(),
                },
                list_id: LIST.to_owned(),
                title: text(&row[1]),
                notes: text(&row[2]),
                due: matches!(row[3], Value::Text(_)).then(|| text(&row[3])),
                done: matches!(row[4], Value::Integer(1)),
                important: matches!(row[5], Value::Integer(1)),
            })
            .collect();
        Ok(Changes {
            lists: vec![TaskList {
                id: LIST.to_owned(),
                name: "Notebook".to_owned(),
                is_default: true,
            }],
            tasks_reset: true,
            tasks,
            removed_tasks: Vec::new(),
            state: None,
            more: false,
        })
    }

    fn create(account: Account, task: Details) -> Result<String, Error> {
        setup(&account)?;
        let id = insert(&account, &task.title, task.important)?;
        Self::update(account, LIST.to_owned(), id.clone(), task)?;
        Ok(id)
    }

    fn update(
        account: Account,
        _list: String,
        task: String,
        details: Details,
    ) -> Result<(), Error> {
        let mut params = values(&details);
        params.push(Value::Text(account.remote_id));
        params.push(Value::Text(task));
        database::execute(
            "UPDATE task SET title = ?, notes = ?, due = ?, done = ?, important = ? \
             WHERE account = ? AND id = CAST(? AS INTEGER)",
            &params,
        )
        .map_err(failed)?;
        Ok(())
    }

    fn remove(account: Account, _list: String, task: String) -> Result<(), Error> {
        database::execute(
            "DELETE FROM task WHERE account = ? AND id = CAST(? AS INTEGER)",
            &[Value::Text(account.remote_id), Value::Text(task)],
        )
        .map_err(failed)?;
        Ok(())
    }
}

export!(Notebook);
