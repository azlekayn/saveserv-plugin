#!/bin/sh
# End-to-end test of the plugin against a throwaway SaveServ server: two devices, their own settings and save folders,
# nothing of a real server or a real save touched. Run it without a network (podman run --network none; build/build.sh
# test does): discovery would otherwise find real servers on the LAN as well. Runs inside the build container (build/plugin.sh test), which has
# python3, curl and a C compiler. Usage: tests/run.sh <saveserv.so> <SaveServ's server/saveserv.py>
set -u
SO=$1 PY=$2
T=$(mktemp -d)
PORT=8787   # the discovery default; the container has its own network
URL=http://127.0.0.1:$PORT
HERE=$(cd "$(dirname "$0")" && pwd)
cc -O1 -Wall -o "$T/host" "$HERE/test_host.c" -ldl || exit 1
fails=0
ok() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got [$2] want [$3]"; fails=$((fails + 1)); fi; }
run() { echo "---- $*" >>"$T/log"; "$@" >>"$T/log" 2>&1; }

SAVESERV_DATA=$T/srv SAVESERV_PORT=$PORT SAVESERV_THUMBNAILS=0 SAVESERV_URL=http://localhost:$PORT python3 -I "$PY" >"$T/srv.log" 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null; [ $fails = 0 ] && rm -rf "$T"' EXIT
for i in $(seq 50); do curl -s "$URL/api/hello" >/dev/null && break; sleep 0.1; done
J=$T/cookies
curl -sS -c "$J" -H 'X-SaveServ: 1' -H 'Content-Type: application/json' -d '{"name":"tester","password":"testtest1"}' "$URL/web/register" >/dev/null

# dev <name> <commands...>: the plugin with this device's settings, data and save folder
dev() { d=$1; shift; mkdir -p "$T/$d/save"; SAVESERV_CONFIG=$T/$d.cfg "$T/host" "$SO" "$T/$d/data" "$T/$d/save" "$@"; }
# pair <name>: the device asks for a PIN, the website takes it
pair() {
    rm -f "$T/$1.pin"
    dev "$1" click "##ss_find" until "(##ss_found0)" 10 click "##ss_found0" until "Server found" 10 click "##ss_pair" pin "$T/$1.pin" \
        until "Paired with" 30 >>"$T/log" 2>&1 &
    p=$!
    for i in $(seq 100); do [ -s "$T/$1.pin" ] && break; sleep 0.1; done
    curl -sS -b "$J" -H 'X-SaveServ: 1' -H 'Content-Type: application/json' -d "{\"pin\":\"$(cat "$T/$1.pin")\"}" "$URL/web/pair" >/dev/null
    wait $p
}
srv_sha() { curl -s -H "Authorization: Bearer $(sed -n 's/^token=//p' "$T/a.cfg")" "$URL/api/saves/test" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("save",{}).get("sha256",""))'; }

# discovery finds the server by its UDP answer and lists the address it announces
pair a; ok "a: found and paired" "$?" 0
ok "a: server from discovery" "$(sed -n 's/^server=//p' "$T/a.cfg")" "http://localhost:$PORT"

# a: a save made before the game reads it is uploaded at saves_loading
printf main-1 >"$T/a/save/main"; printf backup-1 >"$T/a/save/backup"
run dev a loading until "Save sent" 5
ok "a: uploaded at start" "$(srv_sha)" "$(python3 - "$T/a/save" <<'EOF'
import hashlib, sys, os
# the expected archive, written the way Pokemon Z-A Recomp's tar_pack writes it
def hdr(name, size):
    h = bytearray(512)
    h[:len(name)] = name.encode()
    h[100:108] = b"0000644\0"; h[108:116] = b"0000000\0"; h[116:124] = b"0000000\0"
    h[124:136] = b"%011o\0" % size; h[136:148] = b"00000000000\0"
    h[148:156] = b" " * 8; h[156:157] = b"0"; h[257:265] = b"ustar\x0000"
    h[148:155] = b"%06o\0" % sum(h)
    return bytes(h)
out = b""
for n in sorted(os.listdir(sys.argv[1])):
    d = open(os.path.join(sys.argv[1], n), "rb").read()
    out += hdr(n, len(d)) + d + b"\0" * ((512 - len(d) % 512) % 512)
out += b"\0" * 1024
print(hashlib.sha256(out).hexdigest())
EOF
)"

# b: pairs to the same account and receives the save while the game doesn't hold it
pair b
run dev b released until "Save received" 10
ok "b: received main" "$(cat "$T/b/save/main" 2>/dev/null)" "main-1"
ok "b: received backup" "$(cat "$T/b/save/backup" 2>/dev/null)" "backup-1"

# in game, a newer server save is not written over the save the game holds
run dev b loading sleep 3000 click "##ss_sync" until "newer save" 10 &
B=$!
sleep 1.5
printf main-2 >"$T/a/save/main"
run dev a loading committed shutdown 8000
wait $B; ok "b: in game, told of the newer save" "$?" 0
ok "b: in game, no download" "$(cat "$T/b/save/main")" "main-1"
run dev b released until "Save received" 10
ok "b: received at the next release" "$(cat "$T/b/save/main")" "main-2"

