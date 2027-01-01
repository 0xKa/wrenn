# Library, scanner, queue, and search (`wrenn-core`)

`crates/wrenn-core` holds Wrenn's pure domain logic: SQLite library persistence, incremental folder
scanning, cover thumbnail caching, the play queue, in-memory search filtering, duration formatting,
and portable `.wrenn` / M3U8 playlist import and export (see `docs/playlists.md`). It has no UI,
audio, or platform dependencies.

## SQLite schema (`library`)

`Library::open(path)` and `Library::open_in_memory()` open SQLite with `foreign_keys = ON`,
`journal_mode = WAL`, `synchronous = NORMAL`, and `busy_timeout = 5000`.

Schema migrations live in `MIGRATIONS` and are tracked via `PRAGMA user_version` (currently `4`).
Opening a database whose `user_version` is newer than this build returns
`Error::UnsupportedSchemaVersion`.

- **v1:** initial schema (`covers`, `albums`, `tracks`, `playlists`, `playlist_entries`, `settings`).
- **v2:** adds nullable `mbid TEXT` (MusicBrainz recording ID) and `idx_tracks_mbid` to `tracks`.
- **v3:** adds `previous_covers` and `previous_cover_pictures`.
- **v4:** adds `song_volumes`.
- **v5:** adds `loudness`.

Tables:

| Table | Purpose |
|---|---|
| `covers` | Deduplicated cover thumbnails keyed by content hash (`id TEXT PRIMARY KEY`, `width`, `height`). |
| `albums` | Stable album IDs keyed by `UNIQUE(title, album_artist)`. Orphaned rows are pruned when tracks move or are removed. |
| `tracks` | Indexed audio files keyed by `UNIQUE(path)` with a foreign key to `albums(id)`, optional `covers(id)`, and optional `mbid` (MusicBrainz recording ID). Upserts use `ON CONFLICT(path) DO UPDATE` so `TrackId` stays stable across rescans. |
| `playlists` | Playlist headers (`id`, `name`, `created_at`, `updated_at`). |
| `playlist_entries` | Ordered entries (`(playlist_id, position)`). Stores a nullable `track_id` (`ON DELETE SET NULL`) plus a metadata snapshot (`path`, `title`, `artist`, `album`, `duration_ms`) so entries remain readable if their file disappears. `Library::commit_scan` (and `upsert_covers_and_tracks`) automatically relink `track_id IS NULL` entries *after* both upserts and missing-file removals in the same transaction using Wrenn's conservative playlist matcher (exact path, configured-folder relative path, MBID captured from removed tracks, conservative ≥2-component suffix without metadata contradiction, and normalized artist + title within ±2 s with album tie-breaking). |
| `settings` | Key/value strings. `music_folders` stores the configured root directories as a `serde_json` string array, `previous_cover_days` how long previous covers are kept, `theme` the app's theme, `cover_colors` what takes its colors from the cover (`off`, `accent` or `full`), `song_volumes` whether each song has its own volume (`on` or `off`), `big_view_controls` (`keep`, `dim` or `hide`), `big_view_wait` (seconds), `big_view_pile`, `big_view_full_screen` and `big_view_keep_awake` (`on` or `off`) the options of the big view, `player_open_wide` and `player_open_narrow` (`on` or `off`) whether the player is open or tucked away in windows of that width, and `window` the window's normal size in logical points and whether it was maximized (`1280x800 maximized`). |
| `previous_covers` | How to undo the last cover change of a song, one row per `path`. `id` is never reused, so an Undo for one change can't undo a later one. See "Previous covers". |
| `song_volumes` | The volume of each song the user gave its own (`path TEXT PRIMARY KEY`, `volume` 1 to 100). Songs without a row play at the volume stored with the playback state. Rows are kept when a song leaves the library, and follow a song renamed in Wrenn, but not a file moved or renamed elsewhere. |
| `loudness` | How loud each song is along the way, for the seek bar (`track_id` → `tracks`, `mtime`, `parts` BLOB: one byte for each of 200 equal parts, 255 for the loudest). A row counts only while `mtime` is still the song's, so a changed file is measured again. Rows go when their song leaves the library. |
| `previous_cover_pictures` | The pictures of each `previous_covers` row to put back, and those to take out, when restoring. |

`Library::peek(path, read)` reads settings read-only, without creating or upgrading the database. The
app uses it to know the window's size before it opens, and the theme before its first frame.

