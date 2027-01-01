# Performance

"Lightweight" is Wrenn's primary engineering promise: fast to launch, low memory, effectively zero
CPU when idle or paused, and smooth interaction on 10k–50k-track libraries. Every optimization
here was measured before and after; avoid speculative micro-optimizations without a profile.

## Measurement environment

All numbers in this document were captured on the same shared Fedora Linux desktop machine:

- **CPU:** 8 logical cores (`nproc = 8`)
- **RAM:** 14 GiB
- **Build & run priority:** every `cargo` build and benchmark ran at `nice -n 19` (builds capped at
  `-j 4`) on an active shared desktop, so absolute timings include normal background jitter.
- **Headless renderer:** Rune headless Vulkan/Mesa renderer (`--scale 1`, 1280×800 default
  viewport), with `libmpv` configured on `--ao=null` for headless playback runs.

## How to measure

### 1. Core library, search, sort, and scanner (`scripts/bench`)

```sh
nice -n 19 scripts/bench
```

Runs `crates/wrenn-core/examples/bench.rs` in `--release` mode. It generates (and reuses under
`tmp/bench/`):

- `tmp/bench/db-10k/` — 10,000 tracks, 800 albums, 200 artists, 5 playlists, 800 synthetic
  256×256 cover JPEGs.
- `tmp/bench/db-50k/` — 50,000 tracks, 1,000 albums, 500 artists, 10 playlists, 1,000 synthetic
  256×256 cover JPEGs.
- `tmp/bench/scan-bench/music/` — 2,000 real 0.2 s audio files (1,000 FLAC + 1,000 MP3 across 200
  albums, half with embedded 512×512 covers and half with `cover.jpg`), generated via `ffmpeg`.

It times `Library::open`, `all_tracks`, `albums`, `artists`, `playlists` + entries,
`SearchIndex::new`, three representative search queries (`"harbor"`, `"sigur ros"`, `"café"`),
sorting by all five columns, a cold scan into a fresh DB, and an unchanged incremental rescan.

### 2. Headless UI frame times, startup latency, and peak RSS

Build the release binary with Rune's headless tooling enabled:

```sh
nice -n 19 cargo build --release -p wrenn --features tooling -j 4
```

Without `--features tooling`, a release binary ignores `--snap` and the other flags and opens a real
window.

Then run headless workloads against the generated synthetic DBs:

```sh
# First-frame timing (startup without waiting for SQLite/mpv/MPRIS)
WRENN_STARTUP_LOG=1 /usr/bin/time -f "WALL=%e MAXRSS_KB=%M" \
  nice -n 19 target/release/wrenn --data-dir tmp/bench/db-50k \
  --first-pixels --snap tmp/bench/first.png --scale 1

# Load + settle on 10k or 50k tracks
/usr/bin/time -f "WALL=%e MAXRSS_KB=%M" \
  nice -n 19 target/release/wrenn --data-dir tmp/bench/db-50k \
  --realtime --at 0.5 --settle --snap tmp/bench/settled-50k.png --scale 1

# Scripted scrolling, sorting, searching, or cover-grid browsing
RUNE_COMMIT_BUDGET_MS=10 /usr/bin/time -f "WALL=%e MAXRSS_KB=%M" \
  nice -n 19 target/release/wrenn --data-dir tmp/bench/db-50k \
  --realtime --script tmp/bench/scripts/songs-scroll-search-sort.json \
  --snap tmp/bench/songs.png --scale 1
```

- `WRENN_STARTUP_LOG=1` logs `WRENN_FIRST_FRAME_MS` (and `WRENN_FIRST_PRESENTED_MS` on desktop
  Wayland) using `rune::process_age()`.
- `RUNE_COMMIT_BUDGET_MS=<N>` prints phase breakdowns (`view`, `layout`, `text`, `apply`) for any
  commit exceeding `<N>` ms in both debug and release builds.
- Rune prints `first frame`, `mean`/`p50`/`p95`/`p99`/`max` frame CPU, over-budget frame count
  against 16.67 ms (60 fps), and `animating` vs `at-rest` frame counts at the end of every headless
  run.

