use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Builds the built-in JMAP and Graph providers as WebAssembly components for the core to
/// embed, and the misbehaving provider its tests load.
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
        .args(["--package", "dockpost-jmap-provider"])
        .args(["--package", "dockpost-graph-provider"])
        .args(["--package", "dockpost-test-provider", "--target-dir"])
        .arg(&out)
        // Flags and wrappers meant for the host build (clippy, coverage) don't apply here.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cargo runs");
    assert!(status.success(), "building the provider components failed");

    let release = out.join("wasm32-wasip2/release");
    let jmap = release.join("dockpost_jmap_provider.wasm");
    let test = release.join("dockpost_test_provider.wasm");
    let graph = release.join("dockpost_graph_provider.wasm");
    println!("cargo:rustc-env=DOCKPOST_JMAP_PROVIDER={}", jmap.display());
    println!("cargo:rustc-env=DOCKPOST_TEST_PROVIDER={}", test.display());
    println!(
        "cargo:rustc-env=DOCKPOST_GRAPH_PROVIDER={}",
        graph.display()
    );
    for path in [
        "../dockpost-jmap-provider",
        "../dockpost-test-provider",
        "../dockpost-graph-provider",
        "../dockpost-jmap/src",
        "../dockpost-model/src",
        "../../wit",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
}
