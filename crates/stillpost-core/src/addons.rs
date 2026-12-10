//! The add-on host: runs add-on logic as WebAssembly components
//! ([ADR 3](../../../docs/decisions/0003-wasmtime-component-model-for-add-on-logic.md))
//! and grants each one only what its manifest declares.

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use stillpost_addon::Manifest;
use stillpost_cache::AddonDatabase;
use stillpost_model::{
    Account, AccountId, Address, Calendar, Date, Email, Event, EventTime, Flags, Mailbox, Role,
    Task, TaskList, Timestamp,
};
use url::{Origin, Url};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::http::{Body, HttpRequest, Method, Transport};
use crate::{Credentials, Error, credentials, ensure_secure};

mod bindings {
    wasmtime::component::bindgen!({
        world: "mail-provider",
        path: "../../wit",
        imports: { default: async },
        exports: { default: async },
    });
}

/// Every provider signs in through this world; mail providers add `store` on top.
mod account_bindings {
    wasmtime::component::bindgen!({
        world: "account-provider",
        path: "../../wit",
        imports: { default: async },
        exports: { default: async },
        with: {
            "stillpost:provider/http": super::bindings::stillpost::provider::http,
            "stillpost:provider/database": super::bindings::stillpost::provider::database,
        },
    });
}

/// Calendar providers, built on the same imports.
mod calendar_bindings {
    wasmtime::component::bindgen!({
        world: "calendar-provider",
        path: "../../wit",
        imports: { default: async },
        exports: { default: async },
        with: {
            "stillpost:provider/http": super::bindings::stillpost::provider::http,
            "stillpost:provider/database": super::bindings::stillpost::provider::database,
            "stillpost:provider/types": super::bindings::stillpost::provider::types,
        },
    });
}

/// Task providers, built on the same imports.
mod tasks_bindings {
    wasmtime::component::bindgen!({
        world: "tasks-provider",
        path: "../../wit",
        imports: { default: async },
        exports: { default: async },
        with: {
            "stillpost:provider/http": super::bindings::stillpost::provider::http,
            "stillpost:provider/database": super::bindings::stillpost::provider::database,
            "stillpost:provider/types": super::bindings::stillpost::provider::types,
        },
    });
}

pub(crate) use account_bindings::exports::stillpost::provider::account;
pub(crate) use bindings::exports::stillpost::provider::mail_store as store;
use bindings::stillpost::provider::{database, http};
pub(crate) use calendar_bindings::exports::stillpost::provider::calendar_store as calendar;
pub(crate) use tasks_bindings::exports::stillpost::provider::tasks_store as tasks;

const JMAP_MANIFEST: &str = include_str!("../../stillpost-jmap-provider/addon.toml");
const JMAP_COMPONENT: &[u8] = include_bytes!(env!("STILLPOST_JMAP_PROVIDER"));
const GRAPH_MANIFEST: &str = include_str!("../../stillpost-graph-provider/addon.toml");
const GRAPH_COMPONENT: &[u8] = include_bytes!(env!("STILLPOST_GRAPH_PROVIDER"));

/// The largest response body handed to a component.
const MAX_RESPONSE: usize = 64 << 20;

pub(crate) fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.consume_fuel(true);
        Engine::new(&config).expect("a valid engine configuration")
    })
}

/// What one call into a component may consume.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Roughly WebAssembly instructions; time spent waiting on the network is free.
    pub(crate) fuel: u64,
    pub(crate) memory: usize,
    /// Wall-clock time, network included.
    pub(crate) time: Duration,
}

impl Limits {
    pub(crate) const PROVIDER: Self = Self {
        // A first sync of 500 emails takes about 25 million.
        fuel: 5_000_000_000,
        memory: 256 << 20,
        time: Duration::from_secs(300),
    };
}

/// The most table elements (function references and resources) one instance may hold.
const MAX_TABLE_ELEMENTS: usize = 100_000;

/// Stops an instance that grows its memory past `Limits::memory`.
struct MemoryLimit(usize);

