#!/bin/sh
# Rebuild PrimeRecomp with plugin support (primerecomp.patch), in containers: nothing is installed on the host.
# Needs podman and a PrimeRecomp v0.1.4 source checkout (the patch is against v0.1.4).
#
#   hosts/prime/build.sh <primerecomp source dir> [<saveserv.so>]
#
# The patch adds the plugin loader, the SaveServ tab and the save hooks, and keeps PrimeRecomp's own
# primerecomp.dat (achievements and completion) in save_files, so it travels with save.bin. The AppImage is built by
# PrimeRecomp's own tools/linux/appimage.sh (Ubuntu 22.04 container, glibc 2.35+).
set -eu
SRC=$(realpath "$1")
PLUGIN=${2:-}
HERE=$(cd "$(dirname "$0")" && pwd)

cd "$SRC"
if [ ! -f runtime/plugins.c ]; then
    patch -p1 --quiet <"$HERE/primerecomp.patch"
fi
mkdir -p build/plugins
[ -n "$PLUGIN" ] && cp "$PLUGIN" build/plugins/saveserv.so
[ -f build/plugins/saveserv.so ] || {
    echo "no build/plugins/saveserv.so: pass the plugin's .so as the second argument" >&2
    exit 1
}

echo "PrimeRecomp AppImage (this takes several minutes)..."
JOBS=${JOBS:-$(nproc)} tools/linux/appimage.sh x86_64
echo "done: $(ls -1 build/dist/PrimeRecomp-*-linux-x86_64.AppImage | tail -1)"
