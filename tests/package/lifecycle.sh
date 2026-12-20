#!/bin/bash
# Installs, upgrades, removes and purges the package in a disposable system,
# with three users: "tester" uses Mindo, "other" has stopped it and "idle" has
# never opened it. It runs as root inside the container that run.sh starts.
set -uo pipefail
[[ -e /run/.containerenv || -e /.dockerenv ]] || { echo "Only in a container" >&2; exit 1; }
deb=$1 newer=$2
export DEBIAN_FRONTEND=noninteractive
failures=0

check() { # WHAT COMMAND...
    local what=$1; shift
    if "$@" > /tmp/check.log 2>&1; then
        echo "ok   $what"
    else
        echo "FAIL $what: $(tail -n 3 /tmp/check.log | tr '\n' ' ')"
        failures=$((failures + 1))
    fi
}
is() { [[ $1 = "$2" ]] || { echo "\"$1\" instead of \"$2\""; return 1; }; }
soon() { for _ in $(seq 60); do "$@" && return; sleep 0.25; done; return 1; }
as() { # USER COMMAND...
    local user=$1 uid; shift; uid=$(id -u "$user")
    setpriv --reuid "$uid" --regid "$uid" --init-groups env -i -C "/home/$user" \
        HOME="/home/$user" USER="$user" LOGNAME="$user" SHELL=/bin/bash LANG=C.UTF-8 \
        PATH=/usr/local/bin:/usr/bin:/bin XDG_RUNTIME_DIR="/run/user/$uid" \
        DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" "$@"
}
fails() { ! "$@"; }
state() { as "$1" systemctl --user is-active mindo.service; }
in_state() { is "$(state "$1")" "$2"; }
pid() { as tester systemctl --user show -P MainPID mindo.service; }
unit_path() { as tester systemctl --user show -P FragmentPath mindo.service; }
shown_by() { as tester mindo status | grep -q "^Shown by: *$1"; }
wallpaper() { as "${1:-tester}" gsettings get org.gnome.desktop.background picture-uri; }
wallpaper_is() { is "$(wallpaper)" "$1"; }
js() {
    as tester gdbus call --session -d io.github.juanfer_rg.MindoTest \
        -o /io/github/juanfer_rg/MindoTest -m io.github.juanfer_rg.MindoTest.Eval "$1"
}
# What is really on the screen, away from the number of the image.
screen_is() {
    js 'T.Main.overview.hide(); await T.sleep(600); await T.shot("/tmp/screen.png")' > /dev/null
    python3 - "$1" << 'EOF'
import json, sys
from PIL import Image
pixel = Image.open('/tmp/screen.png').convert('RGB').getpixel((100, 900))
colours = json.load(open('/images/colours.json'))
name = next((n for n, c in colours.items() if max(abs(a - b) for a, b in zip(c, pixel)) <= 6), None)
wanted = sys.argv[1]
ok = name is not None and (name == wanted or (wanted == 'mindo' and name != 'system'))
print(name, pixel)
sys.exit(not ok)
EOF
}
draws() { is "$(js 'return T.mindo._wallpapers._active')" "('{\"ok\":true,\"result\":$1}',)"; }
log_in() {
    as tester systemctl --user start test-session.target
    # The first time, the Shell has a lot to prepare.
    for _ in 1 2 3 4; do soon js 'return 1' > /dev/null 2>&1 && return; done
    return 1
}
log_out() { as tester systemctl --user stop test-session.target test-shell.service; sleep 1; }
settings_of() { (cd "/home/$1" && find .config/mindo .config/systemd -type f -o -type l | sort | xargs -r ls -l --time-style=+; cat .config/mindo/config.toml) 2> /dev/null | md5sum; }
wallpaper_is_spanned() { wallpaper | grep spanned-; }
program_is() { is "$(as tester readlink "/proc/$(pid)/exe")" "$1"; }
has_window() {
    js "return global.get_window_actors().some(a => a.meta_window.get_wm_class() === '$1')" \
        | grep 'result":true'
}
new_process() { [[ $(pid) != "$old" && $(pid) != 0 ]]; }
wrong_permissions() {
    dpkg -L mindo | grep -v '^/\.$' | while read -r file; do stat -c '%a %F %U:%G %n' "$file"; done \
        | grep -vE '^755 directory root:root|^644 regular file root:root|^755 regular file root:root /usr/bin/mindo'
}
failed_units() { as tester systemctl --user list-units --failed --no-legend --plain | grep -i mindo; }
install() { apt-get install -y -q "$1" > /tmp/apt.log 2>&1; }

