#!/usr/bin/env bash
# Gives the development build its icon in Linux docks and task bars, which find a window's
# icon through a desktop entry named after its app ID ("stillpost"). Packages ship their own.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
dir=${XDG_DATA_HOME:-$HOME/.local/share}/applications
mkdir -p "$dir"
cat >"$dir/stillpost.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Stillpost (development)
Exec=$repo/target/debug/stillpost
Icon=$repo/crates/stillpost-app/icons/icon.png
StartupWMClass=stillpost
Categories=Network;Email;
ENTRY
echo "Wrote $dir/stillpost.desktop; restart the app to see its icon."
