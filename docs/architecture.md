# Architecture

Wrenn is a lightweight desktop music player for local files. It indexes a music library into
SQLite, plays through a queue, and imports and exports playlists in its own `.wrenn` format.
It targets Linux first (KDE Plasma on Wayland), with macOS and Windows later.

## Crates

| Crate | Status | Holds | May depend on |
|---|---|---|---|
| `crates/wrenn-core` | implemented (library, scanner, covers, queue, search, playlists, paths) | Library model and SQLite index (schema v5), incremental folder scanner and cover cache, the main and second color of a cover, writing covers into song files and restoring previous ones, play queue, in-memory search index, duration formatting, XDG/`--data-dir` data and Unix control socket path resolution (`paths`), `.wrenn` v1 & M3U8 playlist format and resilient track matching | no UI, no audio, no platform crates |
| `crates/wrenn` | implemented (real library, scanning, playlists, gapless playback, persistence, MPRIS, control socket, single instance) | The Rune app: Graphite/Neutral theme, bundled fonts, sharp-origami icons, embedded window icon, XDG/`--data-dir` data locations, CLI dispatch (`wrenn-cli`), single-instance forwarding & `wrenn-control` Unix socket server, background library/scanner/playlist worker, lazy `MpvPlayer` audio wiring, lazy system media controls wiring, SQLite playback persistence, music folders popover & native pickers, OS file drop (folders + playlists) & toasts, paper-sheets desktop/narrow/small views (Songs/Artists/Playlists CRUD & drag-reorder, Now Playing, Queue with Save as playlist, context menu with Add-to-playlist submenu, empty state), set/remove/restore cover dialogs, Settings page (`settings.rs`, `ui/settings.rs`), 84 scenes, interaction scripts, headless tests | `wrenn-core`, `wrenn-cli`, `wrenn-audio`, `wrenn-platform`, Rune (`rune`, `rune-kit`) |
| `crates/wrenn-cli` | implemented (library, playlist & playback control CLI, `--json`, control protocol/client) | Terminal CLI (`search`, `tracks`, `albums`, `artists`, `playlists`, `playlist ...`, `cover ...`, `folders`, `folder ...`, `scan`, `status`, `play`, `pause`, `toggle`, `stop`, `next`, `prev`, `seek`, `volume`, `shuffle`, `repeat`, `queue ...`, `open`, `show`, `quit`, `help`), hand-written arg parser and GUI/CLI dispatch rule, control socket protocol and client (`control`), aligned table and JSON output (see `docs/cli.md`) | `wrenn-core`, `serde`, `serde_json`, `ctrlc` (no Rune, no audio, no platform) |
| `crates/wrenn-audio` | implemented (libmpv backend) | Object-safe `Player` trait, `PlayerEvent` stream, `MpvPlayer` background thread with gapless playback, measuring how loud a song is along the way (`measure_loudness`), CLI `play` example | `wrenn-core` types only (currently none) |
| `crates/wrenn-platform` | implemented (system media controls / MPRIS) | Platform media controls wrapper (`MediaControls`, `Metadata`, `Playback`, `ControlEvent`) over `souvlaki` (`use_zbus` on Linux) | `wrenn-core` types only (currently none) |

Rules:

- **Only `crates/wrenn` depends on Rune.** Rune changes daily. Keeping it out of every other crate
  limits the damage an update can do, and keeps the rest of Wrenn portable to another UI framework.
- **`wrenn-core` stays pure.** It must be fully testable with `cargo test`, with no window, no
  audio device and no network.
- Create a planned crate only when its first real code is written, and update this table then.

## How it runs

Five long-lived threads (plus short-lived `wrenn-audio-init` and `wrenn-media-init` startup
threads) communicate over `std::sync::mpsc` channels and Rune's `Waker`:

