# Playlists (`.wrenn` v1, M3U8, matching, and UI)

Wrenn stores playlists in SQLite (`playlists` and `playlist_entries`, see `docs/library.md`) and
exports/imports them in its own portable `.wrenn` format as well as standard M3U/M3U8.

The format parser, serializer, and matching engine live in `crates/wrenn-core/src/playlist_format.rs`
(pure Rust, zero UI or audio dependencies).

## `.wrenn` format (v1)

A `.wrenn` file is pretty-printed UTF-8 JSON (with a trailing newline) designed to survive moving a
music library to another directory, renaming audio files, or switching machines:

```json
{
  "format": "wrenn-playlist",
  "version": 1,
  "name": "Late night",
  "created": "2026-12-13T01:00:00Z",
  "updated": "2026-12-13T01:05:00Z",
  "tracks": [
    {
      "path": "/home/user/Music/Artist/Album/03 - Song.flac",
      "relative_path": "Artist/Album/03 - Song.flac",
      "title": "Song",
      "artist": "Artist",
      "album": "Album",
      "album_artist": "Artist",
      "track_no": 3,
      "duration_ms": 245000,
      "size": 28123456,
      "fingerprint": "blake3:0123456789abcdef...",
      "mbid": "11111111-2222-3333-4444-555555555555"
    }
  ]
}
```

### Top-level fields

| Field | Type | Required | Description |
|---|---|---|---|
| `format` | `string` | yes | Must be `"wrenn-playlist"`. |
| `version` | `u32` | yes | Major format version. Currently `1`. |
| `name` | `string` | yes | Display name of the playlist (defaults to `"Imported playlist"` if blank). |
| `created` | `string` | no | RFC 3339 UTC creation timestamp (`YYYY-MM-DDTHH:MM:SSZ`). |
| `updated` | `string` | no | RFC 3339 UTC last-modified timestamp (`YYYY-MM-DDTHH:MM:SSZ`). |
| `tracks` | `array` | no | Ordered list of track snapshots (`WrennTrack`). |

### Track entry fields (`tracks[]`)

| Field | Type | Optional / Omitted when | Description |
|---|---|---|---|
| `path` | `string` | always written | Absolute path of the audio file at export time. |
| `relative_path` | `string` | omitted if outside configured folders | Path relative to the deepest matching configured music folder, normalized with `/` separators. |
| `title` | `string` | always written | The title stored in the file, not the file name that Wrenn shows. It finds the song on a computer where the file has another name. |
| `artist` | `string` | always written | Track artist snapshot. |
| `album` | `string` | always written | Album title snapshot. |
| `album_artist` | `string` | omitted for missing entries | Album artist snapshot when linked to a library track. |
| `track_no` | `u32` | omitted if untagged / missing | Track number within the disc. |
| `duration_ms` | `u64` | always written | Track duration in milliseconds. |
| `size` | `u64` | omitted if unreadable / missing | File size in bytes at export time. |
| `fingerprint` | `string` | omitted if unreadable / missing | `"blake3:<64-char lowercase hex>"` of the first 64 KiB (`65_536` bytes) of the audio file (or the entire file if smaller). |
| `mbid` | `string` | omitted if untagged / missing | MusicBrainz recording ID (`ItemKey::MusicBrainzRecordingId`). |

### Versioning and compatibility

- **Forward-compatible minor additions:** unknown fields at either the top level or inside `tracks[]`
  are ignored on import.
- **Major version check:** `parse_wrenn` inspects the `{ format, version }` envelope *before*
  deserializing the full v1 payload. Any file with `version > 1` is rejected with
  `Error::UnsupportedPlaylistVersion { found, supported: 1 }`, even if the newer version changed the
  shape of `tracks[]`. `version == 0` or a wrong/missing `format` returns `Error::InvalidPlaylist`.

## Track matching on import

Each imported entry is matched against the current SQLite library in strict priority order (first
hit wins):

