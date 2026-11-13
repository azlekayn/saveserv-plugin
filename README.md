# saveserv-plugin

**SaveServ-Plugin** is the game integration framework for recomp, decomp and
native PC games. Its Rust implementation exposes a stable C ABI, usable from C
and C++; game developers using prebuilt libraries do not need Rust installed.
It connects directly to either SaveServ desktop's optional server or the
standalone SaveServ-Server. Existing discovery, server selection and device-wide
pairing are unchanged; the desktop app is optional.

Updated plugins automatically register the game's save folder with SaveServ
Desktop, reusing the plugin's existing sync history and backups. An OS-backed
folder lock gives the game exclusive sync ownership until process exit; the
desktop skips it while open and can sync both ways while closed. No changes to
ABI 1 hosts are required: their existing save lifecycle hooks provide the safe
boundaries. Deploy the rebuilt plugin library to update existing integrations.

See [DESKTOP.md](DESKTOP.md) for the coordination and deployment standard.

SaveServ (the `SaveServ` repository on wingrepo) save sync for recompiled game ports, as a plugin: one
shared library that adds a **SaveServ** tab to a port's in-game menu and
keeps the game's saves in sync with your own server.

- **For players:** put `saveserv.so` (Linux, Steam Deck) or `saveserv.dll`
  (Windows) in the `plugins/` folder next to the game. Open the menu, go to
  the SaveServ tab, **Find server** (or type its address), **Pair this
  device**, and type the PIN on the server's website (the + cover). One
  pairing covers every game on the device.
- **For port maintainers:** support the small C interface in
  [`include/recomp_plugin.h`](include/recomp_plugin.h): load `plugins/`, give
  plugins a menu tab drawn with your own rows, and four save hooks.
  [SPEC.md](SPEC.md) is the contract; [INTEGRATING.md](INTEGRATING.md) walks
  through it, with XC2 Recomp as the worked example
  ([`hosts/xc2/`](hosts/xc2)).

## What the plugin does

- Pairs with a PIN and finds the server on the local network (a UDP probe
  the server answers with its address, then common names).
- Syncs the save folder as one save: its files in one archive, so devices
  never mix half of one save with half of another (SaveServ's folder sync,
  the same format as `saveserv add` / `run`).
- Both ways while the game doesn't hold its saves; uploads only while it runs
  (at most once a minute, plus the last save at quit). A newer save from
  another device waits for the next start.
- On a conflict (changed here and on the server) it asks which to keep. The
  other copy stays on the server as an older revision, and a copy of this
  device's save is kept before anything replaces it.
- Carries its own HTTP and TLS (no `curl` or anything else to install);
  glibc 2.31 or newer on Linux.
- Text in English and Portuguese, following the port's menu language.

## Build

Containers only (podman), nothing installed on the host:

```sh
git submodule update --init
build/build.sh            # dist/saveserv.so
build/build.sh windows    # and dist/saveserv.dll
build/build.sh test       # and the end-to-end test: two devices, a throwaway server
```

The Linux build uses the Steam Runtime 3 SDK, so the result runs on any
current distribution and on the Steam Deck.

## Layout

| | |
|---|---|
| `include/recomp_plugin.h` | The interface (public domain). Ports copy it. |
| `src/lib.rs` | The SaveServ plugin, on the `saveserv` crate (`external/SaveServ`, a submodule). |
| `tests/` | `test_host.c`, a stand-in port that loads a plugin and clicks its rows; `run.sh`, the end-to-end test. |
| `hosts/xc2/` | XC2 Recomp's integration: the patch, and `build.sh` to rebuild an installed XC2 with it. |
| `build/` | The build container and script. |

## Status

| Port | |
|---|---|
| XC2 Recomp 0.1.11 | Working (Linux): `hosts/xc2/`. Windows side written, not yet tested. |
| Pokémon Z-A Recomp | To do: replaces its own SaveServ client, same server data (INTEGRATING.md). |
| Rogue Galaxy Recomp | To do. |

## License

MIT OR Apache-2.0, except `include/recomp_plugin.h`: public domain (CC0).
