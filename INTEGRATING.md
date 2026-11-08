# Adding plugin support to a recomp

The loader comes ready to copy, so the work in a port is its menu rows and
finding where its saves are set up and committed. The reference is XC2 Recomp:
[`hosts/xc2/xc2-recomp.patch`](hosts/xc2/xc2-recomp.patch) (against xc2-recomp
0.1.11). Step 3's details are written for a Dear ImGui menu;
[other menus](#menus-that-arent-dear-imgui) follow it. The interface itself is
in [SPEC.md](SPEC.md).

## 1. The header

Copy [`include/recomp_plugin.h`](include/recomp_plugin.h) into the runtime.
Don't edit it: every port and plugin must agree on it.

## 2. The loader

Copy [`host/rp_loader.c`](host/rp_loader.c) and
[`host/rp_loader.h`](host/rp_loader.h) into the runtime (public domain, Linux,
Windows and macOS code paths; link with `-ldl` on Linux). At boot, before the
game first touches its saves:

```c
rp_host t = {0};
t.port = "My Recomp 1.0";
t.game_id = "mygame";          // pick it once, keep it forever
t.game_title = "My Game";
t.lang = menu_language();      // NULL: English
t.log = my_log;
t.backup_saves = my_backup;    // optional, like save_lock / save_unlock
t.heading = my_heading;        // the row functions, step 3
t.text = my_text;
t.button = my_button;
t.toggle = my_toggle;
t.text_input = my_text_input;
rp_loader_load("<exe folder>/plugins", "<data folder>", &t);
```

The rest of the port calls `rp_loader_tab_count`, `rp_loader_tab_label(i)`,
`rp_loader_draw_tab(i)`, `rp_loader_saves_released(dir)`,
`rp_loader_saves_loading(dir)`, `rp_loader_saves_committed` and
`rp_loader_shutdown(ms)`. Leave `save_format` unset until a release changes the
save's layout ([SPEC.md](SPEC.md#game-ids-and-save-formats)), and check the list
of ids there in case your game already has one.

XC2 predates this loader: its `runtime/plugins.c` does the same job.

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

### Conflicts: take the player to the tab

A save conflict is a question only the player can answer, and they may be on
another page or not in the menu at all. Once per frame while your menu can act
on it:

```c
int tab = rp_loader_attention_tab();
if (tab >= 0) open_plugin_tab(tab);
```

It returns a tab once per request, so the player can leave the page again. A
port with a start screen switches page. One that boots straight into the game
can show `rp_loader_attention_text()`, a line in the menu's language saying what
needs the player, as a notice pointing to the tab.

### Menus that aren't Dear ImGui

The plugin only ever calls your row functions, so any menu can host it. For a
retained-mode UI, such as RmlUi (`recompui`, N64: Recompiled), treat `draw_tab`
as a description of the page:

- While the tab is visible, call `rp_loader_draw_tab` on a timer or once per
  frame. Have the row functions append to a list (kind, id, label, value) rather
  than draw.
- Compare the list with the previous one, and rebuild or update your elements
  only when it changed. The rows change with the sync status.
- When an element is activated, remember its `id`. Have `button` or `toggle`
  return 1 for that id on the next `draw_tab`, then forget it.
- For `text_input`, open your own text field when the row is activated. When the
  player confirms, copy the text into `buf` (NUL-terminated, at most `cap` bytes)
  and return 1 on the next `draw_tab`. `buf` is valid only during that call.

Nothing here runs on another thread: `draw_tab` and the row functions stay on
your UI thread.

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
empty. Each release's `SHA256SUMS` lists the plugin's checksums, and it builds
from source with `build/build.sh`, for ports that would rather build their own.

The server's limit is 16 MiB per save (the folder's files, uncompressed). Above
that, the tab says the save is too large and the game carries on from its local
save, so check what your game's saves weigh.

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
- Its launcher switched to the Saves page once when a conflict came up. Keep
  that with `attention`: switch to the page holding the plugin's rows when it
  goes from `NULL` to a message.

### Rogue Galaxy Recomp (PS2Recomp)

Find where it reads and writes the memory card. If the card is a file or a
folder per save, that file or folder is the save: `save_dir` its folder,
`save_files` the card file(s). Hook `saves_committed` after the card write is
flushed, and `saves_loading` before the game first reads the card.

### FFTA Recomp

The handheld launcher uses the `saveserv` crate directly (Rust, single-file
slots). It doesn't need the plugin.
