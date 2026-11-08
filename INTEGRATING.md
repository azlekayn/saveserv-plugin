# Adding plugin support to a recomp

About 500 lines in a typical port, most of them in two new files. The
reference is XC2 Recomp: [`hosts/xc2/xc2-recomp.patch`](hosts/xc2/xc2-recomp.patch)
(against xc2-recomp 0.1.11). The same steps fit any port with a Dear ImGui
menu; the interface itself is in [SPEC.md](SPEC.md).

## 1. The header

Copy [`include/recomp_plugin.h`](include/recomp_plugin.h) into the runtime.
Don't edit it: every port and plugin must agree on it.

## 2. The loader (`plugins.c`)

At boot, before the game first touches its saves:

- list `plugins/` next to the executable, load each `*.so` / `*.dll`
  (`dlopen(path, RTLD_NOW | RTLD_LOCAL)` / `LoadLibraryW`), find
  `recomp_plugin_init`;
- fill an `rp_host` per plugin: `game_id` (pick it once, keep it forever),
  `game_title`, `port`, `data_dir` (`<data>/plugin-data/<name>`, created),
  `lang`, `log`, and the hooks below;
- keep each returned `rp_plugin` that has the right `abi` and `size`.

Then small dispatchers the rest of the port calls: `plugins_tab_count`,
`plugins_tab_label(i)`, `plugins_draw_tab(i)`, `plugins_saves_loading(dir)`
(sets `save_dir` first), `plugins_saves_committed`, `plugins_shutdown(ms)`.
XC2's `runtime/plugins.c` is 166 lines and can be copied nearly as is; change
the game id, title and paths.

## 3. The menu

- **Tabs.** After the port's own tabs, one per `plugins_tab_count()`. In the
  tab: open the page the way the port's own pages are opened (XC2:
  `opt_begin` / `opt_end`), call `plugins_draw_tab(i)`. The L / R (Q / E) tab
  switching wraps over the larger count.
- **Rows** (`ui/plugin_rows.cpp` in XC2, 99 lines): `heading` → the port's
  group title, `text` → its wrapped text, `button` / `toggle` → its action and
  on/off rows (keyed by `id`, so controller focus works), `text_input` → a
  row that opens a popup with `ImGui::InputText`.
- **The popup is modal.** While it is open, B / Esc must close it, not the
  menu, and L / R must not switch tabs: XC2 checks `plugin_ui_modal()` where
  it checks its own confirmation dialog.
- **Typed text.** ImGui only gets characters if the window passes them on:
  `SDL_EVENT_TEXT_INPUT` → `menu_event_text(e->text.text)` →
  `io.AddInputCharacter` (Win32: `WM_CHAR`). SDL3 sends text events only
  after `SDL_StartTextInput(window)`: start it while
  `ImGui::GetIO().WantTextInput` is set (from the window thread), stop it
  after. On a Steam Deck in Game Mode that also brings up the on-screen
  keyboard.

## 4. The save hooks

Find where the port sets up and commits saves:

| Hook | XC2 (`runtime/fs_host.c`) | A port with a start screen (Pokémon Z-A) |
|---|---|---|
| `saves_released` | never (it boots straight into the game) | the start screen opens; the game stopped |
| `saves_loading` | storage set-up, after crash recovery, before the first save mount | just before the game boots |
| `saves_committed` | after each completed Commit | when polling sees the save folder change and stay still for a few seconds |
| `shutdown(4000)` | window closed, game exit, after `fs_save_flush` | window closed, quit |
| `save_lock` | the commit lock | `NULL` |
| `backup_saves` | a copy into `save-backup/<time>-sync` (its rotation of 3) | a copy into the Saves page's `backup-<date>-sync` |
| `save_files` | `NULL` (the folder is the save) | `{"main", "backup", NULL}` |

Mind the [save rule](SPEC.md#the-save-rule): the plugin only writes to the
save folder between `saves_released` and `saves_loading`. Call
`saves_loading` before anything reads the save, and don't call
`saves_released` while the game has the save loaded.

## 5. Ship it

Players drop `saveserv.so` (Linux, Steam Deck) or `saveserv.dll` (Windows)
into `plugins/`. Nothing else is installed: the plugin carries its own HTTP
and TLS. A port's release can also ship the plugin, or leave `plugins/`
empty.

## 6. Test it

1. Without the game: `build/build.sh test` runs the plugin in
   `tests/test_host.c` (a stand-in port) against a throwaway server, two
   devices. Use it to check a change to the plugin.
2. With the game:
   - the log shows `plugins: SaveServ loaded`;
   - the tab draws, the controller reaches every row, B leaves the text
     field without closing the menu;
   - **Find server** finds it (needs the server's UDP port published:
     SaveServ's README, "Discovery"), pairing works;
   - save in game; the website shows a new revision within a minute (in game,
     uploads wait a minute between them), and the last one at quit;
   - a second device gets that save at its next start, not while its game
     runs (the tab says a newer save is waiting);
   - change the save on both: the tab asks which to keep.

## Notes for specific ports

### Pokémon Z-A Recomp

Its own client (`runtime/saveserv.cpp`, `runtime/ui/saveserv_ui.mm`) goes;
the plugin replaces it with the same server data:

- `game_id` `"za"`, `save_dir` `<data root>/save/save_0`, `save_files`
  `{"main", "backup"}`: the same slot and archive format its client wrote, so
  the history on the server carries on and nothing conflicts.
- The settings file is the same (`SAVESERV_CONFIG`, else
  `<config dir>/saveserv/saveserv.cfg`), so a paired device stays paired.
- Its start screen draws `saveserv_panel_draw` in a fixed-height area: use
  the plugin's rows there instead (an ImGui child with the same row
  functions) and drop the status-dependent heights (`launcher.mm` reads
  `saveserv_status()`).
- Folder polling (`SETTLE_S`) moves from its client into the host: poll the
  two files' size and time while in game, call `saves_committed` once they
  stay still for 5 s. The plugin spaces uploads a minute apart itself.
- `lang`: `"pt-BR"` when its menu is in Portuguese; the plugin has
  Portuguese text.
- `backup_saves` → its existing `backup-<date>-sync` copy, so the Saves page's
  Backups keep working.

### Rogue Galaxy Recomp (PS2Recomp)

Find where it reads and writes the memory card. If the card is a file or a
folder per save, that file or folder is the save: `save_dir` its folder,
`save_files` the card file(s). Hook `saves_committed` after the card write is
flushed, and `saves_loading` before the game first reads the card.

### FFTA Recomp

The handheld launcher uses the `saveserv` crate directly (Rust, single-file
slots). It doesn't need the plugin.