impl ResourceLimiter for MemoryLimit {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.0 {
            return Err(wasmtime::Error::new(MemoryExceeded(self.0)));
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE_ELEMENTS)
    }
}

#[derive(Debug)]
struct MemoryExceeded(usize);

impl std::fmt::Display for MemoryExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the add-on needed more than {} MiB of memory",
            self.0 >> 20
        )
    }
}

impl std::error::Error for MemoryExceeded {}

/// Describes why a component stopped, without its wasm backtrace.
fn trapped(error: wasmtime::Error) -> Error {
    if let Some(exceeded) = error.downcast_ref::<MemoryExceeded>() {
        return Error::Addon(exceeded.to_string());
    }
    let reason = match error.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::OutOfFuel) => "the add-on used up its computing budget".to_owned(),
        Some(trap) => format!("the add-on stopped: {trap}"),
        None => format!("the add-on stopped: {}", error.root_cause()),
    };
    Error::Addon(reason)
}

async fn within<R>(
    limits: Limits,
    call: impl Future<Output = wasmtime::Result<R>>,
) -> Result<R, Error> {
    tokio::time::timeout(limits.time, call)
        .await
        .map_err(|_| {
            Error::Addon(format!(
                "the add-on took longer than {} seconds",
                limits.time.as_secs()
            ))
        })?
        .map_err(trapped)
}

fn addon(error: impl std::fmt::Display) -> Error {
    Error::Addon(error.to_string())
}

/// A loaded provider add-on, ready to sign accounts in and serve them.
pub(crate) struct Provider<T: Transport> {
    /// The add-on ID accounts it serves are stored under.
    pub(crate) id: String,
    /// Comes with the app, so it is never replaced or removed.
    pub(crate) built_in: bool,
    pub(crate) account: Option<stillpost_addon::AccountEntry>,
    signs_in: account_bindings::AccountProviderPre<HostState<T>>,
    /// Only for providers of `mail.store`.
    mail: Option<bindings::MailProviderPre<HostState<T>>>,
    /// Only for providers of `calendar.store`.
    calendar: Option<calendar_bindings::CalendarProviderPre<HostState<T>>>,
    /// Only for providers of `tasks.store`.
    tasks: Option<tasks_bindings::TasksProviderPre<HostState<T>>>,
    data: Arc<Mutex<AddonData>>,
    hosts: Vec<String>,
    limits: Limits,
}

impl<T: Transport> Provider<T> {
    pub(crate) fn jmap() -> Result<Self, Error> {
        static COMPONENT: OnceLock<Result<Component, String>> = OnceLock::new();
        Self::built_in(&COMPONENT, JMAP_MANIFEST, JMAP_COMPONENT)
    }

    pub(crate) fn graph() -> Result<Self, Error> {
        static COMPONENT: OnceLock<Result<Component, String>> = OnceLock::new();
        Self::built_in(&COMPONENT, GRAPH_MANIFEST, GRAPH_COMPONENT)
    }

