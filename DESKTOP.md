# SaveServ desktop coordination, version 1

This is additive to **ABI 1** in `include/recomp_plugin.h`. Existing C and C++
hosts need no changes: `saves_loading`, `saves_released`, `saves_committed`, the
save lock and shutdown hooks remain the game-facing contract. The standard
works for recomp, decomp and native PC games, with or without ImGui.

## Connections and pairing

The plugin always connects directly to the selected SaveServ server, whether it
is SaveServ-Server or the optional server hosted by SaveServ Desktop. The desktop
is not a required relay. `Config::default_path()` and the existing shared
`server`, `token`, `account`, `device` keys remain authoritative. Pair one game
on a device and all compatible games share that connection. Hosting does not
automatically select localhost or change the configured destination.

## Automatic game registration

Before the game first reads its saves, the plugin claims its save folder and
writes `<config parent>/games/<folder hash>.json`:

```json
{
  "version": 1,
  "game": "espgaluda2",
  "title": "Espgaluda II",
  "dir": "/absolute/path/to/save",
  "patterns": [],
  "data": "/absolute/path/to/plugin-data/saveserv"
}
```

`patterns` uses the existing folder-sync semantics; empty means all save files.
`data` identifies the existing plugin state and backups, not a new desktop copy.
Registration is atomic and contains **no credentials**. Registration cannot happen
before a game has supplied its save location: launch each game once with the
updated plugin to make it appear in the desktop app.

## Ownership

The folder hash is SHA-256 of its canonical absolute path as UTF-8 (lowercased on
Windows). The lock is `<config parent>/locks/<folder hash>.lock`, exclusively held
using `fs2`'s OS file-locking protocol. Lock files are never deleted to unlock
them: closing the handle or process exit releases ownership, including crashes.

- The plugin claims ownership **before allowing the game to read its save** and
  retains it until process exit, including title/start screens.
- Desktop and CLI try-lock before touching a registered folder. A busy folder
  is skipped, not force-unlocked or downloaded into.
- Desktop may sync registered games both ways only while it owns their folder.
- Do not run two game processes sharing a save folder: the second waits for the
  first owner's lock rather than replacing saves underneath it.
- The existing launcher wrapper releases its startup-sync claim before starting
  a child, allowing a plugin in that child to own the folder. Its later uploads
  skip a plugin-owned folder.

The shared `locks/<sha256("sync-state")>.lock` serializes revision-state
read/modify/write. Acquire the folder lock **before** this lock. Desktop uses
the registered `data/state.tsv` and `data/backups/`; it must never create an
independent baseline for that same integrated save.

`data/sync-context.json` stores `[server, account]`. When this changes, archive
the previous `state.tsv` as `state-before-switch-<timestamp>.tsv` and clear any
pending server-copy choice. Old account/server revision numbers must never be
reused with the new connection. Local save files remain untouched until normal
sync/conflict handling decides what to do.

## Deployment

Build with `build/build.sh windows` for the Linux/Steam Deck `.so` and Windows
`.dll`. Replace the plugin library in each game's existing `plugins/` directory;
keep a backup, close the game first, and leave its game ID, save files, shared
pairing and plugin-data directory unchanged. No game executable rebuild is
necessary for existing ABI 1 integrations.

SaveServ's `tests/desktop.py` exercises the real plugin, CLI and a disposable
server together: automatic registration, active-game exclusion, crash recovery,
shared revision history, account separation and conservative unintegrated sync.
