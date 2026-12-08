fn main() {
    // Listing the commands makes each one need a permission in a capability file.
    let manifest = tauri_build::AppManifest::new().commands(&["core_info"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build failed");
}
