#!/bin/sh
# Runs the end-to-end tests in e2e/ against a build of the app with its UI embedded,
# headless and in a throwaway session: its own X server, D-Bus and unlocked keyring, so
# the tests never see the user's desktop, data or keychain. Needs tauri-driver,
# WebKitWebDriver (webkit2gtk-driver), Xvfb (xvfb-run) and gnome-keyring.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
target="$root/target/e2e"

# Its own target folder: the embedded UI needs other Tauri features than `tauri dev`.
CARGO_TARGET_DIR="$target" npx tauri build --debug --no-bundle
# The examples the add-on docs walk through, as an outside author builds them.
scripts/build-example.sh >/dev/null

# Packages to install: signed, signed by another key, unsigned, and tampered with.
fixtures="$target/fixtures"
rm -rf "$fixtures"
mkdir -p "$fixtures"
pack() {
  cargo run -q -p dockpost-package -- "$@"
}
keygen() {
  pack keygen "$fixtures/$1.key" --unencrypted | sed -n 's/^key = //p'
}
variant() { # variant <name> <version> [<key name> [<extra manifest line>]]
  dir="$fixtures/$1"
  cp -R e2e/fixtures/notes "$dir"
  sed -i "s/^version .*/version     = \"$2\"/" "$dir/addon.toml"
  if [ $# -eq 4 ]; then
    { echo "$4"; grep -v "^${4%% *} " "$dir/addon.toml"; } > "$dir/addon.toml.new"
    mv "$dir/addon.toml.new" "$dir/addon.toml"
  fi
  if [ $# -ge 3 ]; then
    key=$(cat "$fixtures/$3.pub")
    { echo "key         = $key"; cat "$dir/addon.toml"; } > "$dir/addon.toml.new"
    mv "$dir/addon.toml.new" "$dir/addon.toml"
    pack pack "$dir" --key "$fixtures/$3.key" --out "$fixtures/$1.zip" >/dev/null
  else
    pack pack "$dir" --out "$fixtures/$1.zip" >/dev/null
  fi
}
keygen author > "$fixtures/author.pub"
keygen other > "$fixtures/other.pub"
variant signed 1.0.0 author
variant other-key 1.0.1 other
variant unsigned 1.0.2
variant update 1.1.0 author 'permissions = ["tasks:read", "tasks:write"]'
# The registry's entries; the tests serve them under their own URL.
for name in signed update; do
  pack release "$fixtures/$name.zip" --url "http://127.0.0.1/$name.zip" > "$fixtures/$name.release.json"
done
mkdir "$fixtures/tampered"
(cd "$fixtures/tampered" && unzip -q ../signed.zip && sed -i 's/Notes<\/h1>/Changed<\/h1>/' index.html && zip -qr ../tampered.zip .)
# An app update signed with a test key, and the package that does not match its signature.
npx tauri signer generate --ci -w "$fixtures/updater.key" >/dev/null
echo "the update" > "$fixtures/update.bin"
npx tauri signer sign --private-key-path "$fixtures/updater.key" --password "" "$fixtures/update.bin" >/dev/null
echo "a changed update" > "$fixtures/update.bin"

export DOCKPOST_E2E_APP="$target/debug/dockpost" DOCKPOST_E2E_FIXTURES="$fixtures"
export LANG=en_US.UTF-8 LANGUAGE=en
session=$(mktemp -d)
trap 'rm -rf "$session"' EXIT
HOME="$session" XDG_DATA_HOME="$session/data" xvfb-run -a -s "-screen 0 1920x1200x24" dbus-run-session -- sh -c '
  printf "\n" | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  exec node --test --test-concurrency=1 "e2e/*.test.mjs"
'