### 3. Idle vs. playing wakeups (`/proc/<pid>/task/*/status`)

Run `target/release/wrenn` with `--realtime --at 12.5` (idle) or a 12 s playback script (`ao=null`
on a 30 s generated OGG track), wait 1.5 s for startup to settle, then diff
`voluntary_ctxt_switches` across `/proc/<pid>/task/*/status` over a 10.0 s window.

> Note: Rune's headless `--realtime` runner paces its simulated clock at 60 Hz, which accounts for
> exactly 600 voluntary context switches per 10 s on the main `wrenn` thread even while reporting
> `0 animating frames` (`at-rest frames` draw nothing on a real window). Background threads
> (`wrenn-library`, `wrenn-mpv`, `rune-task`, etc.) are not paced by the headless clock, so their
> switch counts reflect real idle/playing wakeups directly.

## Before / after results

### `wrenn-core` library, search, sort, and scanner (`scripts/bench`)

| Metric | Before | After | Speedup |
|---|---:|---:|---:|
| 10k `Library::open` | 183.9 µs | 190.1 µs | ~1.0× |
| 10k `all_tracks` | 14.45 ms | 15.56 ms | ~1.0× |
| 10k `albums` | 3.46 ms | 3.44 ms | ~1.0× |
| 10k `artists` | 3.71 ms | **2.16 ms** | **1.72×** |
| 10k `playlists+entries` | 150.0 µs | 162.8 µs | ~1.0× |
| 10k `SearchIndex::new` | 2.92 ms | **2.12 ms** | **1.38×** |
| 10k `filter("harbor" / "sigur ros" / "café")` | 76.7 / 74.7 / 72.6 µs | 76.2 / 78.2 / 76.8 µs | ~1.0× |
| 10k `sort(title)` | 9.93 ms | **0.92 ms** | **10.8×** |
| 10k `sort(artist)` | 458 µs | **188 µs** | **2.43×** |
| 10k `sort(album)` | 7.23 ms | **0.89 ms** | **8.10×** |
| 50k `Library::open` | 174.1 µs | 193.4 µs | ~1.0× |
| 50k `all_tracks` | 77.21 ms | 80.03 ms | ~1.0× |
| 50k `albums` | 16.36 ms | 16.95 ms | ~1.0× |
| 50k `artists` | 39.40 ms | **14.55 ms** | **2.71×** |
| 50k `playlists+entries` | 277.2 µs | 297.6 µs | ~1.0× |
| 50k `SearchIndex::new` | 14.55 ms | **11.32 ms** | **1.29×** |
| 50k `filter("harbor" / "sigur ros" / "café")` | 379 / 374 / 375 µs | 382 / 395 / 389 µs | ~1.0× |
| 50k `sort(title)` | 63.44 ms | **6.12 ms** | **10.4×** |
| 50k `sort(artist)` | 3.18 ms | **2.07 ms** | **1.54×** |
| 50k `sort(album)` | 36.06 ms | **4.48 ms** | **8.05×** |
| Scanner cold scan (2,000 real FLAC/MP3, 200 albums w/ 512 px covers) | 819.2 ms (2,441 files/s) | **314.2–471.1 ms** (4,246–6,365 files/s) | **1.74×–2.61×** |
| Scanner unchanged rescan (2,000 files) | 4.89 ms (409k files/s) | **5.10 ms** (392k files/s) | ~1.0× (stat-only) |

`albums` has since become slower on purpose: picking each album's most common cover takes it to about
7 ms at 10k tracks and 33 ms at 50k. It runs on `wrenn-library`, so the UI doesn't wait for it.

### Headless release UI (10k and 50k synthetic libraries, `--scale 1`)

