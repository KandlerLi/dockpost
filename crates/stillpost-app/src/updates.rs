//! Updates to new releases: found on request, installed only after the user agrees.

use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use stillpost_core::ErrorInfo;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// The update found by the last check, kept for `update_install`.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct Available {
    version: String,
    notes: Option<String>,
}

fn update_error(detail: impl std::fmt::Display) -> ErrorInfo {
    let detail = detail.to_string();
    ErrorInfo::new(
        "update",
        format!("the update failed: {detail}"),
        &[("detail", &detail)],
    )
}

/// Asks the release feed for a newer version.
#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    pending: State<'_, Pending>,
) -> Result<Option<Available>, ErrorInfo> {
    let updater = app.updater_builder();
    #[cfg(debug_assertions)]
    let updater = test_feed(updater)?;
    let update = updater
        .build()
        .map_err(update_error)?
        .check()
        .await
        .map_err(update_error)?;
    let available = update.as_ref().map(|u| Available {
        version: u.version.clone(),
        notes: u.body.clone(),
    });
    *pending.0.lock().unwrap_or_else(PoisonError::into_inner) = update;
    Ok(available)
}

/// Development builds can point at a test feed and key; release builds trust only their own.
#[cfg(debug_assertions)]
fn test_feed(
    updater: tauri_plugin_updater::UpdaterBuilder,
) -> Result<tauri_plugin_updater::UpdaterBuilder, ErrorInfo> {
    let (Ok(url), Ok(key)) = (
        std::env::var("STILLPOST_UPDATE_URL"),
        std::env::var("STILLPOST_UPDATE_KEY"),
    ) else {
        return Ok(updater);
    };
    let url = url.parse().map_err(update_error)?;
    Ok(updater
        .endpoints(vec![url])
        .map_err(update_error)?
        .pubkey(key))
}

/// Downloads the update found, checks its signature, installs it and restarts.
#[tauri::command]
pub async fn update_install(app: AppHandle, pending: State<'_, Pending>) -> Result<(), ErrorInfo> {
    let update = pending
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or_else(|| update_error("no update was found"))?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(update_error)?;
    app.restart()
}