- **The UI thread** runs Rune (`dev.wrenn.Wrenn`, with the embedded 256 px PNG window icon set via
  `rune::set_app_icon`). Before creating a window (in non-headless, non-tooling, non-hot-reload runs
  on Unix), `main()` acquires an exclusive non-blocking lock on `control.lock` and binds the
  per-data-dir control socket (`<data-dir>/control.sock`, `$XDG_RUNTIME_DIR/wrenn/control.sock`, or
  `/tmp/wrenn-<uid>/control.sock`): if another instance holds the lock or owns the socket, it
  retries briefly during startup, forwards any launch paths/URLs via `open` followed by `show`, and
  exits `0` on success (or `1` if the running instance fails to respond) without opening a second
  window; unreachable stale sockets are unlinked and rebound only while holding `control.lock`. The
  first frame renders immediately with zero libmpv or D-Bus I/O. Its only disk access is
  two read-only looks at the settings in SQLite, so the window opens at its last size (`window.rs`)
  and never in the wrong colors. UI
  handlers mutate `State` and push `PlayerCommand` / `AppIntent` entries; `AppSpec::poll` drains
  `BgEvent`s from the background threads (including `BgEvent::Control`), forwards playback commands
  to `Player`, syncs system media controls on track/status/seek/volume changes, opens native folder
  pickers via `Tx::open_folder`, debounces persistence (500 ms), expires toasts, and updates the
  window title when playback changes. When paused or idle, `poll` arms no periodic timers (~0% idle
  UI CPU). On quit (`App::on_quit` → `State::flush_on_quit`), the UI thread drains any pending
  control reload waiters, flushes remaining library intents and the final `SavePlayback` followed by
  `Shutdown` FIFO through `wrenn-library`'s channel (never opening a second SQLite connection), sets
  an atomic scan-cancel flag so any in-progress scan stops promptly without partial writes, joins
  `wrenn-library` with a bounded 2 s timeout, wakes and joins `wrenn-control` and removes the socket
  file, and then drops `MediaControls` and `MpvPlayer` cleanly.
- **The library/scanner thread (`wrenn-library` in `crates/wrenn/src/worker.rs`)** opens
  `$XDG_DATA_HOME/wrenn/library.db` (or `<data-dir>/library.db` under `--data-dir`), loads tracks,
  albums, artists, playlists, configured folders, and persisted playback state
  (`BgEvent::LibraryLoaded`), then runs an incremental background `wrenn_core::scan_cancellable`
  writing cover thumbnails to `$XDG_CACHE_HOME/wrenn/covers/` (or `<data-dir>/covers/`). Afterwards
  it waits on `LibraryCommand` (`AddFolders`, `RemoveFolder`, `Rescan`, `SavePlayback`,
  `SaveWindow`, `SaveSongVolume`, `SaveLoudness`, playlist CRUD, `ImportPlaylist`, `ExportPlaylist`, `ReloadPlaylists`, `SetCover`, `RemoveCover`,
  `RestoreCover`, `DeletePreviousCover`, `DeleteAllPreviousCovers`, `SaveSetting`, `ReloadLibrary`,
  `Shutdown`). It deletes previous covers that are due at start and once a day. While idle it wakes
  once an hour to compare the wall clock, because a day-long wait wouldn't count time spent asleep.
  Every playlist-mutating command carries a monotonic `playlist_seq` echoed back on `ScanFinished`,
  `FoldersUpdated`, `PlaylistsUpdated`, and `PlaylistImported` so in-flight scans and CLI
  `library-changed` reloads never revert optimistic playlist edits. Every outbound `BgEvent`
  (`LibraryLoaded`, `ScanStarted`, `ScanProgress`, `ScanFinished`, `FoldersUpdated`,
  `PlaylistsUpdated`, `PlaylistImported`, `PlaylistExported`, `TracksUpdated`,
  `PreviousCoversUpdated`, `CoverLoaded`, `CoverRemovalReady`, `CoverRestorationReady`,
  `CoverFailed`, `LibraryError`) invokes Rune's `Waker` so the UI wakes on demand.
- **Volumes per song** (`crates/wrenn/src/volume.rs`) are decided on the UI thread. While they are on,
  each song's volume goes to the player as its track level and the output stays at 100. While they are
  off, every level is 100 and the output has the shared volume. An adjustment counts at once and is
  saved when it has stood for 500 ms, when the song changes, or on quit, so a drag is one write. A
  volume of 0 is never saved.
