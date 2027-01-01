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
| `load(&Path, start_paused: bool, generation: u64, level: u8)` | Immediately replaces any active or preloaded track with `path`, played at `level` (see "Track levels") and starting paused when `start_paused` is `true`. `generation` is a caller-owned monotonically increasing tag echoed on all playback events from this load (including gapless advances) until the next `load` or `stop`. |
| `set_next(Option<(&Path, u8)>)` | Preloads the following track, with its level, for gapless playback (or clears any previously preloaded track when `None`). Deferred until `FileLoaded` if the current track is still opening. |
| `play()` / `pause()` / `toggle()` | Resumes, pauses, or toggles playback when a track is loaded. |
| `stop()` | Stops playback and clears both the current and preloaded tracks (does not emit `Ended`). |
| `seek(position_ms: u64)` | Seeks to an absolute position (`absolute+exact`) within the current track. If called before `FileLoaded`, the target is stored as a pending seek and applied automatically on `FileLoaded`. |
| `set_level(&Path, level: u8)` | Changes the current track's level, heard at once. Ignored if another track is current by then. |
| `renamed(from: &Path, to: &Path)` | Tells the player that a file has a new name. If it's the current track, it plays on without a gap, and `set_level` and later events use the new path. Call `set_next` again if it's the next one. |
| `set_volume(volume: u8)` | Sets the output's volume (`0..=100`; values above `100` are clamped). It applies on top of the track's level. |
| `set_muted(muted: bool)` | Sets mute state. |

## `PlayerEvent` callback

`MpvPlayer::new(config, on_event)` takes a `Box<dyn Fn(PlayerEvent) + Send>` invoked from the
player thread so the UI can wake its event loop directly.

Every track/playback-lifecycle event carries `generation: u64` (matching the `Player::load` call
that started the playback chain), exposed via `PlayerEvent::generation() -> Option<u64>`. Only
global mixer echoes (`Volume`, `Muted`) return `None`. Callers increment their generation counter on
every `load` and `stop` and drop any event whose generation does not match, preventing stale
`TrackAdvanced`, `Position`, `Ended`, or `Error` events from corrupting state after manual skips or
queue replacements.

| Event | When emitted |
|---|---|
| `Loaded { generation, path, duration_ms }` | The file loaded and its duration is known. Guaranteed to precede `Playing`/`Paused` for a newly loaded track. |
| `Position { generation, position_ms }` | Current playback position in milliseconds. Throttled to at most ~5 updates/second (`200 ms`) while playing, plus one immediate update when a seek finishes (`PlaybackRestart`). |
| `Playing { generation }` / `Paused { generation }` | Transitions in playback state while a track is loaded. |
| `TrackAdvanced { generation, path }` | mpv moved gaplessly from the current track to the preloaded next track (keeps the same `generation`). The caller should verify the path, advance its queue, and call `set_next` with the new following track. |
| `Ended { generation }` | The current track reached EOF naturally and mpv entered `idle-active` because no next track was preloaded. The backend is now idle; resuming requires a new `load`. |
| `Error { generation, path, next_track, message }` | A track could not be opened or decoded. `next_track` is `true` when the failure happened while advancing gaplessly to a preloaded next track (without a preceding `TrackAdvanced`). The backend stops playback without auto-advancing so the caller owns error-skipping exclusively. Non-fatal seek/property/preload command failures are logged and never emit `Error`. |
| `Volume(u8)` / `Muted(bool)` | Echoes whenever the output's volume (`0..=100`) or mute state changes. A track's level isn't in it, although it uses mpv's `volume` too. |

## Gapless playback and error-skip ownership

Gapless playback relies on keeping **at most two entries** in mpv's internal playlist:
`[current]` or `[current, next]`.

1. `load(A, start_paused, gen)` sets `pause` and executes `loadfile A replace`, resetting mpv's
   playlist to `[A]` at index `0`.
2. `set_next(Some(B))` records `B` as the desired next track, but **waits until `Event::FileLoaded`
   for `A`** before appending `B` via `loadfile B append`. This guarantees that if `A` fails to
   open, mpv's playlist contains only `[A]` and mpv cannot auto-advance to `B` behind the caller's
   back. Once `A` is loaded, `set_next(Some(C))` or `set_next(None)` immediately trims any extra
   playlist entries without interrupting `A` and optionally appends `C`. If a short `A` has
   already reached EOF by the time the player thread gets there (`playlist-pos` is -1 while
   `idle=yes` keeps the finished entry), `B` is **not** appended, because an `append` to an idle
   mpv never starts. It stays queued, and the `idle-active` EOF handler starts it with
   `loadfile B replace` and emits `TrackAdvanced` (or `Error { next_track: true }`) as usual.
   The same handler covers an appended `B` that mpv never starts: when `B` can't be opened,
   `prefetch-playlist` makes mpv skip it and go idle with no `StartFile` and no `EndFile` error.
   Any next track still queued when mpv goes idle is therefore started explicitly, so a broken `B`
   reports `Error { next_track: true }` instead of a silent `Ended`.
3. If `seek(ms)` arrives while `A` is still opening (before `Event::FileLoaded`), `MpvPlayer`
   stores `pending_seek_ms` (coalescing multiple seeks) and runs `seek` automatically on
   `FileLoaded`, avoiding spurious `seek` errors.
