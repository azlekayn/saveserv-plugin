#!/bin/sh
# Rebuild an installed XC2 Recomp with plugin support (xc2-recomp.patch), in containers: nothing is installed on the
# host. Needs podman, the XC2-Setup AppImage the install was made with, its source zip (or a checkout of the same
# release) and the install folder. The game's generated code comes from the install's object cache, so only the
# runtime is compiled (about a minute); the original executable is kept as xc2.stock.
#
#   hosts/xc2/build.sh <XC2-Setup-*.AppImage> <xc2-recomp source dir> <install dir> [<saveserv.so>]
#
# Two containers, as XC2's own release does it: the runtime library compiles against the Steam Runtime 3 "sniper" SDK
# (glibc 2.31, what the release links against), with the AppImage's clang running in a current Debian (it needs a newer
# glibc than sniper's); the game links with the AppImage's own sysroot, so the cached objects match.
set -eu
APPIMAGE=$(realpath "$1") SRC=$(realpath "$2") INSTALL=$(realpath "$3")
PLUGIN=${4:-}
HERE=$(cd "$(dirname "$0")" && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
SNIPER=registry.gitlab.steamos.cloud/steamrt/sniper/sdk:latest
DEBIAN=docker.io/library/debian:trixie-slim

cd "$W" && "$APPIMAGE" --appimage-extract >/dev/null
R=$W/squashfs-root
cp -r "$SRC" "$W/src"
cd "$W/src"
if ! grep -q plugins_load runtime/boot.c; then
    patch -p1 --quiet <"$HERE/xc2-recomp.patch"
fi
cp "$HERE/../../include/recomp_plugin.h" runtime/recomp_plugin.h

echo "runtime library..."
podman run --rm --mount type=image,source=$SNIPER,destination=/sniper -v "$W:$W:z" -w "$W/src" $DEBIAN \
    "$R/python/bin/python3" tools/build_game.py --make-runtime-lib --version v301 \
    --expected tools/data/expected-xc2-3.0.1.json --toolchain "$R/llvm" --sysroot /sniper --deps "$R/runtime/deps" \
    --ninja "$R/bin/ninja" --out "$W/rtlib" >"$W/rtlib.log" 2>&1 || { tail -30 "$W/rtlib.log"; exit 1; }

echo "game..."
podman run --rm -v "$W:$W:z" -v "$INSTALL:$INSTALL:z" -w "$R" $DEBIAN sh -c "
    '$R/python/bin/python3' recomp/gen.py --exefs '$INSTALL/exefs' --out '$W/gen' --patches recomp/patches-v301.txt &&
    '$R/python/bin/python3' tools/build_game.py --gen '$W/gen' --out '$W/build' --toolchain '$R/llvm' \
        --deps '$R/runtime/deps' --sysroot '$R/llvm/sysroot' --runtime '$R/runtime' --runtime-lib '$W/rtlib/libxc2rt.a' \
        --ninja '$R/bin/ninja' --version v301 --expected tools/data/expected-xc2-3.0.1.json --exefs '$INSTALL/exefs' \
        --romfs '$INSTALL/romfs' --profile '$INSTALL/profile' --object-cache '$INSTALL/build-cache/objects'" \
    >"$W/build.log" 2>&1 || { tail -30 "$W/build.log"; exit 1; }
grep -E 'reused' "$W/build.log" || true

[ -e "$INSTALL/xc2.stock" ] || cp -p "$INSTALL/xc2" "$INSTALL/xc2.stock"
cp "$W/build/xc2" "$INSTALL/xc2"
mkdir -p "$INSTALL/plugins"
[ -n "$PLUGIN" ] && cp "$PLUGIN" "$INSTALL/plugins/saveserv.so"
echo "done: $INSTALL/xc2 (the original: xc2.stock), plugins in $INSTALL/plugins"