- **Short-lived `wrenn-cover` threads** decode a picked or dropped image, or work out what removing
  or restoring a cover would leave, so opening the cover dialog never waits for a scan or blocks the
  UI. Each carries a `cover_request` number and only the latest one opens a dialog. Saving runs on
  `wrenn-library`, and quitting waits for it like any other library write.
- **What the playing song looks like** (`crates/wrenn/src/song_art.rs`) is found out by two kinds of
  short-lived threads. `wrenn-cover` also reads the colors of the cover from the cover cache, and the
  full size pictures of the big view (`focus.rs`) from the song files. `wrenn-loudness`
  looks the song's loudness up in the library, or else measures it with its own silent mpv, which takes
  about a second for a normal song, and has `wrenn-library` save it. One song is measured at a time: the
  current one, then the next. Skipping to another song cancels it.
- **The control socket thread (`wrenn-control` in `crates/wrenn/src/control.rs`)** owns the bound
  `UnixListener` (mode `0600`, inside a mode `0700` user-owned directory when using the runtime
  path) and its `control.lock` handle, and blocks in `accept()` with zero idle CPU and no polling
  timers. Each accepted connection is handled on a bounded short-lived `wrenn-ctrl-req` thread with
  a 2 s absolute request read deadline so slow or idle clients never block other commands or stall
  quit. It reads one newline-terminated JSON request (capped at 64 KiB, validating protocol version
  `v = 1` and numeric bounds without panicking), forwards it to the UI thread as
  `BgEvent::Control { request, reply }` with a one-shot reply channel, invokes `waker()`, writes
  the newline-terminated JSON reply, and closes the connection. On quit,
  `ControlServer::shutdown_and_join` sets its atomic shutdown flag, connects once to unblock
  `accept()`, joins only the accept thread (never waiting on slow in-flight handlers), unlinks
  `control.sock` while still holding `control.lock`, and then releases the lock.
- **The player thread (`wrenn-mpv` in `crates/wrenn-audio`)** is initialized lazily off the UI
  thread on first playback demand (`wrenn-audio-init` starts only when a track is loaded, restored,
  or played, sending `BgEvent::PlayerReady` or `BgEvent::PlayerInitFailed`), owns the
  shared `Arc<Mpv>` handle, blocks in `wait_event(-1.0)` when idle (woken by `user-data/wrenn-wake`
  property writes when commands arrive), and delivers `PlayerEvent`s wrapped in `BgEvent::Player`
  plus `waker()` directly to the UI. Dropping `MpvPlayer` sends `Shutdown`, issues `quit`, and joins
  the thread cleanly.
- **The media controls service thread (in `crates/wrenn-platform`)** is initialized lazily off the
  UI thread on the first `AppSpec::poll` after frame 1 (`wrenn-media-init` sends
  `BgEvent::MediaControlsReady`; failure, such as no D-Bus session bus, is logged and non-fatal). It
  registers `org.mpris.MediaPlayer2.wrenn` via `souvlaki`
  (`use_zbus`), pushes track metadata (with `file://` cover art URLs), playback status, seek/anchor
  positions, and volume, and delivers incoming `ControlEvent`s wrapped in `BgEvent::MediaControl`
  plus `waker()` to the UI (`Raise` focuses the window, `Quit` quits cleanly). Dropping
  `MediaControls` detaches and releases the bus name.

Named `--scene` runs, headless/tooling runs (`rune::is_headless()`, `--snap`, `--scene`, `--tree`,
`--script`, `--window-script`, `--playground`, `--plan`, `--hot-control`, `--list-scenes`, etc.),
and live-reload dev runs (`rune dev -p wrenn` / `hot` feature / `RUNE_HOT=1`) never listen on or
forward to the control socket. Headless and named-scene runs also never register on the user's
session bus, and headless runs without `--data-dir` stay on isolated demo/empty state without
opening the user's real data directory or audio device.
