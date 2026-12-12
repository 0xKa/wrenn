# Audio playback (`wrenn-audio`)

`crates/wrenn-audio` provides Wrenn's audio playback abstraction (`Player`, `PlayerEvent`) and its
`libmpv` backend (`MpvPlayer`). It has `#![forbid(unsafe_code)]`, does not depend on Rune, and
links dynamically against the system `libmpv` via the `libmpv2` crate (`default-features = false`,
since custom OpenGL rendering is unused).

## `Player` trait

`Player` is an object-safe (`Box<dyn Player>`), `Send` command interface. Every method is
non-blocking: commands are queued over an unbounded `std::sync::mpsc` channel to the dedicated
`wrenn-mpv` thread so callers (such as the UI thread) never block on disk or audio I/O.

| Method | Behavior |
|---|---|
| `load(&Path, start_paused: bool)` | Immediately replaces any active or preloaded track with `path`, starting paused when `start_paused` is `true`. |
| `set_next(Option<&Path>)` | Preloads the following track for gapless playback (or clears any previously preloaded track when `None`). |
| `play()` / `pause()` / `toggle()` | Resumes, pauses, or toggles playback when a track is loaded. |
| `stop()` | Stops playback and clears both the current and preloaded tracks (does not emit `Ended`). |
| `seek(position_ms: u64)` | Seeks to an absolute position (`absolute+exact`) within the current track. |
| `set_volume(volume: u8)` | Sets volume (`0..=100`; values above `100` are clamped). |
| `set_muted(muted: bool)` | Sets mute state. |

## `PlayerEvent` callback

`MpvPlayer::new(config, on_event)` takes a `Box<dyn Fn(PlayerEvent) + Send>` invoked from the
player thread so the UI can wake its event loop directly.

| Event | When emitted |
|---|---|
| `Loaded { path, duration_ms }` | The file loaded and its duration is known. Guaranteed to precede `Playing`/`Paused` for a newly loaded track. |
| `Position(u64)` | Current playback position in milliseconds. Throttled to at most ~5 updates/second (`200 ms`) while playing, plus one immediate update when a seek finishes (`PlaybackRestart`). |
| `Playing` / `Paused` | Transitions in playback state while a track is loaded. |
| `TrackAdvanced { path }` | mpv moved gaplessly from the current track to the preloaded next track. The caller should advance its queue and call `set_next` with the new following track. |
| `Ended` | The current track reached EOF naturally and mpv entered `idle-active` because no next track was preloaded. |
| `Error { path, message }` | A file could not be opened or decoded, or a command failed. Playback does not get stuck; subsequent `load` calls recover cleanly. |
| `Volume(u8)` / `Muted(bool)` | Echoes whenever volume (`0..=100`) or mute state changes. |

## Gapless playback model

Gapless playback relies on keeping **at most two entries** in mpv's internal playlist:
`[current]` or `[current, next]`.

1. `load(A, start_paused)` sets `pause` and executes `loadfile A replace`, resetting mpv's playlist
   to `[A]` at index `0`.
2. `set_next(Some(B))` trims any playlist entries other than the currently playing index and runs
   `loadfile B append`, giving `[A, B]` with `playlist-pos == 0`. With `prefetch-playlist=yes` and
   `gapless-audio=weak`, mpv opens and buffers `B` before `A` finishes.
3. Calling `set_next(Some(C))` or `set_next(None)` removes index `1` without interrupting `A`, and
   optionally appends `C`.
4. When `A` reaches EOF and mpv starts `B` at `playlist-pos == 1`, the player thread detects
   `pos > 0` (which also works when `A` and `B` are the same file, e.g. `Repeat::One`), removes
   index `0` via `playlist-remove 0` so the playlist shrinks back to `[B]` at index `0`, and emits
   `TrackAdvanced { path: B }` followed by `Loaded { path: B, duration_ms }` once `B` loads. If a
   preloaded next track fails to open, `Error` is emitted without a bogus `TrackAdvanced`.

`loadfile` is always invoked with two arguments (`[path, "replace"]` or `[path, "append"]`) so it
stays compatible across both older libmpv (2.2 / mpv 0.37 on Ubuntu 24.04 CI) and newer libmpv
(2.5 / mpv 0.41 on Fedora, where the third argument became `insert-index`).

## mpv options and backend notes

`MpvPlayer` creates mpv with `Mpv::with_initializer` and sets:

