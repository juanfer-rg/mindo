#!/bin/bash
# Removes what scripts/install.sh installed, asking for the sudo password. The
# original wallpaper comes back. Add --purge to also remove the settings and
# the prepared images of the current user.
set -euo pipefail
prefix=${PREFIX:-/usr/local}
uuid=mindo@juanfer-rg.github.io

if [[ $EUID -eq 0 ]]; then
    echo "Run this script as your user: it calls sudo only to remove the files." >&2
    exit 1
fi

gnome-extensions disable "$uuid" 2> /dev/null || true
systemctl --user disable --now mindo.service 2> /dev/null || true
sudo rm -rf "$prefix/bin/mindo" "$prefix/bin/mindo-service" "$prefix/bin/mindo-picker" \
    "$prefix/lib/systemd/user/mindo.service" \
    "$prefix/share/dbus-1/services/io.github.juanfer_rg.Mindo.service" \
    "$prefix/share/dbus-1/services/io.github.juanfer_rg.Mindo.Picker.service" \
    "$prefix/share/dbus-1/services/io.github.juanfer_rg.Mindo.Settings.service" \
    "$prefix/share/applications/io.github.juanfer_rg.Mindo.Picker.desktop" \
    "$prefix/share/applications/io.github.juanfer_rg.Mindo.Settings.desktop" \
    "$prefix/share/icons/hicolor/scalable/apps/io.github.juanfer_rg.Mindo.svg" \
    "$prefix/share/icons/hicolor/symbolic/apps/io.github.juanfer_rg.Mindo-symbolic.svg" \
    "$prefix/share/icons/hicolor/symbolic/apps/io.github.juanfer_rg.Mindo.heart-symbolic.svg" \
    "$prefix/share/gnome-shell/extensions/$uuid"
systemctl --user daemon-reload

if [[ ${1:-} = --purge ]]; then
    rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/mindo" \
        "${XDG_STATE_HOME:-$HOME/.local/state}/mindo" \
        "${XDG_CACHE_HOME:-$HOME/.cache}/mindo"
fi
echo "Removed."
