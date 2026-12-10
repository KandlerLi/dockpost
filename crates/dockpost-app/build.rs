use std::env;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    embed_addons();
    // Listing the commands makes each one need a permission in a capability file.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "core_info",
        "list_accounts",
        "account_providers",
        "discover_account",
        "add_account",
        "add_account_oauth",
        "set_contract",
        "remove_account",
        "list_mailboxes",
        "sync_events",
        "list_addon_views",
        "addon_call",
        "link_events",
        "open_link",
        "list_addons",
        "registry_index",
        "registry_download",
        "inspect_addon",
        "install_addon",
        "uninstall_addon",
        "measure_log",
        "update_check",
        "update_install",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build failed");
}

/// Embeds the built add-ons (`npm run build` writes them to `dist-addons/`) as a table of files.
fn embed_addons() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist-addons");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    assert!(
        !files.is_empty(),
        "no add-ons in {}; run `npm run build` first",
        root.display()
    );
    files.sort();
    let mut table = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (served, path) in files {
        writeln!(
            table,
            "    ({served:?}, include_bytes!({:?})),",
            path.display()
        )
        .unwrap();
    }
    table.push_str("];\n");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("addons.rs");
    fs::write(out, table).unwrap();
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path().canonicalize().unwrap();
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let served = path.strip_prefix(root.canonicalize().unwrap()).unwrap();
            let served = served.components().map(|c| c.as_os_str().to_string_lossy());
            files.push((served.collect::<Vec<_>>().join("/"), path));
        }
    }
}
