#!/bin/bash
# Removes what scripts/install-user.sh installed. The original wallpaper comes
# back. Add --purge to also remove the settings and the prepared images.
set -euo pipefail
data=${XDG_DATA_HOME:-$HOME/.local/share}
uuid=mindo@juanfer-rg.github.io

gnome-extensions disable "$uuid" 2> /dev/null || true
systemctl --user disable --now mindo.service 2> /dev/null || true
rm -f "$HOME/.local/bin/mindo" "$HOME/.local/bin/mindo-service" \
    "$data/systemd/user/mindo.service" \
    "$data/dbus-1/services/io.github.juanfer_rg.Mindo.service"
rm -rf "${data:?}/gnome-shell/extensions/$uuid"
systemctl --user daemon-reload

if [[ ${1:-} = --purge ]]; then
    rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/mindo" \
        "${XDG_STATE_HOME:-$HOME/.local/state}/mindo" \
        "${XDG_CACHE_HOME:-$HOME/.cache}/mindo"
fi
echo "Removed."