    /// Compiles a built-in component once per process.
    fn built_in(
        compiled: &OnceLock<Result<Component, String>>,
        manifest: &str,
        bytes: &[u8],
    ) -> Result<Self, Error> {
        let component = compiled
            .get_or_init(|| Component::new(engine(), bytes).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(addon)?;
        let mut provider = Self::load(manifest, component, Limits::PROVIDER)?;
        provider.built_in = true;
        Ok(provider)
    }

    /// Compiles an installed package's component.
    pub(crate) fn from_package(package: &stillpost_addon::Package) -> Result<Self, Error> {
        let bytes = package.component().ok_or_else(|| {
            Error::Addon(format!(
                "{} provides no store",
                package.manifest.id.as_str()
            ))
        })?;
        let component = Component::new(engine(), bytes).map_err(addon)?;
        Self::link(package.manifest.clone(), &component, Limits::PROVIDER)
    }

    /// Checks the manifest and links the component against only the host interfaces a
    /// provider gets: `http`, and the WASI basics without files, sockets or environment.
    pub(crate) fn load(
        manifest: &str,
        component: &Component,
        limits: Limits,
    ) -> Result<Self, Error> {
        Self::link(Manifest::parse(manifest).map_err(addon)?, component, limits)
    }

    fn link(manifest: Manifest, component: &Component, limits: Limits) -> Result<Self, Error> {
        let mut linker = Linker::new(engine());
        add_wasi_basics(&mut linker).map_err(addon)?;
        http::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state).map_err(addon)?;
        database::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state).map_err(addon)?;
        let pre = linker.instantiate_pre(component).map_err(addon)?;
        let serves = |contract: &str| manifest.provides.iter().any(|c| c.as_str() == contract);
        let serves_mail = serves("mail.store");
        Ok(Self {
            id: manifest.id.as_str().to_owned(),
            built_in: false,
            account: manifest.contributes.account.clone(),
            signs_in: account_bindings::AccountProviderPre::new(pre.clone()).map_err(addon)?,
            calendar: serves("calendar.store")
                .then(|| calendar_bindings::CalendarProviderPre::new(pre.clone()))
                .transpose()
                .map_err(addon)?,
            tasks: serves("tasks.store")
                .then(|| tasks_bindings::TasksProviderPre::new(pre.clone()))
                .transpose()
                .map_err(addon)?,
            mail: serves_mail
                .then(|| bindings::MailProviderPre::new(pre))
                .transpose()
                .map_err(addon)?,
            data: Arc::default(),
            limits,
            hosts: manifest
                .network
                .iter()
                .map(|h| h.as_str().to_owned())
                .collect(),
        })
    }

    /// Keeps the add-on's database in `file`, encrypted with `key`, instead of in memory.
    pub(crate) fn keep_data_in(&mut self, file: PathBuf, key: [u8; 32]) {
        self.data = Arc::new(Mutex::new(AddonData {
            file: Some((file, key)),
            open: None,
        }));
    }

    /// Asks the provider whom fresh `credentials` at `server` belong to.
    pub(crate) async fn sign_in(
        &self,
        http: Arc<T>,
        server: &Url,
        credentials: Credentials,
    ) -> Result<account::SignedIn, Error> {
        // Fresh credentials need no renewing, so the store needs no account to save them to.
        let mut store = self.store(http, AccountId(String::new()), credentials, server.origin())?;
        store.data_mut().refreshed = true;
        let bindings = within(self.limits, self.signs_in.instantiate_async(&mut store)).await?;
        let call = bindings
            .stillpost_provider_account()
            .call_sign_in(&mut store, server.as_str());
        Ok(within(self.limits, call).await??)
    }

    fn store(
        &self,
        http: Arc<T>,
        account: AccountId,
        credentials: Credentials,
        origin: Origin,
    ) -> Result<Store<HostState<T>>, Error> {
        let state = HostState {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            http,
            account,
            credentials,
            refreshed: false,
            data: Arc::clone(&self.data),
            limits: MemoryLimit(self.limits.memory),
            grant: Grant {
                origin,
                hosts: self.hosts.clone(),
            },
        };
        let mut store = Store::new(engine(), state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(self.limits.fuel).map_err(addon)?;
        // Long computations yield now and then, so they neither block the runtime nor
        // escape the time limit.
        store
            .fuel_async_yield_interval(Some(10_000_000))
            .map_err(addon)?;
        Ok(store)
    }

    /// A fresh instance serving `account`, holding its current credentials.
    pub(crate) async fn start(
        &self,
        http: Arc<T>,
        account: &Account,
    ) -> Result<Instance<T>, Error> {
        let pre = self
            .mail
            .as_ref()
            .ok_or_else(|| Error::Addon(format!("{} serves no mail", self.id)))?;
        let mut store = self.account_store(http, account).await?;
        let bindings = within(self.limits, pre.instantiate_async(&mut store)).await?;
        Ok(Instance {
            store,
            bindings,
            limits: self.limits,
            account: store::Account {
                remote_id: account.remote_id.clone(),
                server: account.server.clone(),
            },
        })
    }

    /// Whether the provider serves calendars, whatever its accounts offer.
    pub(crate) fn serves_calendars(&self) -> bool {
        self.calendar.is_some()
    }

    /// A fresh calendar instance serving `account`.
    pub(crate) async fn start_calendar(
        &self,
        http: Arc<T>,
        account: &Account,
    ) -> Result<CalendarInstance<T>, Error> {
        let pre = self
            .calendar
            .as_ref()
            .ok_or_else(|| Error::Addon(format!("{} serves no calendars", self.id)))?;
        let mut store = self.account_store(http, account).await?;
        let bindings = within(self.limits, pre.instantiate_async(&mut store)).await?;
        Ok(CalendarInstance {
            store,
            bindings,
            limits: self.limits,
            account: calendar::Account {
                remote_id: account.remote_id.clone(),
                server: account.server.clone(),
            },
        })
    }

    /// Whether the provider serves tasks, whatever its accounts offer.
    pub(crate) fn serves_tasks(&self) -> bool {
        self.tasks.is_some()
    }

    /// A fresh tasks instance serving `account`.
    pub(crate) async fn start_tasks(
        &self,
        http: Arc<T>,
        account: &Account,
    ) -> Result<TasksInstance<T>, Error> {
        let pre = self
            .tasks
            .as_ref()
            .ok_or_else(|| Error::Addon(format!("{} serves no tasks", self.id)))?;
        let mut store = self.account_store(http, account).await?;
        let bindings = within(self.limits, pre.instantiate_async(&mut store)).await?;
        Ok(TasksInstance {
            store,
            bindings,
            limits: self.limits,
            account: tasks::Account {
                remote_id: account.remote_id.clone(),
                server: account.server.clone(),
            },
        })
    }

    /// A store holding the account's current credentials, reaching only its origin.
    async fn account_store(
        &self,
        http: Arc<T>,
        account: &Account,
    ) -> Result<Store<HostState<T>>, Error> {
        let credentials = credentials(&*http, &account.id, false).await?;
        let origin = Url::parse(&account.server)
            .map_err(|_| Error::InvalidServer(account.server.clone()))?
            .origin();
        self.store(http, account.id.clone(), credentials, origin)
    }
}

