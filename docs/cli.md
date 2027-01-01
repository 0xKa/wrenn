# Command-line interface (`wrenn-cli`)

`crates/wrenn-cli` provides Wrenn's terminal interface for querying and managing the SQLite library
and playlists, and for controlling playback, the play queue, and window actions of a running Wrenn
instance over a Unix domain control socket, with predictable human-readable and `--json` output. It
depends only on `wrenn-core` (no Rune, audio, or platform dependencies), so CLI commands start
immediately without initializing a window, audio backend, or D-Bus connection.

## Dispatch rule and GUI compatibility

`crates/wrenn/src/main.rs` inspects `std::env::args_os()` (converted lossily so non-UTF-8 paths
never panic) at the very top of `main()`, before any Rune call:

- If `--json` appears anywhere before `--`, dispatch to `wrenn_cli::run`.
- Otherwise scan arguments from left to right, skipping `--data-dir <dir>` and `--data-dir=<dir>`.
  Inspect the **first** remaining argument:
  - `--help` or `-h`, any known CLI command name, or a plain word (no `/`, `\`, `.`, or `://`, and
    not an existing path on disk) dispatches to `wrenn_cli::run` and exits with its exit code
    (unknown plain words exit `2` instead of opening a window).
  - **Everything else stays on the desktop GUI path unchanged**, including bare `wrenn`,
    file/folder paths, `file://` URLs, `--version`/`-V`, `--data-dir <dir>` alone, `-- <arg>`, and
    all Rune headless tooling flags (`--snap`, `--scene`, `--tree`, `--script`, `--size`,
    `--settle`, `--list-scenes`).

To open a file or directory whose name equals a CLI command, prefix it with `./` (or pass `--`):

```sh
wrenn ./search
wrenn ./playlists
```

## Global options

Global options are accepted before or after the command (anywhere before `--`):

| Option | Effect |
|---|---|
| `--json` | Emit one JSON document on stdout, and format errors on stderr as `{"error": "..."}`. |
| `--data-dir <dir>` / `--data-dir=<dir>` | Store `library.db`, `previous-covers/`, `covers/`, and `control.sock` directly under `<dir>` (same as the desktop app). Otherwise uses `$XDG_DATA_HOME/wrenn/library.db`, `$XDG_DATA_HOME/wrenn/previous-covers/`, `$XDG_CACHE_HOME/wrenn/covers/`, and `$XDG_RUNTIME_DIR/wrenn/control.sock`, or `%LOCALAPPDATA%\wrenn` on Windows. |
| `-h`, `--help` | Print help for the CLI or the specified command/subcommand and exit `0`. |
| `--` | Stop option parsing; remaining arguments are treated as positional values (useful for names or queries beginning with `-`). |

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Runtime error (not found, ambiguous playlist name, I/O error, database error, invalid playlist file, cancelled scan) |
| `2` | Usage error (unknown command/option, missing or unexpected argument, invalid integer, 0 or negative 1-based position) |
| `3` | Wrenn isn't running (control commands when no instance listens on the socket) |

## Control socket and open-window behavior

Each non-headless Wrenn desktop window listens on a Unix domain control socket (on Windows too, see
`docs/windows.md`):

- With `--data-dir <dir>`: `<dir>/control.sock` (socket mode `0600`, coordinated by `<dir>/control.lock`).
- Without `--data-dir`: `%LOCALAPPDATA%\wrenn\control.sock` on Windows, otherwise
  `$XDG_RUNTIME_DIR/wrenn/control.sock` (creating `$XDG_RUNTIME_DIR/wrenn`
  with mode `0700`), or `/tmp/wrenn-<uid>/control.sock` (mode `0700` dir, refused if it exists as a
  symlink or is owned by another user) when `XDG_RUNTIME_DIR` is unset.
- Paths exceeding the OS Unix socket `sun_path` limit (107 bytes on Linux) are rejected with a clear
  error.

The protocol is one newline-terminated JSON request per connection (max 64 KiB, 2 s server read
deadline, 5 s client timeout), followed by one newline-terminated JSON reply:

