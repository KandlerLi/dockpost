#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;

use serde::Serialize;
use stillpost_cache::Cache;
use stillpost_core::{Core, OAuthProvider, ReqwestTransport, Secret};
use stillpost_model::{Account, AccountId, Mailbox};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

type AppCore = Core<ReqwestTransport>;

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
}

impl From<Account> for AccountView {
    fn from(account: Account) -> Self {
        Self {
            id: account.id.0,
            name: account.name,
            server: account.server,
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
fn list_accounts(core: State<'_, AppCore>) -> Result<Vec<AccountView>, String> {
    let accounts = core.accounts().map_err(|e| e.to_string())?;
    Ok(accounts.into_iter().map(AccountView::from).collect())
}

#[tauri::command]
async fn add_jmap_account(
    core: State<'_, AppCore>,
    server: String,
    username: String,
    password: String,
) -> Result<AccountView, String> {
    core.add_jmap_account(&server, &username, Secret::new(password))
        .await
        .map(AccountView::from)
        .map_err(|e| e.to_string())
}

/// Opens the sign-in page in the system browser; the web view never sees it.
#[tauri::command]
async fn add_jmap_account_oauth(
    app: AppHandle,
    core: State<'_, AppCore>,
    server: String,
    issuer: Option<String>,
    client_id: Option<String>,
) -> Result<AccountView, String> {
    let provider = OAuthProvider { issuer, client_id };
    let open = |url: &tauri::Url| {
        app.opener()
            .open_url(url.as_str(), None::<&str>)
            .map_err(|e| format!("cannot open the browser: {e}"))
    };
    core.add_jmap_account_with_oauth(&server, &provider, open)
        .await
        .map(AccountView::from)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_account(core: State<'_, AppCore>, id: String) -> Result<(), String> {
    core.remove_account(&AccountId(id))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn refresh_mailboxes(
    core: State<'_, AppCore>,
    id: String,
) -> Result<Vec<MailboxView>, String> {
    let mailboxes = core
        .refresh_mailboxes(&AccountId(id))
        .await
        .map_err(|e| e.to_string())?;
    Ok(mailboxes.into_iter().map(MailboxView::from).collect())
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
    let cache = Cache::open(&dir.join("cache.db"))?;
    app.manage(Core::new(cache, ReqwestTransport::new()?));
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            core_info,
            list_accounts,
            add_jmap_account,
            add_jmap_account_oauth,
            remove_account,
            refresh_mailboxes
        ])
        .run(tauri::generate_context!())
        .expect("Stillpost failed to start");
}
