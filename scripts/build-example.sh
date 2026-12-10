#!/bin/sh
# Builds the examples the way an outside author would, signed with a key made for this
# build only: examples/today in a folder of its own, away from this workspace, with the SDK
# packages exactly as npm packs them for publishing, and the provider examples/notebook as
# a WebAssembly component. Leaves the packages in dist-examples/.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp -R "$root/examples/today/." "$work/"
key=$(cargo run -q --manifest-path "$root/Cargo.toml" -p stillpost-package -- \
  keygen "$work/example.key" --unencrypted | sed -n 's/^key = //p')
{ echo "key = $key"; cat "$work/addon.toml"; } > "$work/addon.toml.signed"
mv "$work/addon.toml.signed" "$work/addon.toml"
(cd "$root" && npm pack --silent --pack-destination "$work" -w @stillpost/sdk -w @stillpost/components >/dev/null)

cd "$work"
npm install --no-audit --no-fund --loglevel=error ./stillpost-sdk-*.tgz ./stillpost-components-*.tgz
npm run build --silent

mkdir -p "$root/dist-examples"
cargo run -q --manifest-path "$root/Cargo.toml" -p stillpost-package -- \
  pack dist --key example.key --out "$root/dist-examples/org.example.today.zip"

# The provider: its manifest and its component, nothing else.
provider="$work/notebook"
mkdir -p "$provider"
{ echo "key = $key"; cat "$root/examples/notebook/addon.toml"; } > "$provider/addon.toml"
# From the workspace, so rustup picks rust-toolchain.toml and its wasm32-wasip2 target.
(cd "$root" && cargo build -q --locked --release --target wasm32-wasip2 -p notebook-provider)
cp "$root/target/wasm32-wasip2/release/notebook_provider.wasm" "$provider/component.wasm"
cargo run -q --manifest-path "$root/Cargo.toml" -p stillpost-package -- \
  pack "$provider" --key example.key --out "$root/dist-examples/org.example.notebook.zip"
