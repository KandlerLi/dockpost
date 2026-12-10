#!/bin/sh
# Builds examples/today the way an outside author would: in a folder of its own, away
# from this workspace, with the SDK packages exactly as npm packs them for publishing,
# signed with a key made for this build only. Leaves the package in dist-examples/.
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
