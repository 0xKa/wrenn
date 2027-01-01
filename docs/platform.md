# Platform integration (`wrenn-platform`)

`crates/wrenn-platform` wraps OS media controls behind Wrenn's own types so `crates/wrenn` never
depends directly on the backend crate. It has `#![forbid(unsafe_code)]`, does not depend on Rune,
and uses `souvlaki` 0.9 (`default-features = false, features = ["use_zbus"]`) through
`[workspace.dependencies]`.

## Why `use_zbus` over `use_dbus`

`souvlaki` defaults to `use_dbus` (C `libdbus-1` bindings via `dbus` + `dbus-crossroads`). Wrenn
uses `use_zbus` instead:

- Pure Rust D-Bus (`zbus` 5.x is already in `Cargo.lock` through Rune's transitive dependencies),
  so building Wrenn and running CI require no `libdbus-1-dev` C headers or `pkg-config` probe.
- **Preflight bus check:** `souvlaki` 0.9.3's `use_zbus` backend spawns its service thread and
  calls `.unwrap()` on the session bus connection inside that thread, which would panic if no
  session bus is running or if the bus name is already taken. `wrenn-platform` avoids this by
  probing `zbus::blocking::Connection::session()` and checking `NameHasOwner` before calling
  `souvlaki::MediaControls::attach`. Missing buses return a clean `Err(Error::SessionBus(_))`
  (logged and non-fatal at startup), and concurrent instances automatically fall back to
  `org.mpris.MediaPlayer2.wrenn.instance<pid>` per the MPRIS2 specification.

## MPRIS identity and metadata mapping

| Property | Value |
|---|---|
| Bus name | `org.mpris.MediaPlayer2.wrenn` (or `...wrenn.instance<pid>` if already owned) |
| `Identity` | `"Wrenn"` |
| `DesktopEntry` | `Config::desktop_entry` defaults to `Some("dev.wrenn.Wrenn")`, matching `rune::set_app_id` (note: `souvlaki` 0.9.3 does not yet expose the `DesktopEntry` property on either `use_zbus` or `use_dbus`, so KDE Plasma currently matches via `Identity` and the bus name; the config field is ready for future `DesktopEntry` support) |
| `xesam:title` / `artist` / `album` | The name of the current track's file without its extension, then its artist and album tags (empty strings omitted) |
| `mpris:length` | Track duration in microseconds (clamped to signed 64-bit MPRIS limits) |
| `mpris:artUrl` | Percent-encoded `file://` URL to the cached JPEG thumbnail in `$XDG_CACHE_HOME/wrenn/covers/<hash>.jpg` |
| `PlaybackStatus` & `Position` | `Playing`, `Paused`, or `Stopped`, with position anchor in microseconds |
| `Volume` | Normalized `0.0..=1.0` (`0.0` while muted); echoes back applied volume on `SetVolume` |

### Sync policy

`State::sync_media_controls` pushes updates on demand during `AppSpec::poll`:

- **Metadata** is pushed only when the active track's metadata, cover path, or duration changes (or
  cleared on `Stop`).
- **Playback status and position** are pushed on `Playing` / `Paused` / `Stopped` transitions, on
  track changes, and on explicit seeks (`seek_ms`, `seek_relative_ms`, restored position seek).
  Ordinary `PlayerEvent::Position` ticks do **not** push D-Bus updates because MPRIS clients
  interpolate elapsed time themselves.
- **Volume** is pushed when effective volume or mute state changes, and echoed back after an
  incoming `ControlEvent::SetVolume`. It is the current song's volume, so it can change with the song.

### Incoming `ControlEvent` handling

Events arrive from `souvlaki`'s service thread through `BgEvent::MediaControl` + Rune's `Waker` and
are applied on the UI thread like Wrenn's own controls:

- `Play`, `Pause`, `Toggle`, `Next`, `Previous`, `Stop` → transport handlers (`Play` after `Stop`
  reloads the current queue track).
- `Seek(delta_ms)`, `SetPosition(ms)` → relative or absolute seek clamped to track duration.
- `SetVolume(0.0..=1.0)` → sets `State::volume` (`0..=100`), unmuting when raised above 0. Like the
  slider, it changes only the current song when volumes per song are on.
- `Raise` → `tx.focus_window(...)` on the main window.
- `Quit` → `tx.quit()`, which runs `App::on_quit` to flush SQLite state and cleanly release the
  MPRIS bus name.

## Media keys and Rune findings

On KDE Plasma (Wayland and X11), hardware media keys (`Play/Pause`, `Next`, `Previous`, `Stop`) are
captured globally by Plasma's media controller and routed to active players over MPRIS, so no extra
global hotkey registration is needed.

We also checked Rune at pinned revision `ebcbdc9`:

- Rune's global shortcut API (`App::global_shortcut` / `rune::Shortcut`, backed by XDG
  GlobalShortcuts on Wayland) only accepts keys in its `PhysicalKeyCode` table
  (`crates/rune-el/src/shortcuts/keys.rs`: letters, digits, `F1`–`F24`, navigation, `PrintScreen`, and
  punctuation) and does **not** support hardware media keys.
- Rune *does* deliver hardware media keys to a **focused** window as `Key::Media(MediaKey::...)`
  (`PlayPause`, `Play`, `Pause`, `Next`, `Previous`, `Stop`, `FastForward`, `Rewind`), which could
  serve as a focused-window fallback on desktops without an MPRIS daemon if ever needed.

## Testing without touching the real session bus