# both changed: a conflict; keeping the server's copy puts it in place and keeps b's as a backup
printf main-3a >"$T/a/save/main"; run dev a loading committed shutdown 8000
printf main-3b >"$T/b/save/main"
run dev b released until "changed here and on" 10 attention 1 click "##ss_keep_server" until "Save received" 10 attention 0
ok "b: a conflict asks for the player, until settled" "$?" 0
ok "b: conflict, server's kept" "$(cat "$T/b/save/main")" "main-3a"
ok "b: its own copy kept aside" "$(tar -xOf "$T/b/data/backups/test/$(ls -t "$T/b/data/backups/test" | head -1)" main)" "main-3b"

# a host with save_files: only those files are the save
mkdir -p "$T/c/save"; printf x >"$T/c/save/main"; printf junk >"$T/c/save/notes.txt"
SAVESERV_CONFIG=$T/a.cfg "$T/host" "$SO" "$T/c/data" "$T/c/save" --files backup,main released sleep 1500 until "Paired with" 5 >>"$T/log" 2>&1
ok "c: listed files only" "$(cat "$T/c/save/notes.txt")" "junk"

# save_format: another format is another save on the server, and the default format's save is left alone
before=$(srv_sha)
mkdir -p "$T/f/save"; printf format-2 >"$T/f/save/main"
TEST_SAVE_FORMAT=2 SAVESERV_CONFIG=$T/a.cfg "$T/host" "$SO" "$T/f/data" "$T/f/save" loading until "Save sent" 10 >>"$T/log" 2>&1
ok "f: uploaded under its own format" "$(curl -s -H "Authorization: Bearer $(sed -n 's/^token=//p' "$T/a.cfg")" "$URL/api/saves/test--2" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("save",{}).get("rev",0))')" "1"
ok "f: the default format's save untouched" "$(srv_sha)" "$before"
SAVESERV_CONFIG=$T/a.cfg TEST_SAVE_FORMAT=../x "$T/host" "$SO" "$T/f/data" "$T/f/save" draw >>"$T/log" 2>&1
ok "f: an unsafe format is refused" "$?" 2

# a port built with the first header (no save_format) still loads and syncs
mkdir -p "$T/o/save"
TEST_OLD_HOST=1 SAVESERV_CONFIG=$T/a.cfg "$T/host" "$SO" "$T/o/data" "$T/o/save" loading until "Save received" 10 >>"$T/log" 2>&1
ok "o: the first header's hosts still work" "$?" 0

# the loader a port can copy: real plugin, plus a broken library and a library that isn't a plugin
mkdir -p "$T/l/plugins" "$T/l/data" "$T/l/save"
cp "$SO" "$T/l/plugins/saveserv.so"; printf junk >"$T/l/plugins/broken.so"; cp /lib/x86_64-linux-gnu/libz.so.1 "$T/l/plugins/notplugin.so"
cc -std=c99 -D_DEFAULT_SOURCE -O1 -Wall -Wextra -I"$HERE/../include" -I"$HERE/../host" -o "$T/loader" "$HERE/test_loader.c" "$HERE/../host/rp_loader.c" -ldl
SAVESERV_CONFIG=$T/l.cfg "$T/loader" "$T/l/plugins" "$T/l/data" "$T/l/save" 1 >>"$T/log" 2>&1
ok "l: the host loader" "$?" 0
ok "l: no plugins folder is fine" "$(SAVESERV_CONFIG=$T/l.cfg "$T/loader" "$T/l/none" "$T/l/data" "$T/l/save" 0 >/dev/null 2>&1; echo $?)" 0

# the loader takes the player to a tab once per request, and still loads a plugin built with the first header
cc -std=c99 -D_DEFAULT_SOURCE -O1 -Wall -Wextra -shared -fPIC -I"$HERE/../include" -o "$T/fake.so" "$HERE/fake_plugin.c"
cc -std=c99 -D_DEFAULT_SOURCE -O1 -Wall -Wextra -I"$HERE/../include" -I"$HERE/../host" -o "$T/attention" "$HERE/test_attention.c" "$HERE/../host/rp_loader.c" -ldl
mkdir -p "$T/a2/plugins"; cp "$T/fake.so" "$T/a2/plugins/"
"$T/attention" "$T/a2/plugins" "$T/a2/data" >>"$T/log" 2>&1
ok "l: attention, once per request" "$?" 0
FAKE_OLD=1 "$T/attention" "$T/a2/plugins" "$T/a2/data" >>"$T/log" 2>&1
ok "l: a plugin from the first header loads, and never asks" "$?" 0

# unpair
run dev a click "##ss_unpair" click "##ss_unpair" until "Unpaired" 5
ok "a: unpaired" "$(grep -c '^token=' "$T/a.cfg")" "0"

[ $fails = 0 ] && echo "all passed" || { echo "$fails failed; log: $T/log"; head -60 "$T/log"; echo ...; cat "$T/srv.log" | tail -5; }
exit $fails
