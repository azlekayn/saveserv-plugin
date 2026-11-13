#!/bin/bash
# The Windows plugin and host/rp_loader.c under Wine: load, draw, upload from one device and download on another, against
# a throwaway server. This checks the Windows code paths; it is not a test on Windows itself, or in a game.
# Runs inside build/Containerfile.wine (build/build.sh wine does that). Usage: tests/wine.sh <dir with saveserv.dll and
# test_loader.exe> <SaveServ's server/saveserv.py>
set -u
BIN=$1 PY=$2
W=$(mktemp -d)
export WINEDEBUG=-all WINEPREFIX=$W/prefix HOME=$W/home SAVESERV_CONFIG="Z:${W//\//\\}\\w.cfg"
mkdir -p "$HOME" "$W/plugins" "$W/d1" "$W/d2" "$W/s1/sub" "$W/s2"
wineboot -i >/dev/null 2>&1
cp "$BIN/saveserv.dll" "$W/plugins/"; printf junk >"$W/plugins/broken.dll"

SAVESERV_DATA=$W/srv SAVESERV_PORT=8787 SAVESERV_THUMBNAILS=0 python3 -I "$PY" >"$W/srv.log" 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null; wineserver -k 2>/dev/null' EXIT
U=http://127.0.0.1:8787
for _ in $(seq 50); do curl -s $U/api/hello >/dev/null && break; sleep 0.2; done
field() { python3 -c "import json,sys;print(json.load(sys.stdin)['$1'])"; }
web() { curl -sS -b "$W/j" -c "$W/j" -H 'X-SaveServ: 1' -H 'Content-Type: application/json' "$@"; }
web -d '{"name":"t","password":"testtest1"}' $U/web/register >/dev/null
P=$(curl -sS -d '{"name":"wine"}' $U/api/pair)
web -d "{\"pin\":\"$(echo "$P" | field pin)\"}" $U/web/pair >/dev/null
TOKEN=$(curl -sS "$U/api/pair/$(echo "$P" | field id)" | field token)
printf 'server=%s\ntoken=%s\naccount=t\ndevice=wine\n' "$U" "$TOKEN" >"$W/w.cfg"

fails=0
ok() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got [$2] want [$3]"; fails=$((fails + 1)); fi; }
device() { wine "$BIN/test_loader.exe" "Z:$W/plugins" "Z:$W/$1" "Z:$W/$2" 1 2>&1 | tr -d '\r' >>"$W/log"; echo "${PIPESTATUS[0]}"; }

printf from-windows >"$W/s1/main"; printf nested >"$W/s1/sub/slot 1"
ok "device 1 loads and syncs" "$(device d1 s1)" 0
ok "the server has its save" "$(curl -sS -H "Authorization: Bearer $TOKEN" $U/api/saves/loader-test | python3 -c 'import json,sys;print(json.load(sys.stdin)["save"]["rev"])')" 1
ok "device 2 loads and syncs" "$(device d2 s2)" 0
ok "device 2 received the file" "$(cat "$W/s2/main")" from-windows
ok "and the one in a subfolder" "$(cat "$W/s2/sub/slot 1")" nested

[ $fails = 0 ] && echo "all passed" || { echo "$fails failed"; cat "$W/log"; tail -5 "$W/srv.log"; }
exit $fails
