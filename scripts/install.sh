#!/bin/bash
# Builds Mindo as the current user and installs it for the whole system under
# /usr/local, asking for the sudo password. It does not start or enable
# anything. scripts/uninstall.sh undoes it.
#
# PREFIX changes the place. With DESTDIR the files go to a staging folder,
# without root and without touching the session.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
prefix=${PREFIX:-/usr/local}
dest=${DESTDIR:-}
extension=$prefix/share/gnome-shell/extensions/mindo@juanfer-rg.github.io

if [[ $EUID -eq 0 && -z $dest ]]; then
    echo "Run this script as your user: it calls sudo only to copy the files." >&2
    exit 1
fi

# Cargo reads its configuration from the current folder up, so build from here.
cd "$root"
cargo build --release --locked
target=$(cargo metadata --no-deps --format-version 1 \
    | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
id=io.github.juanfer_rg.Mindo
for file in mindo.service $id.service $id.{Picker,Settings}.{service,desktop}; do
    sed "s|/usr/bin/|$prefix/bin/|" "$root/data/$file" > "$staging/$file"
done

glib-compile-schemas --strict --targetdir="$staging" "$root/extension/schemas"

# Every user must be able to open the folders.
umask 022
as_root=(sudo)
[[ -n $dest ]] && as_root=()
put() { "${as_root[@]}" install -D -m "$1" -t "$dest$2" "${@:3}"; }
put 755 "$prefix/bin" "$target/release/mindo" "$target/release/mindo-service" \
    "$target/release/mindo-picker"
put 644 "$prefix/lib/systemd/user" "$staging/mindo.service"
put 644 "$prefix/share/dbus-1/services" "$staging/$id.service" \
    "$staging/$id.Picker.service" "$staging/$id.Settings.service"
put 644 "$prefix/share/applications" "$staging/$id.Picker.desktop" \
    "$staging/$id.Settings.desktop"
put 644 "$prefix/share/icons/hicolor/scalable/apps" "$root/data/icons/$id.svg"
put 644 "$prefix/share/icons/hicolor/symbolic/apps" \
    "$root/extension/icons/$id-symbolic.svg" "$root/data/icons/$id.heart-symbolic.svg"
put 644 "$extension" "$root"/extension/*.js*
put 644 "$extension/icons" "$root"/extension/icons/*.svg
put 644 "$extension/schemas" "$root"/extension/schemas/*.xml "$staging/gschemas.compiled"
[[ -n $dest ]] && exit

systemctl --user daemon-reload
gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.ReloadConfig > /dev/null
# A service that is running keeps the previous version until it restarts.
systemctl --user try-restart mindo.service
echo "Installed. GNOME Shell loads the extension after logging out and in again."
