use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Builds the built-in JMAP provider as a WebAssembly component for the core to embed,
/// and the Graph and misbehaving providers its tests load.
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
        .args(["--package", "stillpost-jmap-provider"])
        .args(["--package", "stillpost-graph-provider"])
        .args(["--package", "stillpost-test-provider", "--target-dir"])
        .arg(&out)
        // Flags and wrappers meant for the host build (clippy, coverage) don't apply here.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cargo runs");
    assert!(status.success(), "building the provider components failed");

    let release = out.join("wasm32-wasip2/release");
    let jmap = release.join("stillpost_jmap_provider.wasm");
    let test = release.join("stillpost_test_provider.wasm");
    let graph = release.join("stillpost_graph_provider.wasm");
    println!("cargo:rustc-env=STILLPOST_JMAP_PROVIDER={}", jmap.display());
    println!("cargo:rustc-env=STILLPOST_TEST_PROVIDER={}", test.display());
    println!(
        "cargo:rustc-env=STILLPOST_GRAPH_PROVIDER={}",
        graph.display()
    );
    for path in [
        "../stillpost-jmap-provider",
        "../stillpost-test-provider",
        "../stillpost-graph-provider",
        "../stillpost-jmap/src",
        "../stillpost-model/src",
        "../../wit",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
}
