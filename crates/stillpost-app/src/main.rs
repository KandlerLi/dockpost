#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addons;
mod messages;
mod updates;

use std::collections::HashMap;
use std::error::Error;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use stillpost_cache::Cache;
use stillpost_core::{
    AccountProvider, Core, ErrorInfo, OAuthProvider, ReqwestTransport, Secret, Service, render,
};
use stillpost_model::{Account, AccountId, Mailbox};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

type AppCore = Core<ReqwestTransport>;

/// One background sync per account, and the window's channel for their news.
#[derive(Default)]
struct Watchers {
    tasks: Mutex<HashMap<AccountId, JoinHandle<()>>>,
    channel: Mutex<Option<Channel<SyncEvent>>>,
}

impl Watchers {
    fn tasks(&self) -> MutexGuard<'_, HashMap<AccountId, JoinHandle<()>>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self, id: &AccountId) {
        if let Some(task) = self.tasks().remove(id) {
            task.abort();
        }
    }

    fn notify(&self, event: SyncEvent) {
        let channel = self.channel.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(channel) = channel.as_ref() {
            let _ = channel.send(event);
        }
    }
}

/// Tells the window that an account synced (`error` empty) or failed to.
#[derive(Clone, Serialize)]
struct SyncEvent {
    account: String,
    error: Option<ErrorInfo>,
}

/// Syncs the account in the background while the user uses its mail, calendars or tasks.
fn watch_account(app: &AppHandle, account: &Account) {
    if ["mail.store", "calendar.store", "tasks.store"]
        .iter()
        .any(|c| account.uses(c))
    {
        watch(app, account.id.clone());
    } else {
        app.state::<Watchers>().stop(&account.id);
    }
}

fn watch(app: &AppHandle, id: AccountId) {
    let handle = app.clone();
    let account = id.clone();
    let task = tauri::async_runtime::spawn(async move {
        let watchers = handle.state::<Watchers>();
        let mut notify = |result: Result<_, &stillpost_core::Error>| {
            watchers.notify(SyncEvent {
                account: account.0.clone(),
                error: result.err().map(ErrorInfo::from),
            });
        };
        handle.state::<AppCore>().watch(&account, &mut notify).await;
    });
    if let Some(old) = app.state::<Watchers>().tasks().insert(id, task) {
        old.abort();
    }
}