| Workload | Metric | Before | After | Improvement |
|---|---|---:|---:|---:|
| First frame (50k DB, `--first-pixels`) | `headless_ms` / `frame_cpu` | 77.1 ms / 15.52 ms | **45.2 ms / 10.03 ms** | **1.71× / 1.55×** |
| First frame (50k DB, `--first-pixels`) | Wall time / Peak RSS | 0.67 s / 154.6 MB | **0.18 s / 136.6 MB** | **3.72× / -18.0 MB** |
| Load 10k DB (`--realtime --at 0.5 --settle`) | Max frame / over 16.67 ms | 189.83 ms / 1 of 30 | **12.13 ms / 0 of 30** | **15.7×** |
| Load 10k DB (`--realtime --at 0.5 --settle`) | Peak RSS | 165.1 MB | **145.9 MB** | **-19.2 MB** |
| Load 50k DB (`--realtime --at 0.5 --settle`) | Max frame / over 16.67 ms | 40.77 ms / 1 of 30 | **11.66 ms / 0 of 30** | **3.50×** |
| Load 50k DB (`--realtime --at 0.5 --settle`) | Peak RSS | 183.8 MB | **178.2 MB** | **-5.6 MB** |
| 50k Songs: play + scroll + 5 sorts + 2 searches (426 frames) | Max frame / p95 | 74.24 ms / 6.17 ms | **19.44 ms / 6.70 ms** | **3.82× max** |
| 50k Songs: play + scroll + 5 sorts + 2 searches | Peak RSS | 198.1 MB | **192.6 MB** | **-5.5 MB** |
| 50k Albums: scroll all 1,000 covers (594 frames) | Max frame / over 16.67 ms | 40.62 ms / 1 of 594 | **11.43 ms / 0 of 594** | **3.55×** |
| 50k Albums: scroll all 1,000 covers | Peak RSS (delta over 50k idle) | 253.3 MB (**+69.5 MB**) | **188.3 MB (+10.1 MB)** | **-65.0 MB** |

The Albums tab measured above has since been removed.

The parts that are animated since 2027-01-01 (`library` scene with 10,000 demo songs, release build):

| Workload | Frame CPU while animating, p50 / p95 | Over 16.67 ms |
|---|---:|---:|
| Switch view twice, then pause (wave, figure, paper plane) | 1.3 ms / 2.5 ms | 0 of 252 |
| Play two songs in a row (colors fade, pleats rise), 5 real songs | 0.5 ms / 0.7 ms | 0 of 318 |
| Scroll with the playing strip | 3.1 ms / 4.7 ms | 0 of 150 |
| Swipe back and forth with the arrow, drawn at 2x | 1.6 ms / 3.1 ms | 0 of 270 |

At rest, none of them ask for frames.

The debug build needs about 27 ms for each frame of that swipe, which is visibly jerky. Judge how
smooth something is with a release build.

Covers in the songs list (10,000 songs with cover files, release build, scrolling for 2.4 s). Without
covers means the same library with its cover files missing:

| Window | Frame CPU p50 / p95, with covers | Without covers | Peak RSS |
|---|---:|---:|---:|
| 1280×800 | 5.0 ms / 5.9 ms | not measured | 156 MB |
| 2560×1440 | 8.6 ms / 10–16 ms | 6.7 ms / 8–12 ms | 172 MB |

2 to 15 of 312 frames were over 16.67 ms at 2560×1440, with and without covers, on a busy desktop.

> Headless RSS includes ~127 MB baseline process + Vulkan/Mesa driver + shader cache overhead
> (`--scene empty` measured 127.3 MB without `libmpv`). On a real desktop session with a warm
> compositor, resident memory is lower (the earlier prototype measured ~73 MB on 10k tracks).

### Idle vs. playing wakeups (10.0 s window, headless `--realtime`)

