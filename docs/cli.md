# Command-line interface (`wrenn-cli`)

`crates/wrenn-cli` provides Wrenn's terminal interface for querying and managing the SQLite library
and playlists with predictable human-readable and `--json` output. It depends only on `wrenn-core`
(no Rune, audio, or platform dependencies), so CLI commands start immediately without initializing
a window, audio backend, or D-Bus connection.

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
| `--data-dir <dir>` / `--data-dir=<dir>` | Store `library.db` and `covers/` directly under `<dir>` (same as the desktop app). Otherwise uses `$XDG_DATA_HOME/wrenn/library.db` and `$XDG_CACHE_HOME/wrenn/covers/`. |
| `-h`, `--help` | Print help for the CLI or the specified command/subcommand and exit `0`. |
| `--` | Stop option parsing; remaining arguments are treated as positional values (useful for names or queries beginning with `-`). |

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Runtime error (not found, ambiguous playlist name, I/O error, database error, invalid playlist file, cancelled scan) |
| `2` | Usage error (unknown command/option, missing or unexpected argument, invalid integer, 0 or negative 1-based position) |
| `3` | Reserved for future playback/control commands when Wrenn is not running |

## Open-window behavior (Part 1 limitation)

SQLite uses WAL mode and a 5-second `busy_timeout`, so CLI read commands (`search`, `tracks`,
`albums`, `artists`, `playlists`, `playlist show`, `folders`) work safely while the desktop window
is open.

In Part 1, write commands (`playlist create|rename|delete|add|remove|move|import`, `folder add|remove`,
`scan`) write directly to SQLite. An already-open Wrenn desktop window will not reflect CLI
playlist or library edits until it restarts (or rescans for folder changes). A follow-up Part 2
control socket will add live playback/queue commands and route CLI writes through the running app
when open.

## Commands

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
  refuses to overwrite an existing file unless `--force` is passed, and writes atomically via a
  temporary file in the target directory followed by rename.

### Music folders and scanning

```sh
wrenn folders
wrenn folder add <dir>
wrenn folder remove <dir>
wrenn scan
```

- `folder add <dir>` resolves `<dir>` to an absolute path, verifies it is an existing directory,
  adds it to `music_folders`, and runs an incremental scan.
- `folder remove <dir>` removes a configured folder and deletes tracks stored only under it
  (playlist entries remain readable as missing, matching the desktop app).
- `scan` and `folder add` run `wrenn_core::scan_cancellable` with the same cover thumbnail cache
  (`covers/`). Progress lines (`Scanning N/M...`) are written to **stderr** while the summary (or
  JSON document) is written to **stdout**. Pressing `Ctrl+C` sets the scanner's cancel flag and
  exits `1` without committing partial writes to SQLite.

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
    "path": "/music/Harbor/01-paper-boats.flac"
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
      "path": "/music/Harbor/01-paper-boats.flac"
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