Batch writes (`upsert_tracks`, `upsert_covers_and_tracks`, `commit_scan`, `remove_missing_under`,
`remove_missing_under_excluding`, `remove_folder`, playlist mutations) each run in a single
transaction. `all_tracks()` loads the entire library in one query. `add_folder(root)` and
`remove_folder(root)` manage `music_folders`; `remove_folder` also removes tracks stored under that
folder that are not covered by any remaining folder while keeping playlist entries readable with
`track_id = NULL`.

## Scanner (`scanner`)

`scan(roots, lib, covers_dir, progress)` walks each root with `walkdir` (without following
symlinks) and indexes files whose extension matches (case-insensitively):

`flac`, `mp3`, `opus`, `ogg`, `oga`, `m4a`, `mp4`, `aac`, `wav`, `aiff`, `ape`, `wv`.

Scanning runs in three phases:

1. **Walk & stat:** walks accessible roots and compares each file's `(file_size, mtime)` against
   SQLite. Unchanged files are counted immediately without reading tags or spawning worker threads.
2. **Parallel tag & cover extraction:** when at least 16 files need indexing, tag reading (`lofty`)
   and cover thumbnailing (`image` + `blake3`) run across a scoped pool of `wrenn-scan-*` threads
   capped at roughly half the machine's cores (`(available_parallelism / 2).max(1)`) so the user's
   desktop stays responsive. Cover hashing and folder-cover lookups are deduplicated per hash/folder
   via `OnceLock` so shared album art is decoded once, while distinct covers process in parallel.
   Progress callbacks are emitted on the calling thread via an `mpsc` channel as files finish.
3. **Batched SQLite commit (`Library::commit_scan`):** newly indexed/updated tracks are sorted back
   into deterministic path order, upserted with their covers, missing files under accessible roots
   (excluding any skipped nested roots) are removed, and unlinked playlist entries (including those
   whose files were moved or renamed in this scan) are relinked — all inside a single SQLite
   transaction.

### Safety and incremental rules

- **Missing roots (including nested roots) are skipped safely:** if a root does not exist or is not
  a directory (such as an unmounted drive), `scan` skips that root without deleting its tracks,
  records it in `ScanReport::skipped_roots`, and still scans all other accessible roots. Even when
  an accessible parent root (e.g. `~/Music`) contains a skipped child root (e.g.
  `~/Music/External`), missing-file cleanup excludes every skipped root so the unmounted child's
  tracks are never deleted.
- **Cooperative cancellation:** `scan_cancellable` checks an `AtomicBool` cancel flag between
  walked entries, stat checks, and worker chunks, stopping promptly before phase 3 without writing
  partial state to SQLite (`ScanReport::cancelled = true`).
- **Unchanged files are skipped:** each file's `(file_size, mtime)` (with nanosecond `mtime`
  precision) is compared against the database. Matching files are counted as `unchanged` without
  re-reading tags.
- **Corrupt or unreadable files never panic:** files that fail metadata inspection, tag parsing, or
  have neither tags nor audio properties are skipped and counted in `ScanReport::failed`.
- **Deleted files are removed and moved/renamed files relink:** inside `Library::commit_scan`,
  tracks stored under a scanned root (and not under any skipped root) that were not found on disk
  are removed using path-boundary matching (`Path::starts_with`), not raw string prefixes, and
  playlist relinking runs immediately afterward in the same transaction so moved or renamed files
  stay linked instead of turning `MISSING`.

### Tag fallbacks

Missing or whitespace-only tags fall back to:

- `title` ← file stem (or `"Unknown title"`). It isn't shown, see "Song names"
- `album` ← parent folder name (or `"Unknown album"`)
- `artist` ← `"Unknown artist"`
- `album_artist` ← resolved `artist`

### Song names

A song is called what its file is called, without the extension (`file_title`), so Wrenn and the file
manager always agree. `Track::title`, `PlaylistEntry::title` and `PreviousCover::title` are that name,
worked out from the path when a row is read. The title stored in the file is still in the `title`
columns, and is `tag_title` in Rust. Only playlist files and relinking use it, because it stays the same
when a file is renamed. Search looks at the shown name. Artists and albums come from the tags.

### Cover art