| Scenario | Threads | Total `voluntary_ctxt_switches` (10 s) | Background thread switches (10 s) | Animating / at-rest frames |
|---|---:|---:|---:|---|
| Before: Idle 10 s (paused, `libmpv` eager + 6 `lua/*` scripts) | 19 | 601 | `wrenn-mpv`: 1, `wrenn-library`: 0, 6× `lua/*`: 0 | 0 / 750 |
| After: Idle 10 s (10k DB, no persisted track) | **8** | **600** (exact 60 Hz runner) | **0** (`wrenn-mpv` not spawned) | **0 / 711** (after load) |
| After: Idle 10 s (paused restored track) | **13** | **602** | `wrenn-mpv`: 1, `demux`: 1, all others: **0** (0 `lua/*`) | **0 / 750** |
| After: Playing 10 s (`ao=null`, 30 s OGG) | **13** | **1,679** | `ao`: 405, `core`: 267, `demux`: 234, `wrenn-mpv`: 139, `wrenn` UI delta: +34 | **28–52** (≤ 5 Hz) / 752 |

### Release profile (`Cargo.toml` `[profile.release]`)

| Setting | Cold release build (`nice -n 19 -j 4`) | Binary size | Notes |
|---|---:|---:|---|
| Default (`opt-level = 3`, `codegen-units = 16`, `lto = false`, unstripped) | 451.9 s (7m 31s) | 81,599,776 B (77.8 MiB) / 63,952,000 B (61.0 MiB) stripped | Fast incremental dev still uses `dev`/`rune-hot` |
| Tuned (`lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "unwind"`) | 563.1 s (9m 23s, +24.6%) | **56,172,984 B (53.6 MiB)** (-31.2% vs default, -12.2% vs stripped default) | Worth it: beats 58 MB prototype and speeds up `SearchIndex::new` ~1.3× |

## Key optimizations applied

1. **Parallel folder scanner (`crates/wrenn-core/src/scanner.rs`):** 3-phase scan keeps Phase 1
   stat-only (zero worker threads spawned on unchanged rescans), dispatches changed files across up
   to `(available_parallelism / 2).max(1)` `wrenn-scan-*` threads in directory-local chunks of
   16–64 files with per-hash/per-folder `OnceLock` cover deduplication, streams real-time progress,
   and commits all upserts deterministically in one SQLite transaction.
2. **Faster artist query & track sorting (`crates/wrenn-core/src/{library,search}.rs`):**
   `GROUP BY +artist` avoids 50k random table lookups via the non-covering `idx_tracks_artist`
   index; `sort_track_indices` builds a single contiguous lowercased byte buffer per sort instead
   of per-comparison `to_lowercase()` allocations (10.4× faster on 50k title sorts).
3. **Off-UI-thread pre-indexing & zero-alloc UI hot paths (`crates/wrenn/src/{worker,state,theme,ui/*}.rs`):**
   `PreparedLibrary` constructs `SearchIndex`, formatted durations, row keys, and lookup maps on
   `wrenn-library` so installing a 50k snapshot on the UI thread is O(1); the kit is
   kept in `Tint` until the colors change instead of rebuilding OKLab palettes every frame; `Queue::upcoming_len()`
   and `upcoming_iter()` eliminate a 400 KB/frame vector allocation on a 50k queue; `set_sort` and
   `set_view` recompute only the active list; `PlaylistsSnapshot` refreshes playlists without
   reloading 50k tracks.
4. **Versioned virtualized lists (`virtual_rows_version`):** monotonic version counters on `State`
   skip O(N) per-commit row-key scans on `SortableList` (queue & playlist entries) and
   `El::virtual_rows` (artists, playlists, compact tracks).
5. **Lazy audio & deferred MPRIS startup (`crates/wrenn/src/worker.rs`, `crates/wrenn-audio/src/mpv.rs`):**
   `libmpv` initializes only on first playback demand (`Load`/`Play`/`Seek`), built-in `libmpv`
   Lua/OSD script threads are disabled (removing 6 idle threads), and MPRIS registration starts
   after frame 1.
6. **Bounded, display-scaled, GPU-only cover cache (`crates/wrenn/src/state.rs`):** switched from
   240-entry FIFO + full-res `ImageCache::file` (with mipmaps and retained CPU pixels) to a
   exact LRU (at most 256 covers, and as many pixels as 64 of the largest size) using `ImageCache::file_scaled_with_limits` (`max_side = 256`, `mips = false`,
   `gpu_only = true`, scaled to `size * cx.env().scale`), trimmed on `App::on_rest` and
   `App::on_memory_warning`. Trimming drops a thumbnail that nothing on screen draws, and its size is
   unknown until it has loaded again. So lay a cover out by the size of the image that is drawn: the
   big view draws the full picture, not the thumbnail.

