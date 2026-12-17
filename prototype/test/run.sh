#!/bin/bash
# Runs a headless GNOME Shell that shares nothing with the user's session:
# private session and system buses, HOME, XDG directories and dconf database.
# The extension manager apps are hidden because the Shell only goes online to
# update extensions when one of them is installed.
#
# Usage: run.sh WORKDIR CONFIG_JSON SCRIPT [ARGS...]
# Environment:
#   MONITORS    virtual monitors            (default "1920x1080 1920x1080")
#   EXTENSIONS  extra extension UUIDs, copied from the user or system folders
#   EXTENSION_DIR  folder searched first for those extensions
#   DYNAMIC     true for dynamic workspaces (default false, 3 workspaces)
#   WALLPAPER   system wallpaper of the isolated session
#   KEYFILE     extra dconf keyfile to load
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

if [[ ${1:-} != --inside ]]; then
    work=$(realpath -m "$1"); config=$(realpath "$2"); shift 2
    rm -rf "$work/session"
    mkdir -p "$work/session"/{home,config,data/gnome-shell/extensions,cache,state,services} "$work/out"
    mkdir "$work/session/home/Desktop"; touch "$work/session/home/Desktop/test-icon.txt"
    mkdir "$work/session/data/applications"
    for app in org.gnome.Extensions com.mattjakeman.ExtensionManager; do
        printf '[Desktop Entry]\nType=Application\nName=Hidden\nExec=true\nHidden=true\n' \
            > "$work/session/data/applications/$app.desktop"
    done
    run=$(mktemp -d /tmp/mindo-run.XXXXXX); chmod 700 "$run"
    s=$work/session

    for uuid in mindo@juanfer-rg.github.io mindo-test-driver@juanfer-rg.github.io ${EXTENSIONS:-}; do
        for dir in ${EXTENSION_DIR:+"$EXTENSION_DIR"} "$here/.." "$here" "$HOME/.local/share/gnome-shell/extensions" /usr/share/gnome-shell/extensions; do
            if [[ -d $dir/$uuid ]]; then
                cp -r "$dir/$uuid" "$s/data/gnome-shell/extensions/"; break
            fi
        done
    done
    cp "$config" "$s/data/gnome-shell/extensions/mindo@juanfer-rg.github.io/config.json"
    cp /usr/share/dbus-1/services/ca.desrt.dconf.service "$s/services/"

    for bus in session system; do
        cat > "$s/$bus.conf" <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$run/$bus-bus</listen>
$([[ $bus = session ]] && echo "<servicedir>$s/services</servicedir>")
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>
CONF
    done

    status=0
    env -i PATH="$PATH" LANG=C.UTF-8 USER="$USER" LOGNAME="$USER" SHELL=/bin/sh \
        HOME="$s/home" XDG_CONFIG_HOME="$s/config" XDG_DATA_HOME="$s/data" \
        XDG_CACHE_HOME="$s/cache" XDG_STATE_HOME="$s/state" XDG_RUNTIME_DIR="$run" \
        XDG_CURRENT_DESKTOP=ubuntu:GNOME XDG_SESSION_TYPE=wayland \
        DBUS_SESSION_BUS_ADDRESS="unix:path=$run/session-bus" \
        DBUS_SYSTEM_BUS_ADDRESS="unix:path=$run/system-bus" \
        MINDO_TEST_SESSION=1 WORK="$work" OUT="$work/out" \
        MONITORS="${MONITORS:-1920x1080 1920x1080}" EXTENSIONS="${EXTENSIONS:-}" \
        DYNAMIC="${DYNAMIC:-false}" WALLPAPER="${WALLPAPER:-}" KEYFILE="${KEYFILE:-}" \
        "$0" --inside "$@" || status=$?
    rm -rf "$run"
    exit $status
fi
shift

dbus-daemon --config-file="$WORK/session/session.conf" --nofork & bus1=$!
dbus-daemon --config-file="$WORK/session/system.conf" --nofork & bus2=$!
shell=
trap 'kill $shell 2>/dev/null; wait $shell 2>/dev/null || true; kill $bus1 $bus2 2>/dev/null || true' EXIT
for _ in $(seq 50); do [[ -S $XDG_RUNTIME_DIR/session-bus && -S $XDG_RUNTIME_DIR/system-bus ]] && break; sleep 0.1; done

enabled="'mindo@juanfer-rg.github.io', 'mindo-test-driver@juanfer-rg.github.io'"
for uuid in $EXTENSIONS; do enabled+=", '$uuid'"; done
{
    cat <<CONF
[org/gnome/shell]
enabled-extensions=[$enabled]
disable-user-extensions=false
welcome-dialog-last-shown-version='999'
[org/gnome/mutter]
dynamic-workspaces=$DYNAMIC
workspaces-only-on-primary=false
[org/gnome/desktop/wm/preferences]
num-workspaces=3
[org/gnome/desktop/interface]
enable-animations=true
[org/gnome/desktop/background]
picture-uri='file://$WALLPAPER'
picture-uri-dark='file://$WALLPAPER'
picture-options='zoom'
CONF
} | dconf load /
[[ -n $KEYFILE ]] && dconf load / < "$KEYFILE"

args=()
for m in $MONITORS; do args+=(--virtual-monitor "$m"); done
gnome-shell --headless --wayland --no-x11 --mode=user --force-animations "${args[@]}" > "$WORK/out/shell.log" 2>&1 & shell=$!
export SHELL_PID=$shell

for _ in $(seq 150); do
    gdbus call --session -d io.github.juanfer_rg.MindoTest -o /io/github/juanfer_rg/MindoTest \
        -m io.github.juanfer_rg.MindoTest.Eval 'return 1' >/dev/null 2>&1 && break
    kill -0 $shell || { tail -30 "$WORK/out/shell.log"; exit 1; }
    sleep 0.2
done
"$@"
