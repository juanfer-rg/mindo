#!/bin/bash
# Tests the package in disposable containers, with podman: nothing is
# installed in this computer.
#
# Usage: run.sh DEB [SYSTEM...]     where it works (default: ubuntu:26.04)
# Environment:
#   REFUSED where apt must refuse it, because GNOME is another version
#   OUT     where to leave the logs       (default: a new folder in /tmp)
#   SHELL_TESTS=false                     skips the tests of tests/shell
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
deb=$(realpath "$1"); shift
systems=("$@")
[[ $# -gt 0 ]] || systems=(ubuntu:26.04)
read -ra refused <<< "${REFUSED-debian:trixie debian:forky ubuntu:24.04 ubuntu:26.10}"
out=${OUT:-$(mktemp -d /tmp/mindo-package.XXXXXX)}
mkdir -p "$out/context" "$out/packages"
status=0

# An upgrade needs a newer version: the same files with another number.
cp "$deb" "$out/packages/mindo.deb"
newer=$(mktemp -d "$out/newer.XXXXXX")
fakeroot sh -euc '
    dpkg-deb -R "$1" "$2/files"
    sed -i "s/^Version: .*/&+test1/" "$2/files/DEBIAN/control"
    dpkg-deb -b "$2/files" "$3"' sh "$deb" "$newer" "$out/packages/mindo-newer.deb" > /dev/null
[[ -d $out/images ]] || python3 "$root/tests/shell/make_images.py" "$out/images" > /dev/null
chmod -R a+rX "$out"

is_refused() { # SYSTEM LOG
    podman run --rm --security-opt label=disable -v "$out/packages:/packages:ro" \
        "docker.io/library/$1" sh -c \
        'apt-get update -q && echo READY && apt-get install -s -q /packages/mindo.deb' > "$2" 2>&1 \
        && return 1
    grep -q ^READY "$2" && grep -q 'gnome-shell (' "$2"
}
refusals=()
for system in ${refused[@]+"${refused[@]}"}; do
    is_refused "$system" "$out/${system/:/-}-refused.log" & refusals+=($!)
done

for system in "${systems[@]}"; do
    image=mindo-test:${system/:/-}
    log=$out/${system/:/-}
    podman build -q -t "$image" --build-arg "BASE=docker.io/library/$system" \
        -f "$here/Containerfile" "$out/context" > /dev/null || { status=1; continue; }
    container=$(podman run -d --rm --systemd=always --device /dev/dri --security-opt label=disable \
        -v "$out/packages:/packages:ro" -v "$out/images:/images:ro" \
        -v "$root/tests:/tests:ro" -v "$root/scripts:/scripts:ro" "$image")
    # shellcheck disable=SC2064
    trap "podman rm -f -t 1 $container > /dev/null" EXIT
    podman exec "$container" bash /tests/package/lifecycle.sh \
        /packages/mindo.deb /packages/mindo-newer.deb > "$log-lifecycle.log" 2>&1 || status=1
    echo "$system lifecycle: $(grep -c ^ok "$log-lifecycle.log") ok, $(grep -c ^FAIL "$log-lifecycle.log") failed"

    # They look at single frames, so nothing else should be running.
    for job in ${refusals[@]+"${refusals[@]}"}; do
        while kill -0 "$job" 2> /dev/null; do sleep 0.5; done
    done
    if [[ ${SHELL_TESTS:-true} = true ]]; then
        podman exec "$container" systemctl stop "user@$(podman exec "$container" id -u tester)"
        for name in modes scenarios picker settings; do
            podman exec --user tester -e USER=tester -e HOME=/home/tester -e INSTALLED=true \
                -e DYNAMIC="$([[ $name = scenarios ]] && echo true || echo false)" "$container" \
                /tests/shell/run.sh /tmp/mindo-work /images \
                python3 -B "/tests/shell/test_$name.py" /images/colours.json > "$log-$name.log" 2>&1
            result=$?
            [[ $result = 0 ]] || status=1
            echo "$system $name: $(grep -c '^ok' "$log-$name.log") ok, $(grep -c FAIL "$log-$name.log") failed, exit $result"
            podman exec "$container" cat /tmp/mindo-work/out/shell.log > "$log-$name-shell.log"
        done
    fi
    podman rm -f -t 1 "$container" > /dev/null
done
for i in "${!refusals[@]}"; do
    if wait "${refusals[$i]}"; then
        echo "${refused[$i]}: refused, as it should"
    else
        echo "${refused[$i]}: FAIL, not refused because of GNOME Shell"
        status=1
    fi
done
echo "Logs: $out"
exit $status