/// One running calendar provider instance for one account.
pub(crate) struct CalendarInstance<T: Transport> {
    store: Store<HostState<T>>,
    bindings: calendar_bindings::CalendarProvider,
    account: calendar::Account,
    limits: Limits,
}

impl<T: Transport> CalendarInstance<T> {
    pub(crate) async fn sync(
        &mut self,
        state: Option<&str>,
        window: calendar::Span,
    ) -> Result<calendar::Changes, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let calendars = self.bindings.stillpost_provider_calendar_store();
        let call = calendars.call_sync(&mut self.store, &self.account, state, window);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn create(&mut self, details: &calendar::Details) -> Result<String, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let calendars = self.bindings.stillpost_provider_calendar_store();
        let call = calendars.call_create(&mut self.store, &self.account, details);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn update(
        &mut self,
        event: &str,
        details: &calendar::Details,
        scope: calendar::Scope,
    ) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let calendars = self.bindings.stillpost_provider_calendar_store();
        let call = calendars.call_update(&mut self.store, &self.account, event, details, scope);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn remove(
        &mut self,
        event: &str,
        scope: calendar::Scope,
    ) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let calendars = self.bindings.stillpost_provider_calendar_store();
        let call = calendars.call_remove(&mut self.store, &self.account, event, scope);
        Ok(within(self.limits, call).await??)
    }
}

/// One running tasks provider instance for one account.
pub(crate) struct TasksInstance<T: Transport> {
    store: Store<HostState<T>>,
    bindings: tasks_bindings::TasksProvider,
    account: tasks::Account,
    limits: Limits,
}

impl<T: Transport> TasksInstance<T> {
    pub(crate) async fn sync(&mut self, state: Option<&str>) -> Result<tasks::Changes, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_tasks_store();
        let call = store.call_sync(&mut self.store, &self.account, state);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn create(&mut self, details: &tasks::Details) -> Result<String, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_tasks_store();
        let call = store.call_create(&mut self.store, &self.account, details);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn update(
        &mut self,
        list: &str,
        task: &str,
        details: &tasks::Details,
    ) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_tasks_store();
        let call = store.call_update(&mut self.store, &self.account, list, task, details);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn remove(&mut self, list: &str, task: &str) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_tasks_store();
        let call = store.call_remove(&mut self.store, &self.account, list, task);
        Ok(within(self.limits, call).await??)
    }
}

