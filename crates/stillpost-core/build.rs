use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Builds the built-in JMAP provider as a WebAssembly component for the core to embed.
fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("providers");
    let status = Command::new(env::var("CARGO").unwrap())
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-wasip2",
        ])
        .args(["--package", "stillpost-jmap-provider", "--target-dir"])
        .arg(&out)
        // Flags and wrappers meant for the host build (clippy, coverage) don't apply here.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cargo runs");
    assert!(
        status.success(),
        "building the JMAP provider component failed"
    );

    let component = out.join("wasm32-wasip2/release/stillpost_jmap_provider.wasm");
    println!(
        "cargo:rustc-env=STILLPOST_JMAP_PROVIDER={}",
        component.display()
    );
    for path in [
        "../stillpost-jmap-provider",
        "../stillpost-jmap/src",
        "../stillpost-model/src",
        "../../wit",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
}