# --- The users, before Mindo ---
soon test -S /run/dbus/system_bus_socket
for user in tester other idle; do
    loginctl enable-linger $user
    soon as $user systemctl --user is-active -q default.target
done
system="file:///images/system.png"
as tester gsettings set org.gnome.desktop.background picture-uri "$system"
as tester gsettings set org.gnome.desktop.background picture-uri-dark "$system"
as tester dconf write /org/gnome/shell/welcome-dialog-last-shown-version "'999'"
as tester mkdir -p .local/share/gnome-shell/extensions
cp -r /tests/shell/mindo-test-driver@* /home/tester/.local/share/gnome-shell/extensions/
chown -R tester: /home/tester/.local
as tester dconf write /org/gnome/shell/enabled-extensions "['mindo-test-driver@juanfer-rg.github.io']"
# As the session of GNOME does, in short.
cat > /etc/systemd/user/test-shell.service << 'EOF'
[Unit]
Before=graphical-session.target
[Service]
Type=dbus
BusName=org.gnome.Shell
Environment=MINDO_TEST_SESSION=1 XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland
ExecStart=/usr/bin/gnome-shell --headless --wayland --mode=user --virtual-monitor 1920x1080
ExecStartPost=/usr/bin/systemctl --user set-environment WAYLAND_DISPLAY=wayland-0
EOF
cat > /etc/systemd/user/test-session.target << 'EOF'
[Unit]
Requires=test-shell.service
BindsTo=graphical-session.target
Before=graphical-session.target
EOF
for user in tester other idle; do as $user systemctl --user daemon-reload; done
check "the session starts without Mindo" log_in
find / -xdev \( -path /proc -o -path /tests -o -path /images -o -path /home/tester/.local/share/gnome-shell \) -prune -o -iname '*mindo*' -print > /tmp/before

echo "--- Install"
check "apt installs the file" install "$deb"
check "the package has no missing dependency" apt-get check
check "the installed files match" dpkg --verify mindo
check "the permissions are right" fails wrong_permissions
for user in tester other idle; do check "nothing starts for $user" in_state $user inactive; done
check "nobody gets it enabled" is "$(as idle systemctl --user is-enabled mindo.service)" disabled
check "mindo status does not start it" fails as tester mindo status
check "the manual pages are there" man -w mindo mindo-service mindo-picker

echo "--- Use without the extension, in the same session"
check "a command starts the service" as tester mindo folder add /images/wallpapers
check "it runs as a unit of the package" is "$(unit_path)" /usr/lib/systemd/user/mindo.service
as tester mindo mode monitor
check "it draws with the spanned option" soon shown_by "one image"
check "the wallpaper of GNOME is the one of Mindo" soon wallpaper_is_spanned
check "apt removes it" apt-get remove -y -q mindo
check "the wallpaper of the user is back" wallpaper_is "'$system'"
check "the unit is gone" is "$(as tester systemctl --user show -P LoadState mindo.service)" not-found
check "apt installs it again" install "$deb"

echo "--- After logging in again, with the extension"
log_out; log_in
check "GNOME finds the extension" as tester gnome-extensions info mindo@juanfer-rg.github.io
as tester gnome-extensions enable mindo@juanfer-rg.github.io
check "the automatic start is turned on" as tester mindo autostart on
check "the mode is changed" as tester mindo mode workspace
log_out
check "the service stops with the session" soon in_state tester inactive
log_in
check "the service starts with the session" soon in_state tester active
check "the extension draws" soon shown_by "GNOME Shell extension"
check "the screen shows an image of the folder" soon screen_is mindo
for window in picker settings; do
    check "mindo $window opens its window" as tester mindo $window
    check "  and it is on the screen" soon has_window "io.github.juanfer_rg.Mindo.${window^}"
    pkill -u tester -x mindo-picker; sleep 1
