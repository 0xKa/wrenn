# Changelog

All notable changes to Wrenn are listed here. Each entry describes what changed for someone using
Wrenn, not how the code changed. Released versions group their entries under Added, Changed, Fixed
and Removed. See docs/releasing.md.

## Unreleased

- `wrenn --version` prints the version, and for builds that aren't a tagged release, the commit
  they were built from.
- Open local audio files, folders, and `.wrenn` / `.m3u` / `.m3u8` playlists directly from the file
  manager or command line (positional paths and `file://` URLs).
- Faster launch, lower memory usage when browsing large album cover grids, faster first scan of
  large music folders (parallelized tag reading and cover thumbnailing), and smoother sorting and
  scrolling on 50k-track libraries.

- Playlists end to end: create, rename inline, delete (with confirmation popover), play, and
  drag-to-reorder playlists; save the play queue as a playlist; add tracks via the right-click "Add
  to playlist" submenu (or "New playlist…") and remove entries from playlist views.
- Portable `.wrenn` (v1 JSON) and M3U/M3U8 playlist import and export via native file dialogs or
  drag-and-drop onto the window, matching tracks across moved libraries and renamed files by exact
  path, relative path, MusicBrainz recording ID, 64 KiB BLAKE3 fingerprint, and normalized artist +
  title + duration; unmatched entries are kept dimmed and automatically relinked on later scans.
- System media controls and hardware media keys via MPRIS (Linux): publishes track metadata, album
  cover art, playback status, seek position, and volume to desktop widgets and lock screens, and
  handles Play, Pause, Play/Pause, Next, Previous, Stop, Seek, SetPosition, SetVolume, Raise, and
  Quit.
- Embedded window icon (`rune::set_app_icon`), Linux desktop entry
  (`packaging/linux/dev.wrenn.Wrenn.desktop`), and `scripts/install-desktop` installer (with
  `--uninstall`) for the binary, desktop file, and hicolor icons.
- Responsive narrow (680–1080 px) and small (< 680 px, down to 380×560) paper-sheets layouts:
  push-docked right rail toggling between 88 px peeking strips and a 264 px compact stack via
  chevron or `Ctrl+E` (animated, hiding the Album column when expanded), stacked top player +
  tabbed `Up next` / `Songs` / `Albums` / `Playlists` compact two-line lists on small windows,
  adaptive desk search/scan progress, viewport-clamped popovers, and wrapped empty-queue hint text.
- Real audio playback via `libmpv` with gapless track transitions (honoring repeat and shuffle),
  error skip-ahead toasts, dynamic window title while playing, and ~0 idle wakeups when paused or
  idle.
- Real SQLite music library loaded asynchronously at startup (`$XDG_DATA_HOME/wrenn/library.db`,
  cover thumbnails in `$XDG_CACHE_HOME/wrenn/covers/`, or `--data-dir <dir>`), with incremental
  background folder scanning and subtle desk progress (`Scanning 1,234 / 5,000`).
- Music folders popover on the desk to inspect, add (via native folder picker), remove, or rescan
  folders, plus drag-and-drop of files or folders onto the window with toast feedback.
- Play queue, current track, playback position, volume, mute, shuffle, and repeat state saved to
  SQLite and restored paused on launch.
- Desktop paper-sheets UI in Graphite (dark) and Neutral (light) themes with bundled Bricolage
  Grotesque and Spline Sans Mono typography and sharp-origami UI icons.
- Library sheet with Songs table (sorting, keyboard navigation, truncation tooltips, right-click
  context menu), Artists list and drill-down, virtualized Albums cover grid and album view, and
  Playlists list and detail view with dimmed missing entries.
- Live desk search (`/` or Ctrl+F, Esc to clear) with case- and diacritics-insensitive filtering.
- Folded-corner Now Playing sheet with album cover, seek slider, transport controls, shuffle and
  repeat toggles, and volume/mute controls.
- Stacked Queue sheet with click-to-jump, drag-to-reorder, and hover remove controls.
- Empty library screen with paper wren mark and "Add music folder" action.