impl tasks::TaskList {
    pub(crate) fn into_model(self, account: &AccountId) -> TaskList {
        TaskList {
            account: account.clone(),
            remote_id: self.id,
            name: self.name,
            is_default: self.is_default,
        }
    }
}

impl tasks::Task {
    pub(crate) fn into_model(self, account: &AccountId) -> Result<Task, Error> {
        let due = self
            .due
            .map(|d| d.parse::<Date>())
            .transpose()
            .map_err(|_| Error::Provider(format!("task {} has an invalid due day", self.id)))?;
        Ok(Task {
            account: account.clone(),
            remote_id: self.id,
            list: self.list_id,
            title: self.title,
            notes: self.notes,
            due,
            done: self.done,
            important: self.important,
        })
    }
}

impl calendar::Calendar {
    pub(crate) fn into_model(self, account: &AccountId) -> Calendar {
        Calendar {
            account: account.clone(),
            remote_id: self.id,
            name: self.name,
            color: self.color,
            is_default: self.is_default,
            read_only: self.read_only,
        }
    }
}

impl calendar::Time {
    pub(crate) fn into_model(self) -> Result<EventTime, String> {
        Ok(match self {
            calendar::Time::AllDay(days) => {
                let date = |text: &str| text.parse::<Date>().map_err(|_| text.to_owned());
                EventTime::AllDay {
                    start: date(&days.start)?,
                    end: date(&days.end)?,
                }
            }
            calendar::Time::Timed(span) => {
                let instant = |ms| Timestamp::from_millisecond(ms).map_err(|_| ms.to_string());
                EventTime::Timed {
                    start: instant(span.start)?,
                    end: instant(span.end)?,
                }
            }
        })
    }

    pub(crate) fn from_model(time: EventTime) -> Self {
        match time {
            EventTime::AllDay { start, end } => calendar::Time::AllDay(calendar::Days {
                start: start.to_string(),
                end: end.to_string(),
            }),
            EventTime::Timed { start, end } => calendar::Time::Timed(calendar::Span {
                start: start.as_millisecond(),
                end: end.as_millisecond(),
            }),
        }
    }
}

impl calendar::Event {
    pub(crate) fn into_model(self, account: &AccountId) -> Result<Event, Error> {
        let time = self.time.into_model().map_err(|bad| {
            Error::Provider(format!("event {} has an invalid time: {bad}", self.id))
        })?;
        Ok(Event {
            account: account.clone(),
            remote_id: self.id,
            calendar: self.calendar,
            series: self.series,
            title: self.title,
            location: self.location,
            description: self.description,
            time,
            time_zone: self.time_zone,
            busy: self.busy,
        })
    }
}

fn add_wasi_basics<T: WasiView>(linker: &mut Linker<T>) -> wasmtime::Result<()> {
    use wasmtime_wasi::cli::{WasiCli, WasiCliView};
    use wasmtime_wasi::p2::bindings::{cli, random};
    use wasmtime_wasi::random::WasiRandom;

    // Clocks, random and the standard streams, which Rust's std imports on wasm32-wasip2.
    wasmtime_wasi::p2::add_to_linker_proxy_interfaces_async(linker)?;
    random::insecure::add_to_linker::<T, WasiRandom>(linker, |t| t.ctx().ctx.random())?;
    random::insecure_seed::add_to_linker::<T, WasiRandom>(linker, |t| t.ctx().ctx.random())?;
    cli::environment::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::exit::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_input::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_output::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stdin::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stdout::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stderr::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    Ok(())
}

/// One running provider instance for one account.
pub(crate) struct Instance<T: Transport> {
    store: Store<HostState<T>>,
    bindings: bindings::MailProvider,
    account: store::Account,
    limits: Limits,
}

