#!/bin/sh
# Builds examples/today the way an outside author would: in a folder of its own, away
# from this workspace, with the SDK packages exactly as npm packs them for publishing.
# Leaves the installable package in dist-examples/.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp -R "$root/examples/today/." "$work/"
(cd "$root" && npm pack --silent --pack-destination "$work" -w @stillpost/sdk -w @stillpost/components >/dev/null)

cd "$work"
npm install --no-audit --no-fund --loglevel=error ./stillpost-sdk-*.tgz ./stillpost-components-*.tgz
npm run build --silent

mkdir -p "$root/dist-examples"
out="$root/dist-examples/org.example.today.zip"
rm -f "$out"
(cd dist && zip -qr "$out" .)
echo "$out"
