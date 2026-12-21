# Changelog

All notable changes to Wrenn are listed here. Each entry describes what changed for someone using
Wrenn, not how the code changed. Released versions group their entries under Added, Changed, Fixed
and Removed. See docs/releasing.md.

## Unreleased

- Query and manage your music library, folders, and playlists from the terminal with commands like
  `wrenn search`, `wrenn tracks`, `wrenn albums`, `wrenn artists`, `wrenn playlists`,
  `wrenn playlist ...`, `wrenn folder ...`, and `wrenn scan`.
- Control playback, volume, shuffle, repeat, the play queue, and the window of a running Wrenn
  instance from the terminal (`wrenn status`, `play`, `pause`, `toggle`, `stop`, `next`, `prev`,
  `seek`, `volume`, `shuffle`, `repeat`, `queue ...`, `open`, `show`, `quit`); library and playlist
  CLI changes stay in sync with the open window.
- Opening Wrenn or passing audio files, folders, or playlists while Wrenn is already running reuses
  the existing window instead of opening a second one.
- Pass `--json` to any CLI command for machine-readable JSON output in scripts and tools.

## 0.1.0 - 2026-12-14

### Added

- Add music folders with the folder picker or by dropping them on the window. Wrenn scans them in
  the background, rereads only the files that changed, and keeps a folder's songs while its drive
  is unplugged.
- Browse your music by song, artist, album and playlist. Album covers come from the files' tags or
  from a `cover.jpg` in the album's folder.
- Search the whole library as you type. Press `/` or Ctrl+F to search and Esc to clear it. Case and
  accents don't matter.
- Play music through mpv with no gap between tracks, with shuffle, repeat, a seek bar and volume.
  Wrenn skips a song it can't play and says so.
- Drag songs in the play queue to reorder them, and use "Play next" or "Add to queue" from a song's
  right-click menu. The queue, the playback position and the volume come back when you reopen
  Wrenn.
- Create, rename, reorder and delete playlists, and save the queue as a playlist. Import and export
  playlists as `.wrenn` files or M3U8. Wrenn finds songs that were moved or renamed, and keeps
  missing ones in the playlist until they turn up.
- Control playback with your keyboard's media keys and the Plasma media widget, which shows the
  current song and its cover.
- Resize the window down to 380 by 560 pixels. Narrow windows fold the player into a side rail that
  Ctrl+E opens and closes, and small windows put the player above tabbed lists.
- Open songs, folders and playlists from the file manager or the command line.
- Wrenn follows your system's dark or light setting.
- `wrenn --version` shows which build you are running.
