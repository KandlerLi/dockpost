#!/usr/bin/env bash
# Gives the development build its icon in Linux docks and task bars, which find a window's
# icon through a desktop entry named after its app ID ("dockpost"). Packages ship their own.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
dir=${XDG_DATA_HOME:-$HOME/.local/share}/applications
mkdir -p "$dir"
cat >"$dir/dockpost.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Dockpost (development)
Exec=$repo/target/debug/dockpost
Icon=$repo/crates/dockpost-app/icons/icon.png
StartupWMClass=dockpost
Categories=Network;Email;
ENTRY
echo "Wrote $dir/dockpost.desktop; restart the app to see its icon."
