# Architecture

Wrenn is a lightweight desktop music player for local files. It indexes a music library into
SQLite, plays through a queue, and imports and exports playlists in its own `.wrenn` format.
It targets Linux first (KDE Plasma on Wayland), with macOS and Windows later.

## Crates

| Crate | Status | Holds | May depend on |
|---|---|---|---|
| `crates/wrenn-core` | implemented (library, scanner, queue, search) | Library model and SQLite index, incremental folder scanner and cover cache, play queue, in-memory search index, duration formatting (`.wrenn` playlist format still to add) | no UI, no audio, no platform crates |
| `crates/wrenn` | implemented (real library, scanning, gapless playback, persistence) | The Rune app: Graphite/Neutral theme, bundled fonts, sharp-origami icons, XDG/`--data-dir` data locations, background library loader & incremental scanner worker, lazy `MpvPlayer` audio wiring, SQLite playback persistence, music folders popover & native folder picker, OS file drop & toasts, paper-sheets desktop views (Songs/Artists/Albums/Playlists, Now Playing, Queue, context menu, empty state), 14 scenes, interaction scripts, headless tests | `wrenn-core`, `wrenn-audio`, Rune (`rune`, `rune-kit`), and the crates below once they exist |
| `crates/wrenn-audio` | implemented (libmpv backend) | Object-safe `Player` trait, `PlayerEvent` stream, `MpvPlayer` background thread with gapless playback, CLI `play` example | `wrenn-core` types only (currently none) |
| `crates/wrenn-platform` | planned | Media keys and system media controls (MPRIS on Linux) | `wrenn-core` types only |

Rules:

- **Only `crates/wrenn` depends on Rune.** Rune changes daily. Keeping it out of every other crate
  limits the damage an update can do, and keeps the rest of Wrenn portable to another UI framework.
- **`wrenn-core` stays pure.** It must be fully testable with `cargo test`, with no window, no
  audio device and no network.
- Create a planned crate only when its first real code is written, and update this table then.

## How it runs

Three long-lived threads (plus a short-lived `wrenn-audio-init` thread at startup) communicate over
`std::sync::mpsc` channels and Rune's `Waker`:

- **The UI thread** runs Rune (`dev.wrenn.Wrenn`, provisional app ID). The first frame renders
  immediately with zero disk, SQLite, or libmpv I/O. UI handlers mutate `State` and push
  `PlayerCommand` / `AppIntent` entries; `AppSpec::poll` drains `BgEvent`s from the background
  threads, forwards playback commands to `Player`, opens native folder pickers via
  `Tx::open_folder`, debounces persistence (500 ms), expires toasts, and updates the window title
  when playback changes. When paused or idle, `poll` arms no periodic timers (~0% idle CPU).
  `App::on_quit` synchronously flushes playback state to SQLite (WAL mode) and shuts down the
  workers.
- **The library/scanner thread (`wrenn-library` in `crates/wrenn/src/worker.rs`)** opens
  `$XDG_DATA_HOME/wrenn/library.db` (or `<data-dir>/library.db` under `--data-dir`), loads tracks,
  albums, artists, playlists, configured folders, and persisted playback state (`BgEvent::LibraryLoaded`),
  then runs an incremental background `wrenn_core::scan` writing cover thumbnails to
  `$XDG_CACHE_HOME/wrenn/covers/` (or `<data-dir>/covers/`). Afterwards it waits on
  `LibraryCommand` (`AddFolders`, `RemoveFolder`, `Rescan`, `SavePlayback`, `Shutdown`). Every
  outbound `BgEvent` (`LibraryLoaded`, `ScanStarted`, `ScanProgress`, `ScanFinished`,
  `FoldersUpdated`, `LibraryError`) invokes Rune's `Waker` so the UI wakes on demand.
- **The player thread (`wrenn-mpv` in `crates/wrenn-audio`)** is initialized lazily off the UI
  thread (`wrenn-audio-init` sends `BgEvent::PlayerReady` or `BgEvent::PlayerInitFailed`), owns the
  shared `Arc<Mpv>` handle, blocks in `wait_event(-1.0)` when idle (woken by `user-data/wrenn-wake`
  property writes when commands arrive), and delivers `PlayerEvent`s wrapped in `BgEvent::Player`
  plus `waker()` directly to the UI. Dropping `MpvPlayer` sends `Shutdown`, issues `quit`, and joins
  the thread cleanly.

Named `--scene` runs (and headless runs without `--data-dir`) stay on isolated demo/empty state and
never open the user's real data directory or audio device.