1. Embedded artwork is checked first: `PictureType::CoverFront`, then `PictureType::Other`, then
   the first embedded picture. `lofty` leaves pictures in APE tags (WavPack, Monkey's Audio) as
   unparsed binary items, so `embedded_pictures` reads those itself.
2. Otherwise the track's folder is checked in priority order for `cover.jpg`, `folder.jpg`,
   `front.jpg`, `cover.png`, `folder.png` (exact name first, then case-insensitive fallback),
   cached per directory during the scan.
3. Raw source image bytes are hashed with BLAKE3 to produce `CoverId`. Each unique hash is
   decoded once, scaled down to fit within 256×256 preserving aspect ratio (smaller images are not
   upscaled), converted to RGB (transparent pixels become white), and atomically written as a JPEG
   to `covers_dir/<hash>.jpg`.

These copies are at most 256 px. `song_picture(path)` reads the original again, by the same order, for
showing a cover large.

Covers belong to tracks. `Library::albums()` gives each album the cover most of its tracks have, so
changing one song's cover doesn't change the album's.

### Changing a song's cover (`cover`)

`set_track_cover`, `remove_track_cover` and `restore_cover` change the picture inside the song's
file, then re-index only that track. The app and the CLI both use them.

- **Input:** JPEG, PNG or WebP, detected by content, up to 100 MB and 16,384 px a side.
  `CoverSource` decodes the image upright (EXIF rotation applied) for the preview.
- **Shape:** `CoverFit::Crop { position }` keeps a square; `CoverFit::Whole` keeps the image's own
  shape. Square images are the same either way.
- **What gets embedded:** a JPEG or PNG that needs no change is embedded byte for byte. Anything
  cropped, rotated, longer than 2000 px on a side, or WebP is encoded again: as PNG if it was an
  upright PNG or has transparency (and stays under 10 MB), otherwise as JPEG at quality 92. No tag format has reliable WebP cover support in other players.
- **Which picture:** setting replaces the front cover. Removing takes the picture Wrenn shows and
  keeps other pictures, such as a back cover. Folder images are never touched.
  `preview_cover_removal` reports what would show afterwards. A song without a picture of its own
  fails with `Error::NoEmbeddedCover`.

**The song file is never edited in place.** `Song::prepare` copies it to `.wrenn-cover-<pid>-<n>.tmp` in
the same folder, edits the copy, reads it back to check the cover, tags and duration, syncs it to
disk, and `PreparedSong::swap_in` renames it over the original. A failure at any step deletes the copy and leaves the song
as it was. Permissions and extended attributes (Dolphin's ratings and tags) are kept. A song that is
playing carries on, because the player still holds the old file.

`write_pictures` goes through each format's own `lofty` tag type (`FlacFile`, `Id3v2Tag`, `Ilst`,
`VorbisComments`, `ApeTag`) rather than the generic `Tag`, which drops fields it has no name for.
An ID3v2.3 tag stays 2.3 unless it holds fields only 2.4 can store, such as sort names, which many
taggers write into 2.3 tags anyway. `lofty` drops those when writing 2.3, so Wrenn tries again
with 2.4. If fields would still be lost, the song is refused and left unchanged.
MP4 pictures have no type, so the first one is the cover and the next one takes over when it's
removed. APE files (`.ape`) use the same path as WavPack but are untested: `ffmpeg` can't generate one.

### Previous covers (`previous_covers`)

Every cover change can be undone for a while. Before the song is touched, Wrenn saves the pictures
the change takes out, byte for byte, in `<data dir>/previous-covers/<blake3>`. Songs that shared a
picture share the file. If saving fails, the song isn't changed.

- **Order of a change:** prepare and check the edited copy, save the pictures and the record, swap
  the copy in, delete files nothing refers to anymore, re-index. If the swap fails, the song's
  earlier record comes back. `synchronous = FULL` while saving, so a power cut can't leave a changed
  song without its record.
- **One record per song,** by path. It lists pictures to put back and pictures to take out, so other
  pictures in the file stay, even ones added later. Restoring writes the opposite record, which
  makes the covers swap places and restarts the time. A song that had no cover gets a record too,
  with nothing stored.
- **`restore_cover(lib, paths, id, overwrite)`** compares the cover in the file with the hash the
  last change left. If another app changed it, it fails with `Error::CoverChangedElsewhere` unless
  `overwrite` is set. Undo and the CLI never set it. The restore dialog does, because it shows the
  cover that would be replaced (`preview_cover_restoration`).
- **One process at a time:** every change, restore and deletion holds a lock on
  `<data dir>/previous-covers.lock` from before it reads the song. Otherwise the app and the CLI
  could delete a picture the other still needs if its change fails.
- **Deleting:** `delete_expired_previous_covers` deletes records older than
  `previous_cover_days` (1 to 3650, default 30). The app calls it at start and once a day, and the
  CLI after a cover command. `delete_previous_cover` and `delete_all_previous_covers` are for the
  Saved covers page.
- **Songs moved, renamed or removed outside Wrenn** lose the link to their previous cover. Its record stays with
  `track: None` until it's due, and links up again if the file returns to its path.
- `ensure_previous_cover_thumbnails` makes the thumbnails again after the cache was cleared.

## Renaming songs (`rename`)

`rename_song(lib, paths, id, name)` renames the song's file in its folder, and `undo_song_rename` gives
it back the exact name it had. The app uses them for *Rename…*. There is no terminal command.

- **The name:** `renamed_path` trims it, keeps the file's extension (also if it was typed), and refuses
  an empty name, `/`, control characters and more than 255 bytes, with a sentence the app shows. On
  Windows it also refuses the characters Windows does.
- **Everything follows:** the track keeps its `TrackId`. Its path changes in `tracks`,
  `playlist_entries`, `song_volumes` and `previous_covers`, in one transaction that is only committed
  once the file is renamed. If either fails, both stay as they were. What was stored about a deleted
  file that had the new name goes away.
- **No file is ever replaced:** `RENAME_NOREPLACE` fails if the name is taken, without a gap between
  checking and renaming. Drives that don't support it are checked first. On drives that ignore case,
  "song" can still become "Song".
- **The file's contents don't change,** including the stored title.
- It holds the lock of the previous covers, because a cover change replaces the file at its path.

## Play queue (`queue`)

`Queue` keeps two structures:

- `items: Vec<TrackId>` — the logical queue order.
- `order: Vec<usize>` — a playback permutation of `0..items.len()`, with `order_pos: Option<usize>`
  pointing to the current slot.

Semantics:

- `replace(list, start)` replaces `items` and starts at `start` (default `0`, clamped to end),
  honoring the current shuffle setting.
- `play_next(ids)` inserts immediately after the current track in both `items` and `order`, so
  queued-next tracks play immediately even when shuffle is active.
- `append(ids)` appends to the end of `items` and `order`.
- `remove(index)` keeps the playing track intact when removing before/after it; removing the
  playing track advances to the next track in playback order (or `None` if it was the last).
- `move_item(from, to)` reorders `items` (logical order) and updates `current_index()` so it
  continues pointing to the playing track.
- `move_in_order(from, to)` reorders active playback order (`order` when shuffled, or both `items`
  and `order` when unshuffled) while keeping the currently playing track active and leaving logical
  `items` intact so turning shuffle off restores the logical order. Queue UI views across all
  breakpoints render `playback_iter()` (via `order_index()` / `order_pos()`) and use
  `move_in_order()` and `jump_to_order()`, so displayed order, drag-reorder, and gapless `set_next`
  always match the actual playback order.
- `Repeat::Off` stops at queue boundaries (`None`, leaving current at the boundary); `Repeat::All`
  wraps at both ends (re-shuffling on forward wrap when shuffled, avoiding an immediate repeat of
  the last track when `len > 1`); `Repeat::One` stays on the current track for both `next()` and
  `prev()`.
- `peek_next()` predicts the next track that `next()` will advance to without mutating the queue,
  honoring `Repeat::One`, `Repeat::All` wraparound, and shuffled wraparound so gapless `set_next`
  stays in sync with `Queue::next()`.
- Enabling shuffle keeps the current track playing at `order[0]` and shuffles every other track
  into `order[1..]` using a seedable `fastrand::Rng`, so no track repeats until all tracks have
  played. Disabling shuffle restores `items` order from the current track onward.

## Search index (`search`)

`SearchIndex::new(&[Track])` packs lowercased, NFD diacritics-folded `title\0artist\0album` keys
into a single contiguous `String` with offset slices. `filter(query)` folds and splits `query` on
whitespace and returns the indices of tracks matching every token. Separating fields with `\0`
prevents a single token from matching across field boundaries.

## Test fixtures

`scripts/fixtures` uses `ffmpeg` to generate tiny synthetic audio files (~48 KB total) under
`crates/wrenn-core/tests/fixtures/`: tagged FLAC and MP3 with a shared embedded cover PNG, Ogg
Vorbis and Opus with a `cover.jpg` larger than 256 px, untagged M4A and WAV, and a corrupt `.mp3`.
It also generates `tests/cover-fixtures/` (~60 KB): a short tone in every format covers can be
written to, except `.ape`. Tests copy the fixtures into a temporary directory before scanning or
mutating them.
