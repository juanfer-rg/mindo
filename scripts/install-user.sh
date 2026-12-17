#!/bin/bash
# Builds Mindo and installs it for the current user only, without root. It
# does not start or enable anything. scripts/uninstall-user.sh undoes it.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$HOME/.local/bin
data=${XDG_DATA_HOME:-$HOME/.local/share}
extension=$data/gnome-shell/extensions/mindo@juanfer-rg.github.io

cargo build --release --locked --manifest-path "$root/Cargo.toml"
target=$(cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1 \
    | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')

install -D -m 755 -t "$bin" "$target/release/mindo" "$target/release/mindo-service"
install -d "$data/systemd/user" "$data/dbus-1/services" "$extension"
sed "s|/usr/bin/|$bin/|" "$root/data/mindo.service" > "$data/systemd/user/mindo.service"
sed "s|/usr/bin/|$bin/|" "$root/data/io.github.juanfer_rg.Mindo.service" \
    > "$data/dbus-1/services/io.github.juanfer_rg.Mindo.service"
install -m 644 -t "$extension" "$root"/extension/*

systemctl --user daemon-reload
gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.ReloadConfig > /dev/null
echo "Installed. GNOME Shell finds the extension after logging out and in again."

# Ask the user's own shell: its PATH may differ from the one of this script.
found=$(env PATH=/usr/local/bin:/usr/bin:/bin "${SHELL:-/bin/bash}" -ic 'command -v mindo' \
    2> /dev/null < /dev/null | tail -n 1) || true
if [ "$found" != "$bin/mindo" ]; then
    echo "Your shell does not look for programs in $bin. Add this line to its"
    echo "configuration (~/.zshrc or ~/.bashrc) and open a new terminal:"
    echo '    export PATH="$HOME/.local/bin:$PATH"'
fi
