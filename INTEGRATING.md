# Adding plugin support to a recomp

This guide takes a port from nothing to a working **SaveServ** tab. When you're
done, the port loads any plugin in its `plugins/` folder, shows its tab in your
menu, and tells it about the game's saves.

Save sync then needs nothing more from you. The plugin handles pairing, finding
the server, syncing, conflicts and backups. Each player runs their own
[SaveServ](external/SaveServ) server, so you have no service to operate.

| You | Provided |
|---|---|
| Add a page to your menu and draw five kinds of row ([step 3](#3-add-the-menu-tab)) | The header and the loader, ready to copy ([step 1](#1-copy-two-files)) |
| Call the save hooks at the right moments ([step 4](#4-call-the-save-hooks)) | The plugin itself, one binary for every port |

[SPEC.md](SPEC.md) is the exact contract. This guide is the route through it.
Three ports have done this, each in a different way: see
[Worked examples](#worked-examples).

## Before you start

- **Your port can load libraries at run time.** A fully static executable can't
  use `dlopen`.
- **The plugin is built for** x86-64 Linux with glibc 2.31 or newer (including
  Steam Deck) and x86-64 Windows 10 or newer. There's no macOS or ARM build yet,
  though the header and the loader cover macOS.
- **You know where the game's saves live**, and which files make up a save.
- **A save fits the server's limit:** 16 MiB, uncompressed, for all of a save's
  files together.
- **You've checked for a `game_id`.** If another port of your game exists, use
  its id: see [the list in SPEC.md](SPEC.md#game-ids-and-save-formats). If yours
  is new, pick a short lowercase one and never change it, because it's the save's
  name on every player's server.

## 1. Copy two files

From this repository, copy these into your runtime without editing them:

- [`include/recomp_plugin.h`](include/recomp_plugin.h), the interface;
- [`host/rp_loader.c`](host/rp_loader.c) and [`host/rp_loader.h`](host/rp_loader.h),
  the loader.

All three are public domain. Add `rp_loader.c` to your build as C99 or newer,
and link with `-ldl` on Linux:

```cmake
target_sources(my_port PRIVATE runtime/rp_loader.c)
target_link_libraries(my_port PRIVATE ${CMAKE_DL_LIBS})
```

The loader works from C or C++.

## 2. Load plugins at boot

Call `rp_loader_load` once, before the game first touches its saves.

```c
#include "rp_loader.h"

// Your own functions: the log (below) and the rows (step 3).
void my_log(const char *line);
void my_heading(const char *text);
void my_text(const char *text, int warn);
int my_button(const char *id, const char *label, const char *value, const char *desc);
int my_toggle(const char *id, const char *label, int on, const char *desc);
int my_text_input(const char *id, const char *label, char *buf, size_t cap, const char *desc);

void my_plugins_start(const char *plugins_dir, const char *data_dir, const char *language) {
    rp_host t = {0};
    t.port = "My Recomp 1.0";
    t.game_id = "mygame";
    t.game_title = "My Game";
    t.lang = language;          // "en", "pt-BR"; NULL means English
    t.log = my_log;
    t.heading = my_heading;
    t.text = my_text;
    t.button = my_button;
    t.toggle = my_toggle;
    t.text_input = my_text_input;
    rp_loader_load(plugins_dir, data_dir, &t);
}
```

`plugins_dir` is normally `plugins` next to your executable. If you ship a
read-only bundle such as an AppImage, include the plugin inside it and use that
path, since players can't add files there. A missing folder is fine and means
no plugins.

`data_dir` is your port's writable data folder. Each plugin gets
`<data_dir>/plugin-data/<library name>` for its own files. Paths are UTF-8.

The strings and functions you put in `t` must stay valid until
`rp_loader_shutdown` returns, so use literals or long-lived storage.

The fields you can also set:

| Field | When to set it |
|---|---|
| `save_files` | The save folder also holds things that aren't the save. A `NULL`-terminated list of relative paths, such as `{"main", "backup", NULL}`. |
| `backup_saves` | You have your own backups that players restore from. The plugin calls it before replacing the save. Without it, the plugin keeps the last 5 copies in its own data folder. |
| `save_lock`, `save_unlock` | You have a lock that stops the game changing the save. See [step 4](#tell-the-plugin-when-a-save-is-finished). |
| `save_format` | Leave it unset until a release changes the save's layout: [SPEC.md](SPEC.md#game-ids-and-save-formats). |

`lang` is read once, when the plugin loads. SaveServ has English and Portuguese
text and falls back to English.

## 3. Add the menu tab

### The tab

After your own tabs, add one for each of `rp_loader_tab_count()`, named
`rp_loader_tab_label(i)`. Inside it, open a page the way you open your own pages
and call `rp_loader_draw_tab(i)`. It draws by calling your row functions, one
per row, top to bottom.

If your tab switching wraps around, include the plugin tabs in the count. A port
with a start screen can draw the rows there instead of on a tab, as Z-A does.

### The row functions

Draw each row with your menu's own widgets, so fonts, scaling and controller
navigation all match the rest of your menu.

| Function | Draw | Return |
|---|---|---|
| `heading(text)` | A group title. | |
| `text(text, warn)` | A wrapped paragraph, in your warning colour if `warn` is set. | |
| `button(id, label, value, desc)` | An action row, with `value` on its right. | 1 on the frame it's activated |
| `toggle(id, label, on, desc)` | An on/off row. The plugin keeps the state. | 1 on the frame it's flipped |
| `text_input(id, label, buf, cap, desc)` | A row showing `buf`. Activating it lets the player edit the text. | 1 on the frame the player confirms, with the new text in `buf` |

What these have to get right:

- **`id` is a key, never text to display.** It's unique on the tab and stable
  between frames, so use it for controller focus. SaveServ's start with `##`.
- **Copy anything you keep.** Every string, and `buf`, is valid only during that
  call.
- **`value` and `desc` can be `NULL` or empty.** Show `desc` wherever you show
  descriptions, or ignore it.
- **The rows change from frame to frame** as the sync status changes, so don't
  cache a fixed layout.
- **Your font needs the characters.** SaveServ uses `…`, `·` and, in Portuguese,
  accented letters. Dear ImGui's default glyph range doesn't include `…`.

Each of these is real code you can follow: XC2's is
`runtime/ui/plugin_rows.cpp` in [its patch](hosts/xc2/xc2-recomp.patch), about
100 lines.

### Text entry

`text_input` is usually the only new UI, and it's how a player types a server
address. In Dear ImGui, it takes a popup with `ImGui::InputText`, and three
things that are easy to miss:

- **The popup is modal.** While it's open, B or Esc must close the popup and not
  the menu, and L / R must not switch tabs. XC2 checks `plugin_ui_modal()`
  wherever it checks its own confirmation dialog.
- **ImGui only gets characters your window passes on.** Forward
  `SDL_EVENT_TEXT_INPUT` (Win32: `WM_CHAR`) to `io.AddInputCharacter`.
- **SDL3 sends text events only after `SDL_StartTextInput(window)`.** Call it
  from the window thread while `ImGui::GetIO().WantTextInput` is set, and stop
  afterwards. On a Steam Deck in Game Mode, this is also what opens the on-screen
  keyboard.

### Take the player to a conflict

A save conflict is a question only the player can answer, and they might be on
another page. While your menu can act on it, check once per frame on the UI
thread:

```c
void my_open_plugin_tab(int tab);

void my_menu_frame(void) {
    int tab = rp_loader_attention_tab();
    if (tab >= 0) my_open_plugin_tab(tab);
}
```

It returns a tab only once per request, so the player can still leave the page.
`rp_loader_attention_text()` gives a short line in the menu's language saying
what's needed, for a status bar. A port that boots straight into the game can
show that line as a notice pointing to the tab.

SaveServ only detects conflicts at a both-ways sync: at game start, or while a
start screen is open. If the game then saves, the request goes away until the
next start finds the conflict again, so don't depend on it staying up all
session.

### Menus that aren't Dear ImGui

The plugin only ever calls your row functions, so any menu can host it. For a
retained-mode UI such as RmlUi (`recompui` in N64: Recompiled), treat `draw_tab`
as a description of the page. No retained-mode port has done this yet, so
expect to adapt it:

- While the tab is visible, call `rp_loader_draw_tab` on a timer or once per
  frame, with row functions that append to a list (kind, id, label, value)
  instead of drawing.
- Compare the list with the previous one, and update your elements only when it
  changed.
- When an element is activated, remember its `id`. Have `button` or `toggle`
  return 1 for that id on the next `draw_tab`, then forget it.
- For `text_input`, open your own field when the row is activated. When the
  player confirms, copy the text into `buf` during the next `draw_tab`,
  NUL-terminated and at most `cap` bytes, and return 1.

`draw_tab` and the row functions must stay on your UI thread.

## 4. Call the save hooks

This is the step to take the most care over.

### The save rule

**The plugin may only write to the save folder between `saves_released` and
`saves_loading`.** It trusts you about when that is, so a hook in the wrong place
can replace a save the game is using, and the game would then overwrite it or
read a half-replaced file.

A port that boots straight into the game:

```text
rp_loader_load -> saves_loading(dir) -> game runs -> saves_committed ... -> shutdown
                  (last moment the                   (uploads only)
                   save can change)
```

A port with a start screen:

```text
rp_loader_load -> saves_released(dir) -> start screen -> saves_loading -> game runs -> game stops -> saves_released ...
                  (both ways while the screen is open)                   (uploads only)
```

### Where each hook goes

| Hook | Call it | Thread |
|---|---|---|
| `rp_loader_saves_released(dir)` | Whenever the game lets go of its saves: a start screen opens, or the game stops and returns to it. Never while the game has a save loaded. A port that boots straight in doesn't call it. | Any |
| `rp_loader_saves_loading(dir)` | Once per game start, before anything reads the save, and after any crash recovery of your own. | The one that starts the game |
| `rp_loader_saves_committed()` | After each completed save. See below. | Any |
| `rp_loader_shutdown(4000)` | On each clean way out (window closed, game quit), after your last save is on disk. The number is how many milliseconds the last upload may take. | Any |

`dir` is the folder holding the committed saves, absolute. Create it first if it
might not exist on a first run.

`saves_loading` blocks while it syncs, because the save has to be final before
the game reads it. It's usually a moment. An unreachable server costs about 4
seconds, and isn't waited for again for the next minute, but a reachable and very
slow server can take longer. Run it where a wait is acceptable, such as behind a
loading screen, and not on your render thread.

### Tell the plugin when a save is finished

The plugin must never upload half a save. How you guarantee that depends on your
port.

**If the game has a commit you can hook,** call `rp_loader_saves_committed()`
right after it, and set `save_lock` and `save_unlock` to your commit lock if you
have one. While it's held, the game mustn't change the save folder. Don't call
any plugin function while holding it, and hold it only briefly.

**If the game just writes files,** leave the lock `NULL` and poll instead. Treat
a save as finished once its files have stayed the same for a few seconds. Two
of the three ports so far do this:

```c
#include <stdint.h>
#include <sys/stat.h>
#include <time.h>

enum { SETTLE_SECONDS = 5 };
extern const char *const my_save_paths[]; // full paths of the save's files, NULL-terminated

static int watching;
static uint64_t seen;
static time_t changed_at; // 0: nothing waiting to settle

static uint64_t save_stamp(void) {
    uint64_t h = 14695981039346656037ull;
    for (int i = 0; my_save_paths[i]; i++) {
        struct stat st;
        uint64_t size = 0, mtime = 0;
        if (stat(my_save_paths[i], &st) == 0) size = (uint64_t)st.st_size + 1, mtime = (uint64_t)st.st_mtime;
        h = (h ^ size) * 1099511628211ull;
        h = (h ^ mtime) * 1099511628211ull;
    }
    return h;
}

// Right AFTER rp_loader_saves_loading, so a save it just downloaded isn't taken for a new one.
void save_watch_start(void) {
    seen = save_stamp();
    changed_at = 0;
    watching = 1;
}

// About twice a second, on a host thread of your own. Not a guest thread: a game reboot mustn't stop it.
void save_watch_tick(void) {
    if (!watching) return;
    uint64_t now = save_stamp();
    if (now != seen) {
        seen = now;
        changed_at = time(NULL);
    } else if (changed_at && time(NULL) - changed_at >= SETTLE_SECONDS) {
        changed_at = 0;
        rp_loader_saves_committed();
    }
}

// When the game stops, BEFORE rp_loader_saves_released or rp_loader_shutdown: a save still settling is on disk by now.
void save_watch_stop(void) {
    if (watching && (changed_at || save_stamp() != seen)) rp_loader_saves_committed();
    watching = 0;
}
```

If those functions can run on different threads, guard the three variables with
a mutex, and release it before calling the plugin. Call `saves_committed` as
often as saves happen: the plugin spaces uploads at least a minute apart and
sends the last one at shutdown.

### Mistakes to avoid

- Calling `saves_loading` after something has already read the save, such as a
  title-screen preview.
- Calling `saves_released` while a save is loaded, for example when opening a
  pause menu.
- Calling `saves_committed` partway through a multi-file save.
- Calling `shutdown` before your final write.
- Starting the polling watcher before `saves_loading`, so a download counts as a
  new save.
- Skipping a way out when placing `shutdown`. Without it, the last save goes up
  at the next start instead.

## 5. Ship it

Players put `saveserv.so` or `saveserv.dll` in `plugins/`. It needs nothing else
installed, because it carries its own HTTP and TLS. You can also include it in
your release.

Build it yourself with `build/build.sh windows`, which writes both libraries and
their checksums (`SHA256SUMS`) to `dist/`, or use this repository's releases
where one has been published.

A note you can paste into your release:

> Save sync: run your own [SaveServ](https://github.com/azlekayn/SaveServ)
> server, put the plugin in `plugins/`, open the SaveServ tab, and choose
> **Find server** and **Pair this device**. Pairing is once per device, for every
> game that supports it.

## 6. Test it

**Start a server.** In `external/SaveServ/server`, run `docker compose up -d`,
open port 8787 in a browser and create the account.

**Make a second device on one machine.** Run a second copy of the port with its
own data folder and `SAVESERV_CONFIG=/tmp/device2.cfg` set, so it has its own
pairing.

Then go through this list:

- [ ] The log shows `plugins: SaveServ: loaded` and `saveserv: loaded for <your game id>`.
- [ ] The tab draws, and a controller reaches every row.
- [ ] B leaves the text field without closing the menu.
- [ ] **Find server** finds it, and pairing works.
- [ ] Save in game. A new revision appears on the website within about a minute, and the last save appears at quit.
- [ ] The log shows `saveserv: uploaded the save`.
- [ ] The second device gets that save at its next start, and not while its game is running. While it's running, **Sync now** says a newer save is waiting.
- [ ] Change the save on both devices. At the next start, the tab asks which to keep, and the menu takes you there if you added [the conflict check](#take-the-player-to-a-conflict).
- [ ] Choose "Use the server's". The local save is backed up first, and the server's copy goes in place. If the game is already running, that happens at its next start.
- [ ] Turn the server off. The game still starts and plays from its local save.
- [ ] Remove the plugin. The port runs as before.

To test the plugin without a game, `build/build.sh test` runs it in
`tests/test_host.c`, a stand-in port, against a throwaway server.

## Troubleshooting

| What you see | Why, and what to do |
|---|---|
| `plugins: <file>: cannot be loaded` | Wrong architecture, glibc older than 2.31, or Windows older than 10. Linux: `dlerror()` has the reason. |
| `plugins: <file>: not a plugin` | A library in the folder without `recomp_plugin_init`. Harmless. |
| `plugins: <file>: declined to load` | The plugin refused the host. Look for a `saveserv:` line just before it, and see the next rows. |
| `saveserv: no game id or data folder: not loaded` | Set `game_id`. If you aren't using `rp_loader`, set `data_dir` too. |
| `saveserv: save_format has characters it may not` | Use only letters, digits, `.`, `-` and `_`. |
| No tab, and no `plugins:` lines | `plugins_dir` is wrong. |
| Tab is empty | The row functions aren't all set, or you aren't calling `rp_loader_draw_tab` inside the page. |
| Typing does nothing in the text field | See [Text entry](#text-entry). |
| `?` or boxes in the text | Your font is missing those characters. |
| **Find server** finds nothing | The server's UDP port 8787 has to be published and on the same /24 network. The log's `find server:` lines say what it tried. Typing the address always works. |
| `no save folder yet` in the tab | The hook ran without a folder: pass `dir` to `saves_loading` or `saves_released`. |
| The save never uploads in game | `saves_committed` isn't being called, or isn't a minute after the last upload yet. |
| `this save is too large` | Over 16 MiB, or over a reverse proxy's smaller limit: nginx defaults to 1 MiB. Use `save_files` if the folder holds more than the save. |
| A conflict on every start | Something changes the save's files between syncs, such as a timestamp written at boot. Use `save_files` to leave that file out, or don't write it. |

## Replacing a built-in client

If your port already has its own SaveServ client, you can move without players
noticing:

- Keep the same `game_id`. The plugin uses slot `save` holding an uncompressed
  tar of the files sorted by name, with no times or owners, and `save_files` must
  give the same files.
- The pairing carries over if your client used the standard settings file
  (`SAVESERV_CONFIG`, else `<config dir>/saveserv/saveserv.cfg`).
- Carry over your record of the last sync, or a paired device with an unsent save
  will show a false conflict. Before the plugin loads, write
  `<data_dir>/plugin-data/saveserv/state.tsv`, one line per save with four
  tab-separated fields: game id, `save`, revision, SHA-256.

## Worked examples

XC2's integration is in this repository. The others are in those ports' own
repositories.

| | XC2 Recomp | Rogue Galaxy Recomp | Pokémon Z-A Recomp |
|---|---|---|---|
| Code | [`hosts/xc2/xc2-recomp.patch`](hosts/xc2/xc2-recomp.patch) | `src/plugins.cpp` | `runtime/plugins.c`, `runtime/ui/plugin_rows.mm` |
| Start | Boots straight in | Boots straight in | Start screen |
| `saves_released` | Never | Never | Start screen opens, or game stops |
| `saves_loading` | Storage set-up, after crash recovery | Before boot | Just before a boot |
| `saves_committed` | After each commit | Polled, 5 s still | Polled, 5 s still |
| `save_lock` | The commit lock | `NULL` | `NULL` |
| `backup_saves` | Its `save-backup/` rotation | `NULL` | Its Saves page backups |
| `save_files` | `NULL` | `NULL` (the memory card folder) | `{"main", "backup", NULL}` |
| Where the rows go | A menu tab | Settings > Plugins | The Saves page |

XC2 predates `rp_loader`, so its `runtime/plugins.c` does that job by hand. So do
the other two.

FFTA Recomp's handheld launcher is written in Rust and uses the `saveserv` crate
directly, with no plugin. A port with a Rust launcher can do the same:
SaveServ's README, "Adding SaveServ to a launcher".
