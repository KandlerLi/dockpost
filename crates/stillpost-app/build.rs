fn main() {
    // Listing the commands makes each one need a permission in a capability file.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "core_info",
        "list_accounts",
        "add_jmap_account",
        "add_jmap_account_oauth",
        "remove_account",
        "list_mailboxes",
        "sync_events",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build failed");
}
