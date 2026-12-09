//! The task functions add-on views call through the SDK. Writes go to the provider
//! first and resync, as calendars do.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use stillpost_model::{Account, AccountId, Date, Task, TaskList};

use crate::addons::tasks;
use crate::http::Transport;
use crate::{Core, Error};

const TASKS: &str = "tasks.store";

impl<T: Transport> Core<T> {
    pub(crate) async fn tasks_call(&self, method: &str, params: Value) -> Result<Value, Error> {
        let invalid = |e: serde_json::Error| Error::InvalidParams(format!("{method}: {e}"));
        match method {
            "tasks.lists" => {
                let mut views = Vec::new();
                for account in self.task_accounts()? {
                    let lists = self.cache().task_lists(&account.id)?;
                    views.extend(lists.into_iter().map(TaskListView::from));
                }
                Ok(to_value(views))
            }
            "tasks.tasks" => {
                let query: Query = serde_json::from_value(params).map_err(invalid)?;
                let mut views = Vec::new();
                for account in self.task_accounts()? {
                    let found = self.cache().tasks(&account.id, query.include_done)?;
                    views.extend(found.into_iter().map(TaskView::from));
                }
                Ok(to_value(views))
            }
            "tasks.create" => {
                let params: Create = serde_json::from_value(params).map_err(invalid)?;
                let account = self.task_account(&params.account)?;
                let details = params.task.into_wit(None)?;
                let mut provider = self.start_tasks(&account).await?;
                let id = provider.create(&details).await?;
                self.sync_tasks(&account).await?;
                Ok(serde_json::json!({ "id": id }))
            }
            "tasks.update" => {
                let params: Update = serde_json::from_value(params).map_err(invalid)?;
                let account = self.task_account(&params.account)?;
                let list = self.list_of(&account.id, &params.id)?;
                let details = params.task.into_wit(Some(&list))?;
                let mut provider = self.start_tasks(&account).await?;
                provider.update(&list, &params.id, &details).await?;
                self.sync_tasks(&account).await?;
                Ok(Value::Null)
            }
            "tasks.remove" => {
                let params: Remove = serde_json::from_value(params).map_err(invalid)?;
                let account = self.task_account(&params.account)?;
                let list = self.list_of(&account.id, &params.id)?;
                let mut provider = self.start_tasks(&account).await?;
                provider.remove(&list, &params.id).await?;
                self.sync_tasks(&account).await?;
                Ok(Value::Null)
            }
            _ => Err(Error::UnknownMethod(method.to_owned())),
        }
    }

    async fn start_tasks(
        &self,
        account: &Account,
    ) -> Result<crate::addons::TasksInstance<T>, Error> {
        self.provider(&account.provider)?
            .start_tasks(self.http.clone(), account)
            .await
    }

    /// The list a cached task is in; a task the cache doesn't know cannot be changed.
    fn list_of(&self, account: &AccountId, task: &str) -> Result<String, Error> {
        self.cache()
            .task(account, task)?
            .map(|t| t.list)
            .ok_or_else(|| Error::InvalidParams(format!("no task {task}")))
    }

    fn task_accounts(&self) -> Result<Vec<Account>, Error> {
        Ok(self
            .accounts()?
            .into_iter()
            .filter(|a| a.uses(TASKS))
            .filter(|a| self.provider(&a.provider).is_ok_and(|p| p.serves_tasks()))
            .collect())
    }

    fn task_account(&self, id: &str) -> Result<Account, Error> {
        let account = self.account(&AccountId(id.to_owned()))?;
        if !account.uses(TASKS) || !self.provider(&account.provider)?.serves_tasks() {
            return Err(Error::InvalidParams(format!("{id} has no tasks in use")));
        }
        Ok(account)
    }
}

fn to_value<V: Serialize>(views: Vec<V>) -> Value {
    serde_json::to_value(views).expect("views always serialize")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskListView {
    account: String,
    id: String,
    name: String,
    is_default: bool,
}

impl From<TaskList> for TaskListView {
    fn from(l: TaskList) -> Self {
        Self {
            account: l.account.0,
            id: l.remote_id,
            name: l.name,
            is_default: l.is_default,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskView {
    account: String,
    id: String,
    list: String,
    title: String,
    notes: String,
    due: Option<String>,
    done: bool,
    important: bool,
}

impl From<Task> for TaskView {
    fn from(t: Task) -> Self {
        Self {
            account: t.account.0,
            id: t.remote_id,
            list: t.list,
            title: t.title,
            notes: t.notes,
            due: t.due.map(|d| d.to_string()),
            done: t.done,
            important: t.important,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
struct Query {
    include_done: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Details {
    /// Only when creating; a task stays in its list.
    list: Option<String>,
    title: String,
    #[serde(default)]
    notes: String,
    due: Option<String>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    important: bool,
    time_zone: Option<String>,
}

impl Details {
    fn into_wit(self, list: Option<&str>) -> Result<tasks::Details, Error> {
        let invalid = |what: &str| Error::InvalidParams(format!("task: {what}"));
        let list = match list {
            Some(list) => list.to_owned(),
            None => self
                .list
                .ok_or_else(|| invalid("a new task needs a list"))?,
        };
        if let Some(due) = &self.due {
            due.parse::<Date>()
                .map_err(|_| invalid("a due day such as 2026-12-24"))?;
        }
        Ok(tasks::Details {
            list_id: list,
            title: self.title,
            notes: self.notes,
            due: self.due,
            done: self.done,
            important: self.important,
            time_zone: self.time_zone,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    account: String,
    task: Details,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    account: String,
    id: String,
    task: Details,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    account: String,
    id: String,
}
