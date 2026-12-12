# Architecture

Wrenn is a lightweight desktop music player for local files. It indexes a music library into
SQLite, plays through a queue, and imports and exports playlists in its own `.wrenn` format.
It targets Linux first (KDE Plasma on Wayland), with macOS and Windows later.

## Crates

| Crate | Status | Holds | May depend on |
|---|---|---|---|
| `crates/wrenn-core` | implemented (library, scanner, queue, search) | Library model and SQLite index, incremental folder scanner and cover cache, play queue, in-memory search index, duration formatting (`.wrenn` playlist format still to add) | no UI, no audio, no platform crates |
| `crates/wrenn` | implemented (desktop paper-sheets UI on demo data) | The Rune app: Graphite/Neutral theme, bundled fonts, sharp-origami icons, app state + command outbox, deterministic 10k-track demo generator, paper-sheets desktop views (Songs/Artists/Albums/Playlists, Now Playing, Queue, context menu, empty state), 12 scenes, interaction scripts, headless tests | `wrenn-core`, Rune (`rune`, `rune-kit`), and the crates below once they exist |
| `crates/wrenn-audio` | implemented (libmpv backend) | Object-safe `Player` trait, `PlayerEvent` stream, `MpvPlayer` background thread with gapless playback, CLI `play` example | `wrenn-core` types only (currently none) |
| `crates/wrenn-platform` | planned | Media keys and system media controls (MPRIS on Linux) | `wrenn-core` types only |

Rules:

- **Only `crates/wrenn` depends on Rune.** Rune changes daily. Keeping it out of every other crate
  limits the damage an update can do, and keeps the rest of Wrenn portable to another UI framework.
- **`wrenn-core` stays pure.** It must be fully testable with `cargo test`, with no window, no
  audio device and no network.
- Create a planned crate only when its first real code is written, and update this table then.

## How it will run

Three threads that pass messages over channels:

- **The UI thread** runs Rune. It never blocks on disk or audio.
- **The player thread** (`wrenn-mpv` in `crates/wrenn-audio`) owns the `libmpv` handle, receives non-blocking commands over an `mpsc` channel, pumps mpv events, and delivers `PlayerEvent` values (loaded duration, throttled position, play/pause, gapless track advances, end-of-playback, errors, volume/mute echoes) via a callback so the UI can wake its event loop. Dropping `MpvPlayer` sends `quit` and joins the thread cleanly.
- **The scanner thread** indexes music folders in the background and sends library updates.

Update this section when the threads are built.