done

echo "--- Upgrade"
as other mindo autostart on
as other systemctl --user stop mindo.service
old=$(pid) settings=$(settings_of tester)
check "apt upgrades it" install "$newer"
check "it is the new version" is "$(dpkg-query -Wf '${Version}' mindo)" "$(dpkg-deb -f "$newer" Version)"
check "the service is a new process" new_process
check "  with the installed program" program_is /usr/bin/mindo-service
check "it stays stopped for other" in_state other inactive
check "it stays stopped for idle" in_state idle inactive
check "the settings are the same" is "$(settings_of tester)" "$settings"
check "the extension still draws" soon shown_by "GNOME Shell extension"
sleep 6 # The extension waits 5 seconds for the service before giving up.
check "the screen shows an image of the folder" screen_is mindo

echo "--- Remove"
check "apt removes it" apt-get remove -y -q mindo
check "no process is left" fails pgrep -a mindo
check "the extension goes back to the wallpaper of GNOME" soon draws false
check "the screen shows the wallpaper of the user" soon screen_is system
check "the setting of GNOME was not changed" wallpaper_is "'$system'"
log_out; log_in
check "a new session starts without it" screen_is system
check "systemd has no failed unit" is "$(failed_units)" ""
check "systemd does not complain about it" bash -c '! journalctl -b --no-pager -p warning --since "-5s" | grep -i "mindo\.service"'
check "the settings are the same" is "$(settings_of tester)" "$settings"

echo "--- Install again"
check "apt installs it again" install "$newer"
log_out; log_in
check "the service starts with the session" soon in_state tester active
check "the screen shows an image of the folder" soon screen_is mindo

echo "--- Purge"
check "apt purges it" apt-get purge -y -q mindo
check "dpkg forgets it" fails dpkg-query -W mindo
check "only the files of the users are left" bash -c "find / -xdev \( -path /proc -o -path /tests -o -path /images -o -path /home \) -prune -o -iname '*mindo*' -print | diff <(grep -v ^/home /tmp/before) -"
check "the settings are the same" is "$(settings_of tester)" "$settings"
check "the screen shows the wallpaper of the user" soon screen_is system

echo "--- With a copy in /usr/local"
dpkg-deb -x "$newer" /tmp/copy
for part in bin lib share; do
    (cd "/tmp/copy/usr" && find $part -type f ! -path '*/doc/*' ! -path '*/man/*' ! -path '*/lintian/*') | while read -r file; do
        command install -D -m "$(stat -c %a "/tmp/copy/usr/$file")" "/tmp/copy/usr/$file" "/usr/local/$file"
    done
done
sed -i 's|/usr/bin/|/usr/local/bin/|' /usr/local/lib/systemd/user/mindo.service \
    /usr/local/share/{applications,dbus-1/services}/*Mindo*
as tester systemctl --user daemon-reload
as tester mindo autostart on
log_out; log_in
check "the copy is in use" soon program_is /usr/local/bin/mindo-service
install "$newer"
check "the package warns about the copy" grep "another copy in /usr/local" /tmp/apt.log
check "the copy is still the one in use" is "$(unit_path)" /usr/local/lib/systemd/user/mindo.service
check "uninstall.sh removes the copy" as tester /scripts/uninstall.sh
check "  and nothing is left in /usr/local" bash -c '! find /usr/local -iname "*mindo*" | grep .'
check "  and the package is complete" dpkg --verify mindo
log_out; log_in
as tester gnome-extensions enable mindo@juanfer-rg.github.io
check "the package turns on the automatic start" as tester mindo autostart on
log_out; log_in
check "the service of the package starts" soon program_is /usr/bin/mindo-service
check "the folders are the same" is "$(as tester mindo folder list)" /images/wallpapers
check "the screen shows an image of the folder" soon screen_is mindo

echo
echo "$failures failed"
exit $((failures > 0))
