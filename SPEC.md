# Recomp plugin interface, ABI 1

A small C interface that lets a recompiled game port (the *host*) load
*plugins*: shared libraries that add a tab to the port's in-game menu and hear
about the game's saves. One plugin binary works in every port that implements
it, whatever menu library or version the port uses: the plugin never touches
the port's UI library, it asks the host to draw rows.

The whole interface is one header, [`include/recomp_plugin.h`](include/recomp_plugin.h)
(public domain; copy it into your port). This document is the contract
behind it. To add support to a port, start with [INTEGRATING.md](INTEGRATING.md);
[`host/rp_loader.c`](host/rp_loader.c) implements the host's side of Loading
below.

## Loading

1. At start, before the game first reads its saves, the host looks in
   `plugins/` next to its executable for `*.so` (Linux), `*.dll` (Windows) or
   `*.dylib` (macOS).
2. For each, it loads the library and looks up `recomp_plugin_init`
   (`RP_INIT_SYMBOL`). A library without it is not a plugin: log it and skip it.
3. It calls `recomp_plugin_init(&host)` with an `rp_host` (below). The plugin
   returns an `rp_plugin`, or `NULL` to stay inactive (another ABI, a game it
   doesn't support). The host checks `p->abi == RP_ABI` and
   `p->size >= RP_PLUGIN_MIN_SIZE`.
4. Each plugin gets its own `rp_host`, because `data_dir` differs (see below).

Hosts should load at most a handful of plugins and log what they loaded.

## `rp_host`: what the host provides

| Field | |
|---|---|
| `abi`, `size` | `RP_ABI` and `sizeof(rp_host)`. |
| `port` | The port and its version: `"XC2 Recomp 0.1.11"`. |
| `game_id` | Short, stable id of the game, the same in every port of the same game: `"xc2"`, `"za"`. Plugins use it as a key (SaveServ: the save's name on the server). Never change it once released. See [Game ids and save formats](#game-ids-and-save-formats). |
| `game_title` | Human name: `"Xenoblade Chronicles 2"`. |
| `data_dir` | A folder for this plugin's own files, created by the host. Recommended: `<the port's data folder>/plugin-data/<library name without extension>`. |
| `save_dir` | The folder holding the game's committed saves. May be `NULL` until the first `saves_released` or `saves_loading`. The host may fill it in later; plugins re-read it. |
| `save_files` | `NULL`-terminated list of the files in `save_dir` that make up the save (relative, `/` separators). `NULL` means every regular file below `save_dir` whose name doesn't start with `.`. Use it when the folder also holds things that are not the save (backups, settings). |
| `lang` | The menu's language as a BCP 47 tag (`"en"`, `"pt-BR"`), `NULL` for English. Plugins may read it once, at load, and fall back to English. |
| `log` | One line to the port's log. |
| `backup_saves` | Optional. The host copies the current save into *its own* backups (where its players restore from). The plugin calls it before it replaces the save with another copy. `NULL`: the plugin keeps its own copy in `data_dir`. |
| `save_lock`, `save_unlock` | Optional pair. While held, the game does not change `save_dir`, so a plugin can read a consistent save while the game runs. Hold it briefly. `NULL`: the host has no such lock, and calls `saves_committed` only once the game has finished writing. |
| `heading`, `text`, `button`, `toggle`, `text_input` | The row functions, valid only inside `draw_tab`. See [Rows](#rows). |
| `save_format` | Which layout this build's save has: letters, digits, `.`, `-`, `_`, at most 32 characters. `NULL` or `""`: the game's default. Added after the first ports shipped, so plugins check `size` before reading it. See [Game ids and save formats](#game-ids-and-save-formats). |

Every string and function pointer stays valid until `shutdown` returns.

## `rp_plugin`: what the plugin provides

| Field | Called | |
|---|---|---|
| `abi`, `size` | | `RP_ABI` and `sizeof(rp_plugin)`. |
| `name` | | `"SaveServ"`, for the log. |
| `tab_label` | | The menu tab's name; `NULL` for no tab. |
| `draw_tab()` | UI thread, each frame the tab is shown | Draws the tab's rows. Must not block. |
| `saves_released()` | Any thread | The game does not hold its saves: a start screen opened, or the game stopped. May return before its work is done. |
| `saves_loading()` | The thread that starts the game | The game is about to read its saves. Returns once `save_dir` is final. May block while it works, so hosts don't call it on a render thread. Plugins keep it short, for example by not waiting on a server that just failed to answer. |
| `saves_committed()` | Any thread | The game finished writing a save. Returns at once. |
| `shutdown(max_ms)` | Before a normal exit | Finish pending work (the last upload) for at most `max_ms`, then stop. |
| `attention()` | Any thread, polled | Optional, may be `NULL`. Returns `NULL` while nothing needs the player, otherwise one short line in the menu's language saying what does, such as a save conflict to settle. Valid until the next call; returns at once. When it goes from `NULL` to a message, the host takes the player to this plugin's tab, once, at the first moment it can, and may show the line: a start screen switches to the tab, a port that boots straight into the game shows a notice pointing to it. Added after the first ports shipped, so hosts check `size` before reading it. |

### The save rule

A plugin may **write** to `save_dir` only between `saves_released` (or
start-up) and `saves_loading`. While the game runs it holds the save in
memory and would overwrite any change with its next save, or read a file
half-replaced. While the game runs, plugins only read.

So a host calls:

- `saves_released` whenever the game lets go of its saves: a launcher's start
  screen opening, the game stopping and returning to it. A port that boots
  straight into the game and frees its saves only at exit never calls it.
- `saves_loading` once per game start, before the first read of the save.
  Hooking the port's save-mount set-up is the usual place.
- `saves_committed` after each save: the port's commit, or (a port that
  can't hook writes) after polling sees the save folder change and settle.
- `shutdown` on the clean exit paths (window closed, the game quitting),
  after the port's own last save is on disk.

Writes go through a temporary file renamed over the old one, so a crash
never leaves a torn save file.

## Game ids and save formats

A plugin that moves saves between devices must only ever give a build a save
it can read. Two fields decide that:

- `game_id` names the game. Regions and editions share one id when their saves
  are interchangeable, and get their own (`"mygame-jp"`) when they aren't.
- `save_format` names the save's layout. Leave it `NULL` until you need it.
  Set a new value in a release whose saves older builds can't use, or in a
  port of a game that lays out its saves differently from another port.

Plugins treat each `game_id` and `save_format` pair as a separate save.
SaveServ stores one as `<game_id>--<save_format>`, so a device on the old format
and a device on the new one never receive each other's saves. A port that
changes format and migrates old saves at boot uploads the migrated save as the
new format's first revision; the old format's history stays on the server.

Ids in use, so a new port of the same game picks the same one:

| `game_id` | Game |
|---|---|
| `xc2` | Xenoblade Chronicles 2 |
| `za` | Pokémon Legends: Z-A |
| `rogue-galaxy` | Rogue Galaxy |
| `ffta` | Final Fantasy Tactics Advance |

## Rows

The host draws rows in its own style: its fonts, scaling, colours and
controller navigation. Each call is one row, top to bottom. `id` identifies
an interactive row: unique on the tab and stable across frames (the host uses
it for focus). `desc` is the row's help text, shown where the host shows
descriptions; may be `NULL`.

| Function | |
|---|---|
| `heading(text)` | A group title. |
| `text(text, warn)` | A wrapped paragraph; `warn` in the warning colour. |
| `button(id, label, value, desc)` | An action row; `value` on its right. Returns 1 on the frame it's activated (A, Enter, a click). |
| `toggle(id, label, on, desc)` | An on / off row; the plugin keeps the state. Returns 1 on the frame it's flipped. |
| `text_input(id, label, buf, cap, desc)` | A row showing `buf`. Activating it lets the user edit the text (a text field, and the on-screen keyboard where there is one). Returns 1 on the frame the user confirms; `buf` then holds the new text, NUL-terminated, at most `cap` bytes. |

Strings passed to a row function, and `buf`, are valid only during that call. `value` and `desc` may be `NULL` or empty. `id` is a key: hosts never display it.

A host built on Dear ImGui maps these onto whatever row helpers its menu
already has. `text_input` is the only one that needs something new in most
menus: a popup with `ImGui::InputText`, plus typed characters
(`SDL_EVENT_TEXT_INPUT` / `WM_CHAR`) forwarded to `io.AddInputCharacter`, and
`SDL_StartTextInput` while the field has the keyboard (that brings up the
Steam Deck's keyboard).

## Threads

`draw_tab` runs on the host's UI thread inside its frame. `saves_loading`
may block the thread starting the game. Everything else returns at once;
plugins do their network work on their own threads. The host's own functions
may be called from any thread, except the row functions (inside `draw_tab`
only).

## Writing a plugin

A plugin is a shared library exporting `recomp_plugin_init`
([`tests/fake_plugin.c`](tests/fake_plugin.c) is about the smallest one).
It runs inside someone's game, so:

- Check `host->abi == RP_ABI` and `host->size >= RP_HOST_MIN_SIZE`, and return
  `NULL` if not. Check `size` before reading a field added later.
- Follow [the save rule](#the-save-rule), and treat each `game_id` and
  `save_format` pair as a separate save.
- Never block in `draw_tab`, `saves_committed` or `attention`. Do network work
  on your own threads.
- Never let a crash or an exception cross into the host. In Rust, build with
  unwinding panics and catch them at every exported function.
- Never touch the host's UI library. Draw with the row functions.
- Write only in `data_dir`, and in `save_dir` as the save rule allows. Replace
  files through a temporary file renamed over the old one.

## Versioning

`RP_ABI` changes only for incompatible changes. New fields are added at the
end of a struct; each side checks the other's `size` before reading a field
past the ones of ABI 1. Check a struct's size against `RP_HOST_MIN_SIZE` or
`RP_PLUGIN_MIN_SIZE`, not `sizeof`, so that one built with an earlier header
still loads.

That is a promise to ports: a port built against any version of this header
keeps working with later plugins, and existing fields keep their position and
meaning for as long as `RP_ABI` stays 1. A change that can't keep that promise
raises `RP_ABI`.