4. When `A` reaches EOF and mpv starts `B` at `playlist-pos == 1`, the player thread detects
   `pos > 0` (which also works when `A` and `B` are the same file, e.g. `Repeat::One`), removes
   index `0` via `playlist-remove 0` so the playlist shrinks back to `[B]` at index `0`, and emits
   `TrackAdvanced { generation, path: B }` followed by `Loaded { generation, path: B, duration_ms }`
   once `B` loads.
5. **Error-skipping belongs to the caller (`State`), never mpv:** if a file fails to open or
   decode, `MpvPlayer` clears its active state, issues `stop` so mpv cannot auto-advance, and emits
   `Error { generation, path, next_track, message }`. When `B` fails during a gapless advance,
   `next_track` is `true` and no `TrackAdvanced` is emitted, allowing `State` to advance past `B`
   exactly once (respecting whether playback was playing or paused).

`loadfile` takes the track's level as a per-file option. mpv 0.38 put an index before the options, so
`load_file` runs `[path, mode, "-1", options]` (libmpv 2.5 / mpv 0.41 on Fedora and on the Ubuntu
26.04 CI runner) and falls back to `[path, mode, options]` for older ones (libmpv 2.2 / mpv 0.37, as
on Ubuntu 24.04). The fallback hasn't been run against an old libmpv.

## Track levels

Each track has a level (`0..=100`, the same loudness curve as mpv's `volume`: gain = (level/100)³). Two
gains make it up, decided in `crates/wrenn-audio/src/level.rs`:

- **The filter**, `af=@level:lavfi=[volume=...]`, set as an option of that file. It is part of the
  track's audio, from its first sample to its last, so it never reaches another track. A change is
  heard 0.1 to 0.3 s late, once the audio that was already filtered has played.
- **The trim**, a factor on mpv's `volume`. A change is heard at once, but it also reaches whatever
  else is waiting to be heard. mpv moves to the next track about 0.1 to 0.2 s before that one is heard.

A track starts with its level in the filter and a trim of 1. `set_level` changes only the trim. Once
the level has stood for 0.5 s, the gain moves from the trim to the filter by 2 dB per second of
playback. The two sides are heard up to 0.3 s apart, which is less than 1 dB at that pace. When the
trim is back at 1, the next track starts at exactly its own level, without a gap.

- **Don't give tracks their level with `volume` alone.** Going from a track at 40 to one at 100, the
  end of the first was played 16 times too loud.
- **Don't change the filter by setting `af` repeatedly.** Each time recreates it, and a drag made
  about 30 breaks in the sound. `af-command` doesn't, but mpv forgets its value when it recreates the
  filter, such as on a seek, so `af` is set once before a seek.
- **If the track ends before the trim is back at 1,** a trim below 1 stays until the old track is over,
  so the new one is too quiet for its first moments (60 ms measured). A trim above 1 ends as soon as
  mpv moves on, so the new one is never too loud.
- **A trim above 1** turns the output up past 100 (hence `volume-max`). The filter is recreated at its
  current level first if it could otherwise come back louder than 100.
- **Every track has the filter, also at 100.** Its output is floating point, and mpv only plays two
  tracks without a gap when their audio has the same format.

Measured through PipeWire with 60 changes a second: no breaks, and 6 ms slower than `set_volume`.

## Measuring loudness

`measure_loudness(path, scratch, cancel)` returns how loud a song is in 200 equal parts, for the
pleated seek bar. It doesn't touch the player: it starts a second, silent mpv with the same isolation
options (`isolate` in `mpv.rs`) and `ao=pcm`, which decodes the song to a scratch file of raw mono
samples at 4 kHz as fast as it can. The loudness of a part is the root mean square of its samples,
compared to the loudest part. Setting `cancel` stops it within 0.1 s.

It blocks, so call it on a thread of its own. `tests/loudness.rs` covers it with generated songs.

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
| `volume-max` | `1000` | Room for a track's trim above 1 (see "Track levels"). |
| `ao` | `config.audio_output` | Optional audio output driver override (headless tests set `Some("null")`). |
| `ao=pcm`, `ao-pcm-file` | `config.record_to` | Records the audio as WAV instead of playing it. For tests only: it runs faster than real time and ignores pause. |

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
- **Synchronous `wake()` trade-off in `libmpv2` 7.0.1:** `libmpv2` 7.0.1 does not expose safe
  wrappers for `mpv_set_property_async`, `mpv_command_async`, or `mpv_wakeup` (and `wrenn-audio`
  forbids `unsafe_code`), so `MpvPlayer::wake()` calls the synchronous `mpv.set_property` on the
  caller's thread (the UI thread). On local SSDs this completes in microseconds, but if mpv's core
  thread is stalled on slow I/O (e.g. a spun-down HDD or unresponsive network mount) while a
  command is sent, `wake()` can briefly block the UI thread until mpv services the property write.
  If this becomes noticeable in practice, either upgrade when `libmpv2` exposes `mpv_wakeup` /
  `set_property_async` or offload `wake()` to a dedicated coalescing waker thread.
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

`crates/wrenn-audio/tests/levels.rs` records what is played and checks the level of every sample
across a gapless change, after a changed level and a seek, and after a change in a track's last
moments. A recording has no output buffer, so it can't show a change that reaches the end of the
previous track, or how late one is heard. The tests therefore also check that nothing but the player
changes mpv's `volume`. For the rest, record a PipeWire null sink.

To play local files from a terminal through your system audio output and inspect the emitted
events:

```bash
cargo run -p wrenn-audio --example play -- track1.flac track2.mp3
```
