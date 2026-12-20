#!/bin/bash
# Builds the Debian package in a clean Ubuntu 26.04 container, with podman or
# docker, and checks it with lintian. It does not install anything.
#
# Usage: build-deb.sh [FOLDER]     where to leave it (default: dist)
# Environment:
#   REF   what to build             (default: HEAD, so commit first)
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
output=$(realpath -m "${1:-$root/dist}")
ref=${REF:-HEAD}
cd "$root"

engine=$(command -v podman || command -v docker) || {
    echo "Install podman or docker first." >&2
    exit 1
}
[[ $ref != HEAD || -z $(git status --porcelain) ]] ||
    echo "warning: the changes without a commit are left out" >&2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Not the folder itself: git knows the permissions, and some disks do not.
git archive --prefix=mindo/ -o "$work/mindo.tar" "$ref"

mkdir "$work/context"
"$engine" build -t mindo-builder -f debian/Containerfile "$work/context"
# The libraries stay in a volume, so that the next time is faster.
"$engine" run --rm --security-opt label=disable \
    -v "$work:/work" -v mindo-cargo:/root/.cargo/registry mindo-builder sh -euc '
        mkdir /build
        tar -C /build --no-same-owner -xf /work/mindo.tar
        cd /build/mindo
        dpkg-buildpackage --build=binary --no-sign
        lintian --info --display-info --fail-on error,warning ../*.changes
        mkdir /work/out
        cp ../*.deb /work/out/'
mkdir -p "$output"
cp "$work"/out/*.deb "$output/"
(cd "$output" && sha256sum ./*.deb)