#[derive(Serialize)]
struct CoreInfo {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct AccountView {
    id: String,
    name: String,
    server: String,
    /// The contracts it offers, such as `mail.store`, and whether each is used.
    contracts: Vec<ContractView>,
}

#[derive(Serialize)]
struct ContractView {
    name: String,
    enabled: bool,
}

impl From<Account> for AccountView {
    fn from(account: Account) -> Self {
        Self {
            id: account.id.0,
            name: account.name,
            server: account.server,
            contracts: account
                .contracts
                .into_iter()
                .map(|c| ContractView {
                    name: c.name,
                    enabled: c.enabled,
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct MailboxView {
    name: String,
    role: Option<String>,
    total: u64,
    unread: u64,
}

impl From<Mailbox> for MailboxView {
    fn from(mailbox: Mailbox) -> Self {
        Self {
            name: mailbox.name,
            role: mailbox.role.map(|r| format!("{r:?}").to_lowercase()),
            total: mailbox.total,
            unread: mailbox.unread,
        }
    }
}

#[tauri::command]
fn core_info() -> CoreInfo {
    CoreInfo {
        name: "Stillpost",
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
fn list_accounts(core: State<'_, AppCore>) -> Result<Vec<AccountView>, ErrorInfo> {
    let accounts = core.accounts()?;
    Ok(accounts.into_iter().map(AccountView::from).collect())
}

/// The installed providers accounts can be set up with.
#[tauri::command]
fn account_providers(core: State<'_, AppCore>) -> Vec<AccountProvider> {
    core.account_providers()
}

/// The servers the installed providers find for an email address or a server address.
#[tauri::command]
async fn discover_account(
    core: State<'_, AppCore>,
    address: String,
) -> Result<Vec<Service>, ErrorInfo> {
    Ok(core.discover(&address).await?)
}

#[tauri::command]
async fn add_account(
    app: AppHandle,
    core: State<'_, AppCore>,
    provider: String,
    server: String,
    username: String,
    password: String,
) -> Result<AccountView, ErrorInfo> {
    let account = core
        .add_account(&provider, &server, &username, Secret::new(password))
        .await?;
    watch_account(&app, &account);
    Ok(account.into())
}

/// Opens the sign-in page in the system browser; the web view never sees it.
#[tauri::command]
async fn add_account_oauth(
    app: AppHandle,
    core: State<'_, AppCore>,
    provider: String,
    server: String,
    issuer: Option<String>,
    client_id: Option<String>,
) -> Result<AccountView, ErrorInfo> {
    let oauth = OAuthProvider { issuer, client_id };
    let open = |url: &tauri::Url| {
        app.opener()
            .open_url(url.as_str(), None::<&str>)
            .map_err(|e| format!("cannot open the browser: {e}"))
    };
    let account = core
        .add_account_with_oauth(&provider, &server, &oauth, open)
        .await?;
    watch_account(&app, &account);
    Ok(account.into())
}

/// Switches one of an account's contracts on or off; syncing follows mail and calendars.
#[tauri::command]
fn set_contract(
    app: AppHandle,
    core: State<'_, AppCore>,
    id: String,
    contract: String,
    enabled: bool,
) -> Result<(), ErrorInfo> {
    let id = AccountId(id);
    core.set_contract(&id, &contract, enabled)?;
    if let Some(account) = core.accounts()?.into_iter().find(|a| a.id == id) {
        watch_account(&app, &account);
    }
    Ok(())
}

#[tauri::command]
async fn remove_account(
    core: State<'_, AppCore>,
    watchers: State<'_, Watchers>,
    id: String,
) -> Result<(), ErrorInfo> {
    let id = AccountId(id);
    watchers.stop(&id);
    Ok(core.remove_account(&id).await?)
}

/// The cached mailboxes; the account's watcher keeps them current.
#[tauri::command]
fn list_mailboxes(core: State<'_, AppCore>, id: String) -> Result<Vec<MailboxView>, ErrorInfo> {
    let mailboxes = core.mailboxes(&AccountId(id))?;
    Ok(mailboxes.into_iter().map(MailboxView::from).collect())
}

#[tauri::command]
fn list_addon_views(addons: State<'_, addons::Addons>) -> Vec<addons::AddonView> {
    addons.views()
}

/// A core function called by an add-on view; the core checks the add-on's permissions.
#[tauri::command]
async fn addon_call(
    core: State<'_, AppCore>,
    addons: State<'_, addons::Addons>,
    addon: String,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, ErrorInfo> {
    let manifest = addons.manifest(&addon).ok_or_else(|| {
        ErrorInfo::new(
            "unknown-addon",
            format!("there is no add-on {addon}"),
            &[("addon", &addon)],
        )
    })?;
    Ok(core.addon_call(&manifest, &method, params).await?)
}

/// A package file's bytes, sent as the raw request body.
fn package_bytes(request: &tauri::ipc::Request<'_>) -> Result<Vec<u8>, ErrorInfo> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        _ => Err(ErrorInfo::new(
            "invalid-params",
            "send the package as raw bytes",
            &[("method", "install_addon")],
        )),
    }
}

/// What a package asks for, before the user agrees to install it.
#[tauri::command]
fn inspect_addon(
    addons: State<'_, addons::Addons>,
    request: tauri::ipc::Request<'_>,
) -> Result<addons::AddonSummary, ErrorInfo> {
    Ok(addons.inspect(&package_bytes(&request)?)?.1)
}

/// Installs or updates an add-on from a package the user agreed to.
#[tauri::command]
async fn install_addon(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<(), ErrorInfo> {
    let bytes = package_bytes(&request)?;
    // Compiling a component takes a while; the window stays responsive meanwhile.
    tauri::async_runtime::spawn_blocking(move || {
        let addons = app.state::<addons::Addons>();
        let (package, _) = addons.inspect(&bytes)?;
        if package.component().is_some() {
            app.state::<AppCore>().install_provider(&package)?;
        }
        addons.install(&package, &bytes)
    })
    .await
    .map_err(|e| ErrorInfo::new("addon", e.to_string(), &[("detail", &e.to_string())]))?
}

/// Removes an installed add-on with its settings and database.
#[tauri::command]
fn uninstall_addon(
    core: State<'_, AppCore>,
    addons: State<'_, addons::Addons>,
    id: String,
) -> Result<(), ErrorInfo> {
    if addons::Addons::is_built_in(&id) {
        return Err(stillpost_core::Error::BuiltInAddon(id).into());
    }
    core.uninstall_addon(&id)?;
    addons.uninstall(&id)
}

/// The registry's index, served from `registry/` in the repository until the registry
/// moves out with the project going public; `STILLPOST_REGISTRY` points elsewhere.
const REGISTRY: &str =
    "https://raw.githubusercontent.com/KandlerLi/stillpost/main/registry/index.json";

/// The index last read, which packages downloaded from the registry are checked against.
#[derive(Default)]
struct Registry(Mutex<Option<stillpost_addon::Index>>);

fn registry_error(detail: impl std::fmt::Display) -> ErrorInfo {
    let detail = detail.to_string();
    ErrorInfo::new(
        "registry",
        format!("the add-on registry failed: {detail}"),
        &[("detail", &detail)],
    )
}

/// Reads the registry's index, and remembers the keys it revokes.
#[tauri::command]
async fn registry_index(
    registry: State<'_, Registry>,
    addons: State<'_, addons::Addons>,
) -> Result<stillpost_addon::Index, ErrorInfo> {
    let url = std::env::var("STILLPOST_REGISTRY").unwrap_or_else(|_| REGISTRY.to_owned());
    let bytes = stillpost_core::download(&url, 4 << 20)
        .await
        .map_err(registry_error)?;
    let index =
        stillpost_addon::Index::parse(&String::from_utf8_lossy(&bytes)).map_err(registry_error)?;
    addons.set_revoked(index.revoked_keys.clone())?;
    *registry.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(index.clone());
    Ok(index)
}

/// Downloads a listed package and checks it against the index; the shell then shows and
/// installs it like a package file.
#[tauri::command]
async fn registry_download(
    registry: State<'_, Registry>,
    id: String,
    version: String,
) -> Result<tauri::ipc::Response, ErrorInfo> {
    let index = registry
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let index = index.ok_or_else(|| registry_error("the index was not read yet"))?;
    let release = index
        .listing(&id)
        .and_then(|l| l.versions.iter().find(|r| r.version.to_string() == version))
        .ok_or_else(|| registry_error(format!("{id} {version} is not listed")))?;
    let bytes = stillpost_core::download(&release.url, stillpost_addon::MAX_PACKAGE)
        .await
        .map_err(registry_error)?;
    index
        .check(&id, &release.version, &bytes)
        .map_err(registry_error)?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// A measurement from a build made with `VITE_MEASURE=1`; see docs/decisions/0006.
#[tauri::command]
fn measure_log(line: String) {
    eprintln!("[measure] {line}");
}

#[tauri::command]
fn list_addons(addons: State<'_, addons::Addons>) -> Vec<addons::InstalledAddon> {
    addons.installed()
}

#[tauri::command]
fn link_events(links: State<'_, messages::Links>, channel: Channel<render::Link>) {
    links.listen(channel);
}

/// Opens a link from a message, after the user confirmed its target in the shell.
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<(), ErrorInfo> {
    let link = render::openable(&url).ok_or_else(|| {
        ErrorInfo::new(
            "not-openable",
            format!("{url} is not a web or mail address"),
            &[("url", &url)],
        )
    })?;
    app.opener().open_url(link.url, None::<&str>).map_err(|e| {
        let detail = e.to_string();
        ErrorInfo::new(
            "open-failed",
            format!("cannot open the link: {detail}"),
            &[("detail", &detail)],
        )
    })
}

#[tauri::command]
fn sync_events(watchers: State<'_, Watchers>, channel: Channel<SyncEvent>) {
    *watchers
        .channel
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(channel);
}

fn use_os_keychain() -> Result<(), keyring_core::Error> {
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    let store = zbus_secret_service_keyring_store::Store::new()?;
    keyring_core::set_default_store(store);
    Ok(())
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn Error>> {
    use_os_keychain()?;
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let key = stillpost_core::cache_key()?;
    let cache = Cache::open(&dir.join("cache.db"), &key)?;
    let core =
        Core::new(cache, ReqwestTransport::new()?)?.with_addon_data(&dir.join("addons"), key);
    let (addons, packages) =
        addons::Addons::built_in()?.with_installed(&dir.join("addons").join("packages"));
    for package in packages.iter().filter(|p| p.component().is_some()) {
        if let Err(e) = core.install_provider(package) {
            eprintln!(
                "cannot load the provider {}: {e}",
                package.manifest.id.as_str()
            );
        }
    }
    let accounts = core.accounts()?;
    app.manage(core);
    app.manage(Watchers::default());
    app.manage(messages::Links::default());
    app.manage(addons);
    app.manage(Registry::default());
    app.manage(updates::Pending::default());
    for account in &accounts {
        watch_account(app.handle(), account);
    }
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_uri_scheme_protocol(addons::SCHEME, |ctx, request| {
            addons::serve(&ctx.app_handle().state(), request)
        })
        .register_uri_scheme_protocol(render::MESSAGE_SCHEME, |ctx, request| {
            let app = ctx.app_handle();
            messages::serve(&app.state(), &app.state(), request)
        })
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            core_info,
            list_accounts,
            account_providers,
            discover_account,
            add_account,
            add_account_oauth,
            set_contract,
            remove_account,
            list_mailboxes,
            sync_events,
            list_addon_views,
            addon_call,
            inspect_addon,
            install_addon,
            uninstall_addon,
            list_addons,
            registry_index,
            registry_download,
            measure_log,
            link_events,
            open_link,
            updates::update_check,
            updates::update_install
        ])
        .run(tauri::generate_context!())
        .expect("Stillpost failed to start");
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_may_call_every_command_the_app_registers() {
        let main = include_str!("main.rs");
        let build = include_str!("../build.rs");
        let capability = include_str!("../capabilities/main.json");
        let handler = main
            .split("generate_handler![")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .unwrap();

        let commands = handler
            .split(',')
            .map(|c| c.trim().rsplit("::").next().unwrap());
        for command in commands.filter(|c| !c.is_empty()) {
            let permission = format!("\"allow-{}\"", command.replace('_', "-"));
            assert!(
                build.contains(&format!("\"{command}\"")),
                "build.rs lacks {command}"
            );
            assert!(
                capability.contains(&permission),
                "main.json lacks {permission}"
            );
        }
    }
}