| Option | Value | Why |
|---|---|---|
| `config` | `no` | Do not load the user's `~/.config/mpv/mpv.conf`. |
| `load-scripts` | `no` | Do not load user Lua/JS scripts. |
| `osc`, `osd-level=0`, `load-stats-overlay`, `load-osd-console`, `load-console`, `load-select`, `load-positioning`, `load-commands`, `load-context-menu`, `load-auto-profiles` | `no` / `0` (best-effort) | Disable libmpv's built-in Lua/OSD scripts (prevents spawning 6 idle `lua/*` VM threads and saves RSS/startup time; set best-effort across libmpv 2.2/2.5). |
| `terminal` | `no` | Never read stdin/stdout/stderr or install C signal handlers. |
| `input-default-bindings` | `no` | Disable mpv's built-in keyboard/mouse bindings. |
| `idle` | `yes` | Stay alive in idle mode after the last track ends instead of quitting. |
| `keep-open` | `no` | Do not pause on the last frame/sample at EOF. |
| `vid` | `no` | Audio-only player; never open a video output. |
| `audio-display` | `no` | Do not open embedded cover art (e.g. FLAC/MP3 attached pictures) as a video track. |
| `gapless-audio` | `weak` | Enable gapless transitions between compatible audio streams. |
| `prefetch-playlist` | `yes` | Preload the next playlist entry before the current track finishes. |
| `ytdl` | `no` | Local files only; disable yt-dlp integration. |
| `audio-client-name` | `config.client_name` | Application name shown in PipeWire / PulseAudio (defaults to `"wrenn"`). |
| `volume` | `config.initial_volume` | Initial volume (`0..=100`, defaults to `100`). |
| `ao` | `config.audio_output` | Optional audio output driver override (headless tests set `Some("null")`). |

### Implementation notes on `libmpv2` 7.0.1

- **Blocking `wait_event(-1.0)` with property wakeup (zero idle polling):** `libmpv2` 7.0.1's
  `Drop for Mpv` frees its wakeup callback closure before calling `mpv_destroy()`, which can race
  if mpv invokes the callback during teardown. `MpvPlayer` avoids `set_wakeup_callback` and
  instead shares `Arc<Mpv>` (`Mpv` is `Send + Sync`) with the `wrenn-mpv` thread and observes
  `user-data/wrenn-wake` (`Format::Int64`). The event loop drains non-blocking mpv events and the
  command channel, then blocks indefinitely in `mpv.wait_event(-1.0)`. Sending any command
  increments an `AtomicI64` counter and writes `user-data/wrenn-wake`, waking `wait_event(-1.0)`
  immediately without busy polling (verified via `/proc/self/task/*/status`
  `voluntary_ctxt_switches` in `idle_player_does_not_busy_poll`, showing ~0 wakeups over 1 s while
  idle). Dropping `MpvPlayer` sends `Shutdown`, wakes the loop to issue `quit`, and joins the
  thread cleanly before `Arc<Mpv>` drops.
- **`EndFile` errors surface as `Err`:** `libmpv2::Mpv::wait_event` returns
  `Some(Err(libmpv2::Error::Raw(code)))` when `MPV_EVENT_END_FILE` carries a non-zero `error` field
  (missing file, corrupt stream, unsupported codec) instead of `Ok(Event::EndFile(Error))`. The
  event loop handles both forms and maps them to `PlayerEvent::Error`.

## Locale pitfall (`LC_NUMERIC`)

`libmpv` refuses to create a handle (`mpv_create()` returns `NULL`, which `libmpv2` reports as
`libmpv2::Error::Null`) unless the C locale category `LC_NUMERIC` is `"C"`.

- In a plain Rust binary (including `cargo test` and the `play` example), `LC_NUMERIC` defaults to
  `"C"` and initialization succeeds without extra setup.
- If a GUI toolkit or C library linked into the final app calls `setlocale(LC_ALL, "")` under a
  locale that uses a comma decimal separator, `MpvPlayer::new` will fail with
  `Error::CreateFailed`, which explicitly points to `LC_NUMERIC="C"`. In that case, the binary
  startup (or a dedicated FFI helper outside `#![forbid(unsafe_code)]` crates) must reset
  `LC_NUMERIC` back to `"C"` before constructing `MpvPlayer`.

## Testing and CLI example

Integration tests in `crates/wrenn-audio/tests/mpv_playback.rs` run headless with
`audio_output = Some("null".into())` against the tiny fixtures in `crates/wrenn-core/tests/fixtures/`
and the 3-second mono Ogg Vorbis tone in `crates/wrenn-audio/tests/fixtures/tone-3s.ogg` (regenerated
by `scripts/fixtures`). No sound server or `ffmpeg` binary is required at test time.

To play local files from a terminal through your system audio output and inspect the emitted
events:

```bash
cargo run -p wrenn-audio --example play -- track1.flac track2.mp3
```