- Request: `{"v":1,"cmd":"<name>", ...args}`
- Reply: `{"ok":true,"result":...}` or `{"ok":false,"error":"..."}`

How CLI commands interact with an already-open Wrenn window:

- **Control commands** (`status`, `play`, `pause`, `toggle`, `stop`, `next`, `prev`, `seek`,
  `volume`, `shuffle`, `repeat`, `queue ...`, `open`, `show`, `quit`) talk to the running window
  over the control socket. If no instance is listening for the selected data directory, they print
  `Wrenn isn't running` (or `{"error":"Wrenn isn't running"}` with `--json`) on stderr and exit `3`.
- **Library reads** (`search`, `tracks`, `albums`, `artists`, `playlists`, `playlist show`,
  `folders`) read directly from SQLite (WAL mode with a 5-second `busy_timeout`), so they work fast
  whether or not the window is open.
- **Playlist writes** (`playlist create|rename|delete|add|remove|move|import`) write directly to
  SQLite and then send `{"v":1,"cmd":"library-changed"}` over the control socket (ignoring "not
  running"). When open and idle, Wrenn reloads playlists from SQLite through `wrenn-library`
  (respecting `playlist_seq` so in-flight UI edits aren't reverted) and replies `{"reloaded": true}`.
  If a background scan or initial library load is in progress, Wrenn replies immediately with
  `{"reloaded": false}` so the CLI does not stall, and still reloads playlists as soon as the scan
  or load completes. If you have an uncommitted inline rename or edit open for the same playlist in
  the window, restart Wrenn before editing the same playlist in the window.
- **Cover writes** (`cover set|remove|restore`) change the song's file and SQLite directly, then send
  `{"v":1,"cmd":"tracks-changed"}` (ignoring "not running"). Wrenn replies `{"reloaded": false}` at
  once and reloads its tracks and albums in the background, so the new cover appears without a
  restart.
- **Folder and scan writes** (`scan`, `folder add`, `folder remove`) forward to the running Wrenn
  window when one is listening (using `LibraryCommand::{Rescan, AddFolders, RemoveFolder}`), reply
  immediately once accepted (`status` reports live `scanning` progress), and fall back to running
  directly against SQLite when Wrenn is not running.
- **Single instance:** each non-headless desktop instance holds an exclusive lock on `control.lock`
  for its lifetime (so only the lock holder unlinks a stale `control.sock` after a crash or
  `SIGTERM`). Launching a second GUI instance for the same data directory forwards any paths/URLs as
  an `open` request, sends `show`, and exits `0` on success without opening a second window (or
  exits `1` if the running instance fails to respond). On Wayland, raising/focusing an existing
  window via `wrenn show` or single-instance forwarding is best effort because the compositor may
  refuse focus changes without an activation token. Headless/tooling runs (including
  `--window-script`, `--playground`, `--plan`, `--hot-control`) and live-reload dev runs
  (`rune dev -p wrenn`, `hot` feature, or `RUNE_HOT=1`) neither listen on nor forward to the control
  socket.

## Commands

### Playback, queue, and window control

All of these commands talk to the running Wrenn window (selecting the instance via `--data-dir`, or
the default runtime socket) and exit `3` if Wrenn isn't running:

```sh
wrenn status
wrenn play [<track-id>...]
wrenn play --album <album-id> | --playlist <playlist>
wrenn pause | toggle | stop | next | prev
wrenn seek <pos>
wrenn volume [<n>|+n|-n]
wrenn shuffle [on|off|toggle]
wrenn repeat [off|all|one]
wrenn queue
wrenn queue add <track-id>...
wrenn queue next <track-id>...
wrenn queue remove <position>
wrenn queue clear
wrenn open <path-or-file-url>...
wrenn show
wrenn quit
```

- `play` with no arguments resumes playback (or starts the queue / first library track). With track
  IDs, `--album <album-id>`, or `--playlist <playlist>`, it validates against the app's loaded
  library, replaces the queue, and starts playing from the first track.
- `seek <pos>` accepts absolute seconds (`90`), `m:ss` (`1:30`), `h:mm:ss`, or relative offsets
  (`+10`, `-10`, `-1:30`), clamped to the current track's duration.
- `volume` prints the current volume when given no argument, sets an absolute value (`0`–`100`), or
  adjusts relatively (`+10` / `-10`, clamped to `0`–`100`). Like the slider in the app, it changes
  only the current song, unless "Remember volume for each song" is off in Settings or no song is
  current. Then it changes the volume of every song without its own.
- `queue` lists the play queue in active playback order with 1-based positions, marking the current
  track (`>`). `queue remove <position>` removes the 1-based position.
- `open` resolves local paths and `file://` URLs and applies the same opening behavior as launching
  Wrenn with those arguments (queue/play audio files, import playlists, add folders).
- `show` raises and focuses the existing window (best effort on Wayland).
- `quit` exits the running app cleanly through the same quit path as MPRIS `Quit`.

### Help

```sh
wrenn help [command [subcommand]]
wrenn --help
wrenn <command> --help
```

### Library queries

```sh
wrenn search <query> [--limit N]
wrenn tracks [--album <album-id>] [--artist <name>] [--limit N]
wrenn albums
wrenn artists
```

- `wrenn search` uses `wrenn_core::SearchIndex` and `fold_for_search` (the exact same case- and
  diacritics-insensitive multi-token matching across title, artist, and album as the app's search
  box). Multiple positional words are joined with spaces, so `wrenn search sigur ros` and
  `wrenn search "sigur ros"` are equivalent.
- `wrenn tracks --album <album-id>` lists the album's tracks in disc/track order (exits `1` if the
  album ID does not exist). `--artist <name>` filters by exact case-insensitive artist name.
- Human output uses compact aligned columns with IDs first and durations formatted as `m:ss`
  (`wrenn_core::format_duration`).

### Playlists

```sh
wrenn playlists
wrenn playlist show <playlist>
wrenn playlist create <name>
wrenn playlist rename <playlist> <new-name>
wrenn playlist delete <playlist>
wrenn playlist add <playlist> <track-id>...
wrenn playlist remove <playlist> <position>
wrenn playlist move <playlist> <from> <to>
wrenn playlist import <file>
wrenn playlist export <playlist> <file> [--force]
```

- `<playlist>` accepts a numeric playlist ID or an exact case-insensitive name. If a numeric input
  matches one playlist's ID and another playlist's name, or a name matches more than one playlist,
  the command fails with exit `1` and lists all matching IDs.
- `<position>`, `<from>`, and `<to>` are **1-based** positions matching the `#` column of
  `wrenn playlist show`.
- `playlist add` validates every `<track-id>` before writing so invalid IDs never partially modify
  the playlist.
- `playlist import` supports `.wrenn`, `.m3u`, and `.m3u8` via `wrenn_core::import_playlist_file`.
- `playlist export` accepts `.wrenn`, `.m3u`, or `.m3u8` (exiting `2` for other extensions),
  refuses to overwrite an existing file unless `--force` is passed (atomically linking a temporary
  file into place with `hard_link` when `--force` is omitted, or renaming over the destination with
  `--force`).

### Song covers

```sh
wrenn cover set <track-id> <image> [--fit crop|whole]
wrenn cover remove <track-id>
wrenn cover restore <track-id>
```

- `cover set` saves a JPEG, PNG or WebP image inside the song's file, replacing its current cover.
  When the image isn't square, `--fit crop` (the default) keeps its
  centre and `--fit whole` keeps all of it in its own shape. See "Changing a song's cover" in
  `docs/library.md` for how the file is written.
- `cover remove` deletes the cover from inside the song's file, without asking first. Other
  pictures in the file and images in the folder stay, and one of them may show instead. It exits `1`
  when the song has no cover of its own.
- `cover restore` brings back the cover from before the last change Wrenn made to the song, and
  keeps the current one in turn, so running it again switches back. It exits `1` when there is no
  previous cover, or when another app changed the song's cover since.
- Previous covers are kept for the time chosen in the app's Settings, 30 days by default. Each cover
  command also deletes the ones that are due.

### Music folders and scanning

```sh
wrenn folders
wrenn folder add <dir>
wrenn folder remove <dir>
wrenn scan
```

- `folder add <dir>` resolves `<dir>` to an absolute path, verifies it is an existing directory,
  adds it to `music_folders`, and runs an incremental scan. When a Wrenn window is running, it
  forwards the request to Wrenn's library worker; when offline, pressing `Ctrl+C` cancels the scan
  and rolls back a newly added folder before exiting `1`.
- `folder remove <dir>` removes a configured folder and deletes tracks stored only under it
  (playlist entries remain readable as missing, matching the desktop app). Forwards to the open
  window when running.
- `scan` runs an incremental scan of all configured folders (forwarded to the open window when
  running; offline runs `wrenn_core::scan_cancellable` with progress lines on **stderr**, summary
  or JSON on **stdout**, and clean `Ctrl+C` cancellation).

## Examples

```sh
# Scan a music folder into an isolated data directory
wrenn --data-dir /tmp/wrenn-demo folder add ~/Music/Jazz

# Search with diacritics folding and machine-readable JSON output
wrenn search "sigur ros" --limit 5 --json

# Create a playlist, add tracks, inspect it, and export to .wrenn
wrenn playlist create "Late Night"
wrenn playlist add "Late Night" 1 4 7
wrenn playlist show "Late Night"
wrenn playlist export "Late Night" ~/late-night.wrenn
```

## JSON shapes (`--json`)

Every `--json` command writes a single JSON document to stdout with snake_case keys, integer IDs,
integer `duration_ms`, and absolute filesystem paths as strings. Errors are written to stderr as:

```json
{"error": "playlist not found: 99"}
```

### `search` and `tracks`

`title` is the name of the song's file without its extension, everywhere in the terminal commands.

Array of track objects:

```json
[
  {
    "id": 1,
    "title": "Paper Boats",
    "artist": "The Lanterns",
    "album": "Harbor",
    "album_artist": "The Lanterns",
    "album_id": 1,
    "track_no": 1,
    "disc_no": 1,
    "year": 2024,
    "genre": "Indie",
    "duration_ms": 227000,
    "path": "/music/Harbor/Paper Boats.flac"
  }
]
```

### `albums`

```json
[
  {
    "id": 1,
    "title": "Harbor",
    "album_artist": "The Lanterns",
    "year": 2024,
    "track_count": 2,
    "duration_ms": 422000
  }
]
```

### `artists`

```json
[
  {
    "name": "The Lanterns",
    "album_count": 1,
    "track_count": 2
  }
]
```

### `playlists`, `playlist create`, `playlist rename`

`playlists` returns an array of these objects; `playlist create` and `playlist rename` return one:

```json
{
  "id": 1,
  "name": "Late Night",
  "track_count": 3,
  "created_at": 1760000000,
  "updated_at": 1760000000
}
```

### `playlist show`

```json
{
  "id": 1,
  "name": "Late Night",
  "track_count": 2,
  "created_at": 1760000000,
  "updated_at": 1760000000,
  "entries": [
    {
      "position": 1,
      "track_id": 5,
      "missing": false,
      "title": "Paper Boats",
      "artist": "The Lanterns",
      "album": "Harbor",
      "duration_ms": 227000,
      "path": "/music/Harbor/Paper Boats.flac"
    }
  ]
}
```

### `playlist delete`

```json
{
  "deleted": true,
  "id": 1,
  "name": "Late Night"
}
```

### `playlist add`, `playlist remove`, `playlist move`

```json
{"id": 1, "name": "Late Night", "added": 2, "track_count": 5}
{"id": 1, "name": "Late Night", "removed_position": 2, "track_count": 4}
{"id": 1, "name": "Late Night", "from": 3, "to": 1, "track_count": 4}
```

### `playlist import`

```json
{
  "id": 2,
  "name": "Late Night",
  "total_tracks": 10,
  "matched": 8,
  "missing": 2,
  "matched_by": {
    "exact_path": 5,
    "relative_path": 1,
    "mbid": 1,
    "fingerprint": 0,
    "metadata": 1
  }
}
```

### `playlist export`

```json
{
  "id": 1,
  "name": "Late Night",
  "path": "/tmp/late-night.wrenn",
  "format": "wrenn"
}
```

(`format` is `"m3u8"` for `.m3u`/`.m3u8` files and `"wrenn"` otherwise.)

### `cover set`, `cover remove` and `cover restore`

`width`, `height` and `format` (`"jpeg"` or `"png"`) describe the image as saved. `cover remove` and
`cover restore` print the second shape, where `has_cover` says whether the song shows a cover now,
which can also come from its folder.

```json
{"track_id": 12, "path": "/home/user/Music/a.flac", "width": 1200, "height": 1200, "format": "jpeg"}
{"track_id": 12, "path": "/home/user/Music/a.flac", "has_cover": false}
```

### `folders`

Array of absolute directory path strings:

```json
[
  "/home/user/Music"
]
```

### `scan`

```json
{
  "added": 6,
  "updated": 0,
  "removed": 0,
  "unchanged": 0,
  "failed": 1,
  "skipped_roots": [],
  "cancelled": false,
  "elapsed_ms": 42
}
```

### `folder add` and `folder remove`

Offline:

```json
{
  "path": "/home/user/Music",
  "already_configured": false,
  "scan": {
    "added": 6,
    "updated": 0,
    "removed": 0,
    "unchanged": 0,
    "failed": 1,
    "skipped_roots": [],
    "cancelled": false,
    "elapsed_ms": 42
  }
}
```

```json
{
  "path": "/home/user/Music",
  "removed_tracks": 6
}
```

Forwarded to a running Wrenn window (`scan`, `folder add`, `folder remove`):

```json
{"forwarded": true, "started": true, "already_scanning": false}
{"path": "/home/user/Music", "already_configured": false, "forwarded": true}
{"path": "/home/user/Music", "forwarded": true}
```

### `status`, `play`, `pause`, `toggle`, `stop`, `next`, `prev`, `seek`

```json
{
  "state": "playing",
  "track": {
    "id": 1,
    "title": "Paper Boats",
    "artist": "The Lanterns",
    "album": "Harbor",
    "album_artist": "The Lanterns",
    "album_id": 1,
    "track_no": 1,
    "disc_no": 1,
    "year": 2024,
    "genre": "Indie",
    "duration_ms": 227000,
    "path": "/music/Harbor/Paper Boats.flac"
  },
  "position_ms": 86000,
  "duration_ms": 227000,
  "volume": 75,
  "muted": false,
  "shuffle": false,
  "repeat": "all",
  "queue_position": 1,
  "queue_length": 5,
  "scanning": null
}
```

When stopped, `state` is `"stopped"`, `track` is `null`, and `queue_position` is `null`. While a
background scan is running, `scanning` is `{"scanned": 120, "total": 500}`. `queue_position` is
1-based in active playback order (matching `wrenn queue` and `wrenn queue remove`).

### `volume`, `shuffle`, `repeat`

```json
{"volume": 40, "muted": false}
{"shuffle": true}
{"repeat": "all"}
```

### `queue`

```json
{
  "current_position": 1,
  "length": 2,
  "entries": [
    {
      "position": 1,
      "current": true,
      "track": { "...TrackJson..." }
    }
  ]
}
```

### `queue add`, `queue next`, `queue remove`, `queue clear`

```json
{"added": 2, "queue_length": 5}
{"removed_position": 2, "queue_length": 4}
{"cleared": true, "queue_length": 0}
```

### `open`, `show`, `quit`

```json
{"opened": 2, "audio": 1, "playlists": 1, "folders": 0}
{"shown": true}
{"quitting": true}
```