pub(crate) use store::{Changes, EmailUpdate, MessageBody, Outgoing, States};

impl<T: Transport> Instance<T> {
    pub(crate) async fn sync(&mut self, states: &States) -> Result<Changes, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_sync(&mut self.store, &self.account, states);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn push_url(&mut self) -> Result<Option<Url>, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_push_url(&mut self.store, &self.account);
        let url = within(self.limits, call).await??;
        url.map(|url| Url::parse(&url).map_err(|_| Error::InvalidServer(url)))
            .transpose()
    }

    pub(crate) async fn is_change(&mut self, event: &str, data: &str) -> Result<bool, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_is_change(&mut self.store, &self.account, event, data);
        within(self.limits, call).await
    }

    pub(crate) async fn body(&mut self, email: &str) -> Result<Option<MessageBody>, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_body(&mut self.store, &self.account, email);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn update(&mut self, email: &str, update: &EmailUpdate) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_update(&mut self.store, &self.account, email, update);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn save_draft(&mut self, message: &Outgoing) -> Result<String, Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_save_draft(&mut self.store, &self.account, message);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn submit(&mut self, message: &Outgoing) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_submit(&mut self.store, &self.account, message);
        Ok(within(self.limits, call).await??)
    }

    pub(crate) async fn remove(&mut self, email: &str) -> Result<(), Error> {
        self.store.set_fuel(self.limits.fuel).map_err(addon)?;
        let store = self.bindings.stillpost_provider_mail_store();
        let call = store.call_remove(&mut self.store, &self.account, email);
        Ok(within(self.limits, call).await??)
    }

    /// The `Authorization` header for a request the core makes on the add-on's behalf.
    pub(crate) fn authorization(&self, url: &Url) -> Result<Option<String>, Error> {
        let state = self.store.data();
        match state.grant.check(url).map_err(Error::NotPermitted)? {
            Access::Account => Ok(Some(state.credentials.authorization())),
            Access::Public => Ok(None),
        }
    }
}

impl From<account::Error> for Error {
    fn from(error: account::Error) -> Self {
        match error {
            account::Error::Unauthorized => Error::Unauthorized,
            account::Error::Redirected(to) => Error::CrossOriginRedirect(to),
            account::Error::NotPermitted(reason) => Error::NotPermitted(reason),
            account::Error::Unreachable(reason) => Error::Unreachable(reason),
            account::Error::Failed(reason) => Error::Provider(reason),
        }
    }
}

/// Every store fails the same way.
impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        match error {
            store::Error::Unauthorized => Error::Unauthorized,
            store::Error::NotPermitted(reason) => Error::NotPermitted(reason),
            store::Error::Unreachable(reason) => Error::Unreachable(reason),
            store::Error::Failed(reason) => Error::Provider(reason),
        }
    }
}

/// Where an add-on's requests may go.
struct Grant {
    /// The account's own origin: requests there carry its credentials.
    origin: Origin,
    /// The manifest's hosts: requests there carry no credentials.
    hosts: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Access {
    Account,
    Public,
}

impl Grant {
    fn check(&self, url: &Url) -> Result<Access, String> {
        let refused = || format!("the provider may not reach {url}");
        ensure_secure(url).map_err(|_| refused())?;
        if url.origin() == self.origin {
            return Ok(Access::Account);
        }
        match url.host_str() {
            Some(host) if url.scheme() == "https" && self.hosts.iter().any(|h| h == host) => {
                Ok(Access::Public)
            }
            _ => Err(refused()),
        }
    }
}

struct HostState<T> {
    wasi: WasiCtx,
    table: ResourceTable,
    http: Arc<T>,
    account: AccountId,
    credentials: Credentials,
    refreshed: bool,
    data: Arc<Mutex<AddonData>>,
    limits: MemoryLimit,
    grant: Grant,
}

/// An add-on's database, opened on first use: in its file once the core knows where,
/// else in memory.
#[derive(Default)]
pub(crate) struct AddonData {
    file: Option<(PathBuf, [u8; 32])>,
    open: Option<AddonDatabase>,
}

impl AddonData {
    fn database(&mut self) -> Result<&AddonDatabase, String> {
        if self.open.is_none() {
            let database = match &self.file {
                Some((path, key)) => {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                    }
                    AddonDatabase::open(path, key)
                }
                None => AddonDatabase::open_in_memory(),
            };
            self.open = Some(database.map_err(|e| e.to_string())?);
        }
        Ok(self.open.as_ref().expect("opened above"))
    }
}

