# Changelog

All notable changes to Wrenn are listed here. Each entry describes what changed for someone using
Wrenn, not how the code changed. Released versions group their entries under Added, Changed, Fixed
and Removed. See docs/releasing.md.

## Unreleased

### Added

- Go back and forward between the pages you opened with the side buttons of the mouse, `Alt+Left` and
  `Alt+Right`, or the back and forward keys of the keyboard. In the big view, back closes it.
- Swipe sideways with two fingers on the touchpad to go back or forward. An arrow comes in from the
  side, and the page changes when you lift your fingers. Move them back first to cancel.
- Wrenn runs on Windows 11, with an installer, media keys and the media panel, and the same commands in
  the terminal. Your library is in `%LOCALAPPDATA%\wrenn`.

### Changed

- The strip at the top of the window is gone. Search is now the first line of the list it searches,
  with the music folders and settings buttons above it, beside the views. The wren sits at the end of
  that row, and a click on it opens About.
- The progress of a scan shows on the search line.
- The sections in Settings have icons, and so do the lines on the About page, where icons also replace
  the Copy and Open buttons.
- The back button goes to the page you came from, where you left off. An artist you opened from the
  songs leads back to the songs, not to the list of artists.
- Up next is now a folded strip of paper that hangs on the player, with one song on each fold. Point at
  a song to open its fold and to get the button that removes it. The thin closed folds at the bottom
  are the songs that don't fit.
- Up next opens at the next song and moves on with the music. It stays where it is while you scroll
  through it.

### Fixed

- The × in the search field clears the search again.
- The choices in Settings are no longer cut off in narrow windows. In the narrowest ones, the list of
  sections shows only its icons.
- Another artist opened from an artist's page starts at the top of the list.

## 1.2.0 - 2027-01-01

### Added

- The window takes its colors from the cover of the song that is playing: the background from the
  cover's main color, and the buttons, the seek bar and the selection from its second color. Songs
  without a cover and black-and-white covers keep the grey and amber colors. "Adaptive colors" under
  Appearance in Settings limits this to the accent, or turns it off.
- A big view of the playing song. Click the big cover to clear the window and see it as large as it
  gets, in the quality of the picture in the file. Click it again or press `Esc` to go back. `F11` or
  the button in the corner makes it fill the whole screen. You can also spread out the covers of the
  songs before and after, and click one to play it.
- Options for the big view, under its gear and in the new Big view section in Settings. The controls
  can dim or hide while the pointer rests, after 3, 5, 10 or 30 seconds. You can also hide the covers
  behind the big one, open the big view on the whole screen right away, and keep the screen on while a
  song plays in it.
- Tuck the player and the queue away at the right edge in wide windows too, for a wider list of songs.
  Click the folded corner of the player or press `Ctrl+E`, and do the same to open them again. Wide and
  narrow windows each remember it, also after a restart.
- The seek bar shows how loud the song is along the way. The first time a song plays, Wrenn measures it
  in the background, and the bar is a plain line until then.
- Every song in Songs, on artist pages and in playlists has its cover beside its title.
- The covers of the next three songs lie under the big cover.
- Click the title of the song that is playing to find it in the list.

### Changed

- This version upgrades your library when it first opens it. Wrenn 1.1.0 and older can't open the
  library after that.
- Songs, Artists and Playlists are no longer folder tabs. Each has a folded-paper figure, and a wave
  along the edge of the sheet runs to the one you open. In small windows, the number of songs in the
  queue is now at the top of "Up next".
- The play button is a paper plane that folds into the pause button.
- The song that is playing stands out in the lists as a strip of paper pulled out of the sheet.
- In narrow windows, the folded corner of the player replaces the arrow button that opened it and
  tucked it away.
- Artists show a cover from one of their songs instead of their first letter.

## 1.1.0 - 2026-12-31

### Added

- Rename a song: right-click it in a list, in the queue or under the big cover, and choose "Rename…".
  This renames its file. The song stays in your playlists and keeps its volume, and plays on if it's
  playing. The message at the bottom has an "Undo" button.
- Wrenn remembers the volume of each song. The volume slider, the media controls and `wrenn volume`
  now change only the song that is playing, and that song plays at the same volume every time. All
  other songs play at "Volume for other songs", under Playback in Settings, which starts at the
  volume you have now. To have one volume for all songs again, turn off "Remember volume for each
  song" there.
- "Show in file manager" in the right-click menu of a song opens its folder.
- Long lists have a scroll bar: a thin line at the right edge that grows when you point near it. Drag
  it, or click above or below it.
- Wrenn reopens at the size you left it, and maximized if it was maximized.

### Changed

- This version upgrades your library when it first opens it. Wrenn 1.0.0 and older can't open the
  library after that.
- Songs are now called what their files are called, without the extension, everywhere in Wrenn and in
  the terminal commands. Search looks for these names too. Before, Wrenn showed the title stored in
  the file. That title isn't changed, and artists still come from the file.
- Small windows have an Artists tab, where the Albums tab was.

### Removed

- Albums are gone from the app: the Albums tab and pages, the Album column in Songs and playlists,
  "Go to album", and album names under songs. Searching for an album's name still finds its songs, and
  the terminal commands for albums still work.

## 1.0.0 - 2026-12-31

### Added

- Undo a cover change. After you set, remove or restore a song's cover, the message at the bottom has
  an "Undo" button.
- Bring back a song's previous cover later: right-click the song and choose "Restore previous
  cover…", or run `wrenn cover restore`. Previous covers are kept for 30 days unless you choose
  another time. Covers you replaced or removed with 0.3.0 weren't kept, so they can't be restored.
- A Settings page, opened with the gear at the top of the window. Choose a light or dark theme or
  follow the system, choose how long previous covers are kept, see and delete the saved ones, and
  find Wrenn's version and links.

### Changed

- This version upgrades your library when it first opens it. Wrenn 0.3.0 and older can't open the
  library after that.

## 0.3.0 - 2026-12-23

### Added

- Set a song's cover image. Right-click a song or the now-playing cover and choose "Set cover…", or
  drop a JPEG, PNG or WebP image on either one. You see the old and new covers before anything
  changes, and can crop an image that isn't square or keep all of it. The cover is saved inside the
  music file, so other players show it too.
- Remove the cover stored in a song with "Remove cover…".
- Change covers from the terminal with `wrenn cover set` and `wrenn cover remove`.

### Changed

- When an album's songs have different covers, the album now shows the most common one.

### Fixed

- Covers that aren't square are no longer stretched.
- Covers stored in WavPack files now show.

## 0.2.0 - 2026-12-22

### Added

- Use Wrenn from the terminal. `wrenn search`, `wrenn albums`, `wrenn artists`, `wrenn tracks` and
  `wrenn playlists` show your library, the `wrenn playlist` commands create, edit, import and
  export playlists, and `wrenn folder add` and `wrenn scan` manage your music folders. `wrenn help`
  lists every command.
- Control the open Wrenn window from the terminal: `wrenn status`, `play`, `pause`, `next`, `prev`,
  `seek`, `volume`, `shuffle` and `repeat`, and `wrenn queue` to see and change the play queue.
  Playlists you change in the terminal show up in the open window right away.
- Add `--json` to any terminal command to get output that scripts and other programs can read.

### Changed

- Opening songs, folders or playlists while Wrenn is already running now hands them to the open
  window instead of starting a second copy of Wrenn.
- Wrenn runs on a new version of Rune, the toolkit that draws its window. On Linux, Rune now
  handles the window, keyboard, mouse and graphics with its own code instead of borrowed libraries.
  Everything should look and work as before; please report anything that doesn't.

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
