#!/bin/sh
# Build and test the plugin in containers (nothing installed on the host). Needs podman.
#
#   build/build.sh            the Linux plugin: dist/saveserv.so (Steam Runtime 3 "sniper": glibc 2.31, runs on any
#                             current distribution and the Steam Deck)
#   build/build.sh windows    also dist/saveserv.dll (MinGW cross build)
#   build/build.sh test       build, then tests/run.sh: two simulated devices against a throwaway server
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
[ -e external/SaveServ/Cargo.toml ] || git submodule update --init
podman image exists saveserv-build || podman build -t saveserv-build build
run() { podman run --rm -v "$ROOT:$ROOT:z" -v saveserv-cargo:/opt/cargo/registry -w "$ROOT" saveserv-build "$@"; }
mkdir -p dist
run cargo build --release
cp target/release/libsaveserv_plugin.so dist/saveserv.so
if [ "${1:-}" = windows ]; then
    run cargo build --release --target x86_64-pc-windows-gnu
    cp target/x86_64-pc-windows-gnu/release/saveserv_plugin.dll dist/saveserv.dll
fi
if [ "${1:-}" = test ]; then
    # The server wants a newer Python than the SDK's: the official image (with gcc and curl) runs the test. No
    # network: the plugin's discovery would find real servers on the LAN too, and pair with them.
    podman run --rm --network none -v "$ROOT:$ROOT:z" -w "$ROOT" docker.io/library/python:3.12-bookworm \
        tests/run.sh dist/saveserv.so external/SaveServ/server/saveserv.py
fi
ls -la dist