## What was tried that didn't help

- **Fine-grained `fetch_add(1)` scanner work-stealing:** slowed the 2,000-file cold scan from
  819 ms to 967 ms because sorted file paths caused all 4 workers to pull tracks from the same
  album concurrently and stall on the same album cover's `OnceLock`. Switching to directory-local
  chunks of 16–64 files dropped cold scan to 314 ms.
- **8-byte packed `u64` ASCII prefix sort keys:** failed to speed up 50k `sort(title)` (~70 ms)
  because ~17% of titles started with non-ASCII characters and many shared identical 8-byte
  prefixes, falling back to pointer-chasing comparisons. A single contiguous lowercased byte buffer
  fixed this cleanly (6.12 ms).
- **Subquery rewrite of `Library::albums()`:** benchmarked at 19.88 ms vs 20.18 ms original (within
  noise); kept the simpler existing query.

## Performance budgets going forward

| Metric | Target budget | Current |
|---|---|---|
| Headless first frame (`--first-pixels`, release) | < 100 ms (`frame_cpu` < 16.67 ms) | 45.2 ms (`frame_cpu` 10.0 ms) |
| Desktop first frame (Wayland, release) | < 200 ms | Measure on desktop (`WRENN_STARTUP_LOG=1`) |
| Idle background wakeups (paused or stopped) | 0 / s (no periodic timers) | 0 / s (1 switch/10 s paused in `libmpv`) |
| Playing UI update rate | ≤ 5 Hz (200 ms seek-bar cadence) | ≤ 5 Hz (`POSITION_EMIT_INTERVAL = 200 ms`) |
| 10k / 50k search (`SearchIndex::filter`) | < 1 ms / < 5 ms | 0.08 ms / 0.39 ms |
| 10k / 50k column sort (`sort_track_indices`) | < 2 ms / < 10 ms | 0.92 ms / 6.12 ms |
| 2,000-file cold scan / unchanged rescan | < 500 ms (> 4k files/s) / < 20 ms | 314–471 ms / 5.10 ms |
| 1,000-cover grid scroll RSS growth over idle | < 25 MB | +10.1 MB |
| Desktop idle RSS (10k tracks, real Wayland) | < 100 MB | Measure on desktop (headless Mesa baseline is ~146 MB) |
| Stripped release binary size | < 60 MiB | 53.6 MiB |

## What remains and what cannot be measured headless

- **50k full-table rekey spikes on sort / search-clear (~17–19 ms max):** when all 50,000 rows in
  `rune_kit::Table` reorder or return after `Escape`, Rune rebuilds its 50k `RowKey` dedup index
  in `Phase::View` (~7–9 ms) plus Wrenn's 6.1 ms sort, touching 19.4 ms on those 7 discrete
  actions (all scrolling and typing frames remain under 16.67 ms). In addition, `rune_kit::Table`
  does not forward `virtual_rows_version` at Rune rev `384de28`, so unrelated commits scan borrowed
  `&str` keys (~0.3 ms on 50k rows); wire `s.tracks_version` if a future Rune revision exposes it.
- **Not measurable headless:** real Wayland/KDE first-frame presentation (`WRENN_FIRST_PRESENTED_MS`),
  real compositor RSS vs. headless Mesa/Vulkan baseline (~127 MB), real PipeWire/PulseAudio thread
  wakeups during playback, and real D-Bus session-bus MPRIS (`zbus` inside `souvlaki`) wakeups
  (by code inspection in `crates/wrenn-platform/src/lib.rs`, `souvlaki` blocks on its `zbus` socket
  and Wrenn only pushes MPRIS updates on track, status, seek, or volume changes—never on 5 Hz
  position ticks).
