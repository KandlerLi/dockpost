#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;

#[derive(Serialize)]
struct CoreInfo {
    name: &'static str,
    version: &'static str,
}

#[tauri::command]
fn core_info() -> CoreInfo {
    CoreInfo {
        name: "Stillpost",
        version: env!("CARGO_PKG_VERSION"),
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![core_info])
        .run(tauri::generate_context!())
        .expect("Stillpost failed to start");
}