// ponytail: statements run on the async worker; they are bounded to five seconds, move
// them to spawn_blocking if add-ons start waiting on each other.
impl<T: Transport> database::Host for HostState<T> {
    async fn execute(&mut self, sql: String, params: Vec<database::Value>) -> Result<u64, String> {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.database()?
            .execute(&sql, &values(params))
            .map_err(|e| e.to_string())
    }

    async fn query(
        &mut self,
        sql: String,
        params: Vec<database::Value>,
    ) -> Result<database::Rows, String> {
        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        let rows = data
            .database()?
            .query(&sql, &values(params))
            .map_err(|e| e.to_string())?;
        Ok(database::Rows {
            columns: rows.columns,
            rows: rows
                .rows
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|value| match value {
                            stillpost_cache::Value::Null => database::Value::Null,
                            stillpost_cache::Value::Integer(i) => database::Value::Integer(i),
                            stillpost_cache::Value::Real(r) => database::Value::Real(r),
                            stillpost_cache::Value::Text(t) => database::Value::Text(t),
                            stillpost_cache::Value::Blob(b) => database::Value::Blob(b),
                        })
                        .collect()
                })
                .collect(),
        })
    }
}

fn values(params: Vec<database::Value>) -> Vec<stillpost_cache::Value> {
    params
        .into_iter()
        .map(|value| match value {
            database::Value::Null => stillpost_cache::Value::Null,
            database::Value::Integer(i) => stillpost_cache::Value::Integer(i),
            database::Value::Real(r) => stillpost_cache::Value::Real(r),
            database::Value::Text(t) => stillpost_cache::Value::Text(t),
            database::Value::Blob(b) => stillpost_cache::Value::Blob(b),
        })
        .collect()
}