1. **Exact absolute path:** `track.path == entry.path`.
2. **Relative path under configured music folders:** `entry.relative_path` (normalized across `/`
   and `\`, preserving spaces inside segments and rejecting `..`) joined under each configured
   music folder (`folder.join(rel)`).
3. **MusicBrainz recording ID (`mbid`):** case-insensitive match against `tracks.mbid`.
4. **Content fingerprint:** `"blake3:<hex>"` (case-insensitive) over the first 64 KiB. Candidates
   with the same `file_size` as `entry.size` are hashed and checked first so matching stays cheap on
   large libraries; fingerprints are cached per `TrackId` for the duration of the import. If no
   same-size track matches and `duration_ms > 0`, tracks within ±2 s duration are checked next.
5. **Conservative path suffix:** component-aligned `Path::ends_with` match on `entry.relative_path`
   ONLY when the normalized path has at least **two** path components (rejecting bare filenames like
   `01.flac`) AND the candidate does not contradict the entry's metadata (stored title, known artist, or
   duration within ±2 s when present). Running this after MBID and fingerprint ensures common names
   like `Disc 1/01.flac` never preempt stronger identifiers or link unrelated tracks. Suffix ties
   prefer matching folded artist/title and closest duration.
6. **Normalized metadata:** case- and diacritics-folded (`fold_for_search`) `artist` and `title`
   equality, with `duration_ms` within **±2 s** (`2_000` ms; skipped when the imported entry has
   duration `0`, e.g. `#EXTINF:-1`), using folded `album` equality and then smallest duration delta as
   tie-breakers.

Imported durations (both `.wrenn` `duration_ms` and M3U `#EXTINF`) are clamped to
`MAX_IMPORT_DURATION_MS` (1 year in milliseconds) so crafted playlist files cannot overflow duration
totals.

### Missing entries and relinking

- Entries that fail all five rules are **never dropped**. They are stored in `playlist_entries` with
  `track_id = NULL` and their metadata/path snapshot intact, and reported in
  `ImportReport { playlist_id, name, matched_by: MatchCounts, missing }`.
- Missing entries render dimmed under their file's name with a `MISSING` badge and are skipped when playing the playlist.
- When a later scan indexes a matching audio file (or moves/renames a file inside a music folder),
  `Library::commit_scan` (and `Library::upsert_covers_and_tracks`) automatically relinks
  `track_id IS NULL` entries *after* both upserts and missing-file removals in the same SQLite
  transaction, using the conservative matching rules (including MBIDs preserved from tracks removed
  during that scan).

## M3U / M3U8 support

### Export (`export_m3u8`, `export_m3u8_with_tracks`, `export_m3u8_to_file`)

- Writes `#EXTM3U` followed by `#EXTINF:<rounded_secs>,<artist> - <title>` (or `<title>` if artist
  is empty) and the entry path.
- `export_m3u8_to_file` (via `export_m3u8_with_tracks`) refreshes `#EXTINF` metadata and path from
  linked library tracks, falling back to stored entry snapshots for missing entries.
- Defaults to absolute paths (`M3uPathMode::Absolute`); `M3uPathMode::Relative { base_dir }` writes
  paths relative to the playlist file's directory using `/` separators.
- `export_playlist_file` dispatches by file extension: `.m3u` / `.m3u8` exports M3U8, anything else
  exports `.wrenn`.

### Import (`parse_m3u`, `import_m3u_str`, `import_m3u_file`)

- Supports `.m3u` and `.m3u8`, strips UTF-8 BOM, and handles both LF and CRLF line endings.
- Uses `#PLAYLIST:<name>` when present, otherwise falls back to the filename stem.
- Parses `#EXTINF:<secs>,<artist> - <title>` (supporting integer, float, or `-1` durations and
  extended attributes before the comma); ignores all other `#` comment lines.
- Decodes `file://` URLs (including `file://localhost/...` and percent-encoded UTF-8 sequences) and
  resolves relative paths against the playlist file's parent directory.
- Matches entries by resolved exact path (rule 1), relative path under configured folders / suffix
  (rule 2), and `#EXTINF` artist + title (+ ±2 s duration when positive, rule 5). Unmatched entries
  are preserved as missing entries.

## App UI (`crates/wrenn`)

- **Playlists tab (`ui/playlists.rs`):** top toolbar with **New playlist** (inline text field with
  `Enter` to create, `Esc` to cancel) and **Import playlist** (native `open_file` dialog filtered to
  `.wrenn`, `.m3u`, `.m3u8`). Each playlist row provides **Play**, **Rename** (inline text field),
  **Export** (`save_file_with_filter` defaulting to `.wrenn` with `.m3u8` as second filter or by
  chosen extension), and **Delete** (confirmed via an anchored popover).
- **Playlist detail view (`ui/playlists.rs`):** header actions (Play, inline Rename, Export, Delete),
  drag-to-reorder entries via `rune_kit::SortableList` (when search is empty), hover remove button,
  and right-click **Remove from playlist** (working for both linked and missing entries).
- **Track context menu (`ui/menu.rs`):** **Add to playlist** submenu listing all existing playlists
  plus **New playlist…** (switches to Playlists tab and opens the inline creation input seeded with
  that track).
- **Queue sheet (`ui/queue.rs`):** **Save as playlist** button on the queue header (Desktop, Narrow
  expanded, and Small `Up next` tab) saves the current queue as a new playlist (`Queue`, `Queue 2`,
  …).
- **Drag-and-drop & background execution:** dropping `.wrenn`, `.m3u`, or `.m3u8` files on the
  window imports them instead of adding their parent folder as a music folder. All playlist
  database writes, `.wrenn` fingerprinting, imports, and exports execute off the UI thread on
  `wrenn-library` via `LibraryCommand` → `BgEvent` + Rune's `Waker`, showing toast notifications
  such as `"Imported Late night: 48 songs, 2 missing"` and `"Exported to ~/Music/Late night.wrenn"`.
