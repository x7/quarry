#!/bin/sh
set -e
here=$(cd "$(dirname "$0")" && pwd)
share=${XDG_DATA_HOME:-$HOME/.local/share}

install -Dm755 "$here/quarry" "$HOME/.local/bin/quarry"
install -Dm644 "$here/quarry.desktop" "$share/applications/quarry.desktop"
sed -i "s|^Exec=quarry|Exec=$HOME/.local/bin/quarry|" "$share/applications/quarry.desktop"
echo "Quarry is in your app menu now."