impl<T: Transport> WasiView for HostState<T> {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl<T: Transport> HostState<T> {
    async fn forward(
        &mut self,
        request: &http::Request,
        url: &Url,
        access: &Access,
    ) -> Result<crate::HttpResponse, http::Error> {
        let http = Arc::clone(&self.http);
        let request = HttpRequest {
            method: match &request.method {
                http::Method::Get => Method::Get,
                http::Method::Post => Method::Post,
                http::Method::Put => Method::Put,
                http::Method::Patch => Method::Patch,
                http::Method::Delete => Method::Delete,
                http::Method::Other(method) => Method::Other(method.clone()),
            },
            url: url.clone(),
            authorization: (*access == Access::Account).then(|| self.credentials.authorization()),
            headers: request.headers.clone(),
            body: request.body.clone().map(Body::Json),
        };
        http.send(request)
            .await
            .map_err(|e| http::Error::Failed(e.to_string()))
    }
}

impl<T: Transport> http::Host for HostState<T> {
    async fn send(&mut self, request: http::Request) -> Result<http::Response, http::Error> {
        let url = Url::parse(&request.url)
            .map_err(|_| http::Error::NotPermitted(format!("not a URL: {}", request.url)))?;
        let access = self.grant.check(&url).map_err(http::Error::NotPermitted)?;
        if let Some((name, _)) = request.headers.iter().find(|(name, _)| core_header(name)) {
            return Err(http::Error::NotPermitted(format!(
                "the core sets the {name} header"
            )));
        }
        let mut response = self.forward(&request, &url, &access).await?;
        let rejected = matches!(response.status, 401 | 403);
        let renewable = matches!(self.credentials, Credentials::OAuth { .. });
        if access == Access::Account && rejected && renewable && !self.refreshed {
            self.refreshed = true;
            self.credentials = credentials(&*self.http, &self.account, true)
                .await
                .map_err(|e| http::Error::Failed(e.to_string()))?;
            response = self.forward(&request, &url, &access).await?;
        }
        if response.body.len() > MAX_RESPONSE {
            return Err(http::Error::NotPermitted(format!(
                "the response from {url} is larger than {} MiB",
                MAX_RESPONSE >> 20
            )));
        }
        Ok(http::Response {
            status: response.status,
            headers: response.headers,
            body: response.body,
        })
    }
}

/// Headers only the core sets: credentials, and those of the connection itself.
fn core_header(name: &str) -> bool {
    const CORE: [&str; 8] = [
        "authorization",
        "proxy-authorization",
        "cookie",
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "upgrade",
    ];
    CORE.iter().any(|core| name.eq_ignore_ascii_case(core))
}

impl store::Mailbox {
    pub(crate) fn into_model(self, account: &AccountId) -> Mailbox {
        Mailbox {
            account: account.clone(),
            remote_id: self.id,
            name: self.name,
            parent: self.parent,
            role: self.role.map(|role| match role {
                store::Role::Inbox => Role::Inbox,
                store::Role::Archive => Role::Archive,
                store::Role::Drafts => Role::Drafts,
                store::Role::Sent => Role::Sent,
                store::Role::Junk => Role::Junk,
                store::Role::Trash => Role::Trash,
            }),
            sort_order: self.sort_order,
            total: self.total,
            unread: self.unread,
        }
    }
}

impl store::Email {
    pub(crate) fn into_model(self, account: &AccountId) -> Result<Email, Error> {
        let addresses = |list: Vec<store::Address>| {
            list.into_iter()
                .map(|a| Address {
                    name: a.name,
                    email: a.email,
                })
                .collect()
        };
        Ok(Email {
            account: account.clone(),
            received_at: Timestamp::from_millisecond(self.received_at)
                .map_err(|_| Error::Provider(format!("email {} has an invalid date", self.id)))?,
            remote_id: self.id,
            thread: self.thread,
            mailboxes: self.mailboxes,
            flags: Flags {
                seen: self.flags.seen,
                flagged: self.flags.flagged,
                answered: self.flags.answered,
                draft: self.flags.draft,
            },
            from: addresses(self.from),
            to: addresses(self.to),
            subject: self.subject,
            preview: self.preview,
            size: self.size,
            has_attachment: self.has_attachment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(hosts: &[&str]) -> Grant {
        Grant {
            origin: Url::parse("https://mail.example.com/jmap/session")
                .unwrap()
                .origin(),
            hosts: hosts.iter().map(|h| (*h).to_owned()).collect(),
        }
    }

    fn check(grant: &Grant, url: &str) -> Result<Access, String> {
        grant.check(&Url::parse(url).unwrap())
    }

    #[test]
    fn grants_the_account_origin_with_credentials_and_manifest_hosts_without() {
        let grant = grant(&["api.example.org"]);

        assert_eq!(
            check(&grant, "https://mail.example.com/jmap/"),
            Ok(Access::Account)
        );
        assert_eq!(
            check(&grant, "https://api.example.org/v1"),
            Ok(Access::Public)
        );
    }

    #[test]
    fn refuses_every_other_url() {
        let grant = grant(&["api.example.org"]);

        for url in [
            "https://other.example.com/jmap/",
            "https://mail.example.com:8443/jmap/",
            "http://mail.example.com/jmap/",
            "http://api.example.org/v1",
            "https://sub.api.example.org/v1",
            "file:///etc/passwd",
        ] {
            assert!(check(&grant, url).is_err(), "{url} was allowed");
        }
    }

    #[test]
    fn a_provider_without_mail_store_signs_in_but_serves_no_mail() {
        let component = Component::new(engine(), JMAP_COMPONENT).unwrap();
        let manifest =
            JMAP_MANIFEST.replace(r#"["mail.store", "calendar.store", "tasks.store"]"#, "[]");

        let provider =
            Provider::<crate::ReqwestTransport>::load(&manifest, &component, Limits::PROVIDER)
                .unwrap();

        assert!(provider.mail.is_none());
    }
}
