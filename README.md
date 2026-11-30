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

Self-hosted save sync for recompiled game ports. There are two parts:

- **A small plugin interface for ports**, [`include/recomp_plugin.h`](include/recomp_plugin.h):
  a C header (public domain) that gives plugins a menu tab and hooks into the
  game's saves. It doesn't depend on SaveServ, and other plugins can use it.
- **SaveServ, its first plugin:** one shared library that adds a **SaveServ**
  tab to the port's in-game menu and keeps the game's saves in sync with
   [SaveServ-Server](https://github.com/azlekayn/SaveServ-Server), either standalone
   or hosted by the SaveServ desktop app.

There is no central service. Each player runs their own server, on a home
machine or a NAS, and their saves stay there.

![The SaveServ rows in Pokémon Z-A Recomp's Saves page, showing the device paired and up to date, with Sync now and Unpair buttons](docs/screenshot.png)

- **For players:** run the server (SaveServ's README), then put `saveserv.so` (Linux, Steam Deck) or `saveserv.dll`
  (Windows) in the `plugins/` folder next to the game. Open the menu, go to
  the SaveServ tab, **Find server** (or type its address), **Pair this
  device**, and type the PIN on the server's website (the + cover). One
  pairing covers every game on the device.
- **For port maintainers:** support the small C interface in
  [`include/recomp_plugin.h`](include/recomp_plugin.h): load `plugins/` (the
  loader in [`host/`](host) is ready to copy), give plugins a menu tab drawn
  with your own rows, and four save hooks. [SPEC.md](SPEC.md) is the contract;
  [INTEGRATING.md](INTEGRATING.md) walks through it, with XC2 Recomp as the
  worked example ([`hosts/xc2/`](hosts/xc2)).

## Why hooks, rather than syncing the folder?

Syncthing, Ludusavi and similar tools work from outside the game, so they can't
tell when a save is complete or whether the game has it loaded. A plugin inside
the port can:

- it uploads after the game finishes a save, not partway through one;
- it never replaces a save the game is holding, because it only writes before
  the game reads its saves;
- a conflict is settled in the game's own menu, with a controller;
- it needs nothing installed or running beside the game on a Steam Deck.

If you already sync your saves with one of those tools and it works for you,
you don't need this.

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
- Stays out of the game's way: a failure inside the plugin is contained, and
  if the server can't be reached the game plays from its local save.
- Warns when the server is plain `http://` on a public address. Keep the server
  on a LAN or VPN, or behind HTTPS (SaveServ's README, "Where it is safe to run").

## Build

Containers only (podman), nothing installed on the host:

```sh
git submodule update --init --recursive
build/build.sh            # dist/saveserv.so
build/build.sh windows    # and dist/saveserv.dll
build/build.sh test       # and the tests: two devices, a throwaway server
build/build.sh wine       # the Windows build, loaded and synced under Wine
```

The Linux build uses the Steam Runtime 3 SDK, so the result runs on any
current distribution and on the Steam Deck.

## Layout

| | |
|---|---|
| `include/recomp_plugin.h` | The interface (public domain). Ports copy it. |
| `host/` | `rp_loader.c` / `.h`: the host side of the interface (public domain). Ports copy it. |
| `src/lib.rs` | The SaveServ plugin, on the `saveserv` crate (`external/SaveServ`, a submodule). |
| `tests/` | `test_host.c`, a stand-in port that loads a plugin and clicks its rows; `test_loader.c`, the same for `host/`; `run.sh` and `wine.sh`, the end-to-end tests. |
| `hosts/xc2/` | XC2 Recomp's integration: the patch, and `build.sh` to rebuild an installed XC2 with it. |
| `hosts/prime/` | PrimeRecomp's integration: the patch, and `build.sh` to rebuild an installed PrimeRecomp with it. |
| `build/` | The build container and script. |

## Status

| Port | How | |
|---|---|---|
| XC2 Recomp 0.1.11 | Plugin | Working on Linux: `hosts/xc2/`. Windows side written, not yet tried in the game. |
| Metroid Prime Remastered (PrimeRecomp 0.1.4) | Plugin | Working on Linux / Steam Deck: `hosts/prime/`. Save is `save/save_0/save.bin` plus PrimeRecomp's `primerecomp.dat` (achievements/completion), synced as one save. |
| Rogue Galaxy Recomp (Linux build) | Plugin | Working on Linux: `src/plugins.cpp` in the RogueGalaxy_Linux_Recomp repository; the page is F1 > Settings > Plugins. Game id `rogue-galaxy`, the memory card folder (`disc/mc0`) as the save. Steam Deck not yet tried. |
| Pokémon Z-A Recomp | Plugin | Working on Linux: `runtime/plugins.c` in its repository, replacing its earlier built-in client with the same server data. |
| FFTA Recomp (handheld launcher) | `saveserv` crate | Syncs from its launcher, without the plugin. |

| Platform | |
|---|---|
| Linux, Steam Deck (x86-64) | Built on the Steam Runtime; tested end to end. |
| Windows 10 or newer (x86-64) | `saveserv.dll` and `host/rp_loader.c` pass a load and a two-device sync under Wine. Not yet tried on Windows itself or in a game. |
| macOS, ARM | The interface and loader cover macOS, but there is no build of this plugin for either yet. |

## License

MIT OR Apache-2.0, except `include/recomp_plugin.h` and `host/`: public domain (CC0).
