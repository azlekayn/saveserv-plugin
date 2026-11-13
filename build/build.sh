#!/bin/sh
# Build and test the plugin in containers (nothing installed on the host). Needs podman.
#
#   build/build.sh            the Linux plugin: dist/saveserv.so (Steam Runtime 3 "sniper": glibc 2.31, runs on any
#                             current distribution and the Steam Deck)
#   build/build.sh windows    also dist/saveserv.dll (MinGW cross build)
#   build/build.sh test       build, then the unit tests and tests/run.sh: two simulated devices against a throwaway server
#   build/build.sh wine       the Windows build, then tests/wine.sh: load and sync under Wine against a throwaway server
#
# dist/SHA256SUMS lists the checksums of what was built, to publish beside it.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
[ -e external/SaveServ/server/saveserv.py ] || git submodule update --init --recursive
podman image exists saveserv-build || podman build -t saveserv-build build
run() { podman run --rm -v "$ROOT:$ROOT:z" -v saveserv-cargo:/opt/cargo/registry -w "$ROOT" saveserv-build "$@"; }
mkdir -p dist
rm -f dist/saveserv.so dist/saveserv.dll dist/SHA256SUMS
run cargo build --release
cp target/release/libsaveserv_plugin.so dist/saveserv.so
if [ "${1:-}" = windows ] || [ "${1:-}" = wine ]; then
    run cargo build --release --target x86_64-pc-windows-gnu
    cp target/x86_64-pc-windows-gnu/release/saveserv_plugin.dll dist/saveserv.dll
    # The loader ports copy has a Windows half of its own: it must at least compile.
    run x86_64-w64-mingw32-gcc -std=c99 -Wall -Wextra -Iinclude -Ihost -c host/rp_loader.c -o target/rp_loader.obj
fi
(cd dist && sha256sum saveserv.* >SHA256SUMS)
if [ "${1:-}" = test ]; then
    run cargo test --lib
    # The server wants a newer Python than the SDK's: the official image (with gcc and curl) runs the test. No
    # network: the plugin's discovery would find real servers on the LAN too, and pair with them.
    podman run --rm --network none -v "$ROOT:$ROOT:z" -w "$ROOT" docker.io/library/python:3.12-bookworm \
        tests/run.sh dist/saveserv.so external/SaveServ/server/saveserv.py
fi
if [ "${1:-}" = wine ]; then
    run x86_64-w64-mingw32-gcc -std=c99 -Wall -Wextra -static -Iinclude -Ihost tests/test_loader.c host/rp_loader.c -o target/test_loader.exe
    mkdir -p target/wine
    cp dist/saveserv.dll target/test_loader.exe target/wine/
    podman image exists saveserv-wine || podman build -t saveserv-wine -f build/Containerfile.wine build
    podman run --rm --network none -v "$ROOT:$ROOT:z" -w "$ROOT" saveserv-wine bash tests/wine.sh target/wine external/SaveServ/server/saveserv.py
fi
ls -la dist