- **Unit tests (no D-Bus):** `nice -n 19 cargo test -p wrenn-platform -j 4` tests config defaults,
  percent-encoded `file://` URL conversion, duration clamping, `Playback` mapping, and all
  `ControlEvent` mappings without connecting to D-Bus. `crates/wrenn` tests use a fake
  `MediaControlsSink` to verify sync and event handling without touching D-Bus.
- **Private-bus MPRIS integration tests:** `crates/wrenn-platform/tests/mpris.rs` tests are
  `#[ignore]`d by default and require `WRENN_MPRIS_PRIVATE_BUS=1` so they refuse to run against
  the user's live session bus. Run them with:

  ```sh
  scripts/mpris-test
  ```

  `scripts/mpris-test` launches an isolated `dbus-run-session` bus, registers Wrenn's controls,
  verifies `Identity`, `PlaybackStatus`, `Metadata` (`xesam:title`, `xesam:artist`, `xesam:album`,
  `mpris:length`, `mpris:artUrl`), `Position`, and `Volume` via `playerctl` and `zbus`, sends
  `play-pause`, `next`, `previous`, `stop`, `position`, `volume`, `Raise`, and `Quit` back to
  assert every `ControlEvent` arrives, and checks `instance<pid>` fallback for a second instance.
- Headless, `--scene`, `--snap`, and test runs set `BackendConfig::media_controls = false` so they
  never register on the user's session bus.

## Linux desktop entry, CLI file opening, and install script

- **`packaging/linux/dev.wrenn.Wrenn.desktop`:** freedesktop desktop entry matching `APP_ID`
  (`dev.wrenn.Wrenn`), validated with `desktop-file-validate`. Launches `Exec=wrenn %U` for audio
  files and `.m3u`/`.m3u8` playlists.
- **Opening files and `file://` URLs from CLI / file manager (`crates/wrenn/src/paths.rs`,
  `state.rs`):** positional filesystem paths and percent-encoded `file://` URLs passed via
  `rune::extra_args()` are handled once the library loads (for terminal library and playlist
  commands such as `wrenn search` and `wrenn playlists`, see `docs/cli.md`):
  - Supported audio files are queued in argument order and played immediately if already indexed;
    for files not yet in the library, Wrenn adds their parent folder(s) to the library, scans them,
    and starts playback as soon as indexing finishes.
  - `.wrenn`, `.m3u`, and `.m3u8` files are imported as playlists.
  - Directory arguments are added as music folders and scanned.
  - **Single-instance forwarding:** on Unix, Wrenn is single-instance per data directory via an
    exclusive `control.lock` file and its control socket (`<data-dir>/control.sock`,
    `$XDG_RUNTIME_DIR/wrenn/control.sock`, or `/tmp/wrenn-<uid>/control.sock`). Launching a second
    non-headless GUI instance for the same data directory retries briefly if the primary is still
    starting, forwards any launch paths/URLs as an `open` request followed by `show`, and exits `0`
    on success without opening a second window (or exits `1` if the running instance fails to
    respond). Focusing an existing window on Wayland is best effort, as the compositor may refuse
    focus changes without an activation token. Headless/tooling runs (including `--snap`, `--scene`,
    `--tree`, `--script`, `--window-script`, `--playground`, `--plan`, `--hot-control`,
    `--list-scenes`) and live-reload dev runs (`rune dev -p wrenn` / `hot` / `RUNE_HOT=1`) never
    listen on or forward to the control socket.
- **`scripts/install-desktop`:** builds a release binary (`nice -n 19 cargo build --release -p
  wrenn -j 4`) and installs:
  - `~/.local/bin/wrenn`
  - `$XDG_DATA_HOME/applications/dev.wrenn.Wrenn.desktop`
  - `$XDG_DATA_HOME/icons/hicolor/<size>x<size>/apps/dev.wrenn.Wrenn.png` (`16`–`1024` px) and
    `scalable/apps/dev.wrenn.Wrenn.svg`
  - Refreshes desktop and hicolor icon caches when `update-desktop-database` /
    `gtk-update-icon-cache` (or `gtk4-update-icon-cache`) are available.

Supported flags:

```sh
scripts/install-desktop                  # build release and install to ~/.local
scripts/install-desktop --uninstall      # remove binary, .desktop entry, and icons
scripts/install-desktop --prefix DIR     # install/uninstall strictly under DIR/bin and DIR/share (ignoring XDG_DATA_HOME)
scripts/install-desktop --no-build       # skip cargo build and install an existing binary
scripts/install-desktop --bin PATH       # install a specific binary (implies --no-build)
```

Release tarballs ship `scripts/install-desktop` with `packaging/linux/install.sh`, a wrapper that
runs it with `--bin` pointing at the bundled binary. See docs/releasing.md.

## macOS and Windows notes

`souvlaki` already targets macOS (`MPNowPlayingInfoCenter` / `MPRemoteCommandCenter`) and Windows
(`SystemMediaTransportControls`) behind the same `wrenn-platform` API:

- `MediaControls::set_volume` is a no-op outside Unix/MPRIS (`MediaControls::supports_volume()`
  returns `false` on macOS/Windows).
- Windows SMTC requires an `HWND` in `souvlaki::PlatformConfig::hwnd`, and `souvlaki` panics without
  one. Wrenn doesn't pass it yet, so `MediaControls::new` returns `Error::Unsupported` on Windows.
  Rune's `WindowHandle::with_raw_handle` gives the handle. See `docs/windows.md`.
- macOS Now Playing requires an app bundle or `NSApplication` run loop; `MediaControls::new` should
  be verified on macOS when macOS support begins.
