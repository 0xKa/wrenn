# Design

Wrenn's visual identity: what has been decided, why, and what is still open. Read it before
designing or styling any UI, and update it when a decision changes.

## Decided

| Decision | Choice | Why |
|---|---|---|
| Overall look | Wrenn's own look, not native Breeze. It follows the system light or dark setting, unless the user picks one in Settings. | One identity on Linux, macOS and Windows, while still respecting the user's theme choice. |
| App icon | The isometric white paper wren. See `docs/icon.md`. | |
| Top of the window | **No header.** Search is the first line of the library sheet, and the wren sits on the string beside the buttons (below). | The user disliked the empty strip with the search field far from the list. The list has the same room as before. |
| Main layout | **Paper sheets** (below). | It carries the origami icon into the whole UI, while keeping a familiar library-plus-player structure. |
| Color scheme | **Graphite** (dark) and **Neutral** (light), with **deep amber** (`#F59E0B`) at medium loudness (below). While a song with a colored cover plays, the cover's colors take their place. | Two quiet neutrals let the sheets and cover art breathe, while one loud accent marks playback and selection cleanly. |
| Typography | **Bricolage Grotesque** (UI & titles) + **Spline Sans Mono** (numbers & times), both bundled OFL. | Expressive, distinctive character that stays consistent across Linux, macOS and Windows; monospace keeps track numbers and durations aligned. |
| Density | **Compact:** 13 px body, 32 px track rows. | Fits large local libraries cleanly without wasting vertical space. |
| Narrow windows | **Push-docked side rail ↔ 88 px peeking strip** (680–1080 px). | Keeps the two-column paper-sheets mental model with zero overlays or scrims, while letting the track table reclaim full 5-column width whenever the rail is tucked. |
| Small windows | **Stacked sheets** (< 680 px, down to ~380 px). | Rotates the same two-sheet paper model from side-by-side into top-to-bottom with zero overlays or scrims. |
| View switcher | **Folded figures on a string** (below). | The user found the folder tabs it used to have plain. This carries the origami icon and the music into the switcher, and every view gets its own picture. |
| Now playing and the playing song | **Pleated seek bar, paper-plane play button, pile of covers, pulled strip** (below). | The user wants the paper idea to reach the parts that move with the music. The volume slider stays as it is. |
| Up next | **A folded strip of paper that hangs on the player** (below). | The user found the separate stack of sheets plain, and wanted the queue connected with the playing song. The folds match the seek bar. |
| Adaptive colors | **The background takes the cover's main color, and the accent its second color** (below). Settings can limit it to the accent or turn it off. | The user wants the window to change with the music. The second color keeps the accent apart from the background. |
| Covers in song lists | **Crooked prints:** small printed photos with a pale edge, laid down a little crooked (below). | Covers are quicker to spot than titles, and the prints match the pile under the big cover. Rows stay as low as they were. |
| Clicking the big cover | **The big view:** the sheets slide off the desk and the cover grows in the middle (below). `F11` takes it to the whole screen. | The user wants to sit back and look at the cover. It is the same desk and the same pile, so it doesn't feel like another window. |
| Artist tiles | **One cover:** a small square cover from one of the artist's songs, not a letter. | Simple, and it shows the user's own music. |
| Covers that aren't square | **Natural shape:** centred in the square slot with the usual rounded corners, and no bars, border or background. In song lists, the print's edge follows the shape. | Shows the picture as it is, without frames that look like part of it. |
| Changing a cover | **A preview dialog, then Save cover** (below). | The image is written into the user's file, so nothing happens on a menu click or a drop alone. |
| Undoing a cover change | **Undo in the toast, and Restore previous cover…** for 30 days (below). | A wrong picture or a wrong song is noticed right away or much later, and both should be fixable. |
| Song names | **The file's name,** without the extension, everywhere. | The user wants a song to be called the same in Wrenn and in the file manager. |
| Renaming a song | **A small dialog, then Undo in the toast** (below). | It renames the user's file, so it takes a confirmation, and a typo should be easy to take back. |
| Albums | **Not shown anywhere in the app:** no tab, pages, column or album names. | The user doesn't browse by album. The library still stores them, and the terminal commands still list and play them. |
| Settings | **A page in the library sheet** (below), opened by a gear beside the views. | No second window and no overlay, and it has room to grow. |
| UI icons | **Sharp origami** — custom minimal SVGs (`1.75 px` stroke, square caps, miter joins, solid transport). | Echoes the faceted isometric paper wren and crisp 3 px sheet corners; embeds directly via `rune::Icon::svg`. |

## Layout: paper sheets

Every panel is a sheet of paper resting on a desk. At the default 1280×800 window:

```
┌───────────────────────────────────────────────────────────────────────┐
│ ♪ Songs ♟ Artists ≣ Playlists folders gear wren  ┌───────────────────◸│
│ ∿∿∿∿∿∿∿───────────────────────────────────────┐  │ Now playing       ││
│ │ Search                                      │  │ big cover         ││
│ ├─────────────────────────────────────────────┤  │ title · artist    ││
│ │ Library sheet: track table, artist list or  │  │ seek, controls    ││
│ │  playlist, depending on the view            │  ├───────────────────┤│
│ │                                             │  │ Queue: up next    ││
│ │                                             │   ╲ next song     ╱  │
│ │                                             │   ╱ the one after ╲  │
│ └─────────────────────────────────────────────┘   ═════════════════  │
└───────────────────────────────────────────────────────────────────────┘
```

- **Window size:** 1280×800 the first time. After that, Wrenn reopens at its last normal size, and
  maximized if it was. It never reopens in full screen.
- **Desk:** the window background. The sheets start 14 px below the top of the window. The app's name
  is only in the window's title bar.
- **Library sheet:** the largest sheet, on the left. The view switcher on its top edge
  opens Songs, Artists and Playlists. At the end of that edge are the Music folders and Settings
  buttons, and the wren.
- **The wren** stands on the string, like a bird on a wire, and looks at the views. A click opens About.
  In light mode its paper is darker, because white is hard to see on the light desk.
- **Search line:** the first line of the library sheet, in every view. It has no box. The magnifier is in
  line with the track numbers, and the text with the titles. The line under it takes the accent color
  while the field is focused or has text. At its end are a `/` as a hint for the shortcut, the progress
  of a scan, and the × while there is text. Settings hides the search line, and `/` or `Ctrl+F` leaves
  Settings.
- **Going back:** the back button of an artist, a playlist or Settings returns to the page that was open
  before, scrolled to where it was. Every view, artist, playlist and section of Settings is a page, and
  so is *Up next* in small windows. A search, a menu or the big view isn't. Deleted playlists are
  skipped. The side buttons of the mouse, `Alt+Left` and `Alt+Right`, and the back and forward keys of a
  keyboard do the same, and forward undoes a step back. There is no forward button. In the big view, back
  closes it. Under a dialog they do nothing.
- **Swiping:** two fingers moved sideways on a touchpad do the same as the side buttons of the mouse. The
  content's direction counts: moving it to the right goes back. One swipe is one page, and a scroll
  that starts up or down never turns into a swipe (`swipe.rs`). A round arrow comes in from the side
  with the fingers, inside a see-through accent ring that grows. After about a centimeter the circle
  turns accent, and lifting the fingers then changes the page. Lifting them earlier, moving them back
  or resting them for 4 seconds cancels it, and the arrow slides out again. There is no arrow when
  there is no page to go to. With reduced motion it stays in one place and doesn't animate out.
- **An empty library** only has the two buttons, at the top right. The wren is on the card in the middle.
- **Now-playing sheet:** top right, with the big cover, title, artist, seek bar, transport
  controls, and a compact volume bar (mute toggle, slider, and mono percentage) below a hairline
  divider. Its top-right corner is folded. On desktop widths between 1080 and 1160 px, the right
  column tightens from 336 px to 312 px and the cover scales to keep both controls and three queue
  rows visible without clipping.
- **Queue:** hangs on the now-playing sheet without a gap, and shows what's up next (see *Up next*
  below).
- **No bottom bar.** The player lives in the now-playing sheet.

- **Scroll bars:** every list that is longer than its sheet has one, always visible: a 3 px line in
  see-through ink at the right edge. It grows to 7 px and gets stronger when the pointer is within
  14 px of the edge, and can be dragged or clicked above and below. It never has the accent color,
  which marks what is playing, and it doesn't take the cover's colors. Buttons at the end of a row stay clear of it.

Rules for the paper look:

- **Restraint.** The metaphor lives in shape, layering and shadow. No paper textures, grain or
  torn edges.
- **One folded corner,** on the now-playing sheet. It marks what is playing.
- **Sheets have small corner radii (about 3 px) and soft shadows,** so they read as paper rather
  than cards.

### Narrow windows (680–1080 px, e.g. 900×600)

The right-hand now-playing and queue sheets stay docked beside the library sheet with no overlay or
scrim, toggling between two side-by-side states (tucked until the user opens them, and
toggleable via the folded corner of the now-playing sheet, clicking the peeking cover/queue, or `Ctrl+E` / `Cmd+E`,
with a 200 ms ease-out width animation). The open player stays solid while it slides to the edge, where
it turns into the strip:

- **Tucked (88 px peeking sheets, the default here):** the right sheets narrow to a pair of
  peeking edges flush against the right side of the window (accent left edge on Now Playing, cover
  thumbnail, seek bar and timestamps, play/pause + prev/next; upcoming cover stack on Queue).
  The library sheet expands into the freed width.
- **Expanded (264 px tightened rail):** the right sheets widen into the player with the queue
  hanging on it (up to 168 px cover, full title/artist, full seek bar and shuffle/repeat controls,
  and the folds of the queue that fit, omitting the volume row to leave room for them at 600 px height),
  while the library sheet narrows cleanly beside them. Both states show all 4 track-table columns
  (`#`, `Title`, `Artist`, `Time`).
- **The folded corner is the button.** It has no icon. It is at the top right while the rail is
  expanded and at the top left while it is tucked, on the side the rail's edge moves to. Under the
  pointer it turns over 12 px further and uncovers a sheet in the accent color. In small windows, where
  there is nothing to tuck away, the fold is only decoration.
- **Wide windows (from 1080 px) do the same.** There the player is open by default, and tucking it away
  gives the songs up to 284 px more. The strip is the same as in narrow windows, and its queue shows as
  many covers as fit its height.
- **Each remembers its own state,** also after a restart, so a window that is made small for a moment
  doesn't change how the wide one looks.
- **Below about 720 px with the player open,** the string only has room for the views. The buttons and the
  wren are at the end of the search line then, as in small windows.

### Small windows (< 680 px, down to 380×560 min size, e.g. 420×620)

Below 680 px wide, the two sheets stack vertically with no overlays or scrims (window `min_size` is
`380×560`):

- **Search line:** has the buttons and the wren at its end, because the four views fill the string. It is
  in all four views, and the scan counter is compact (`1,234/5,000` with full tooltip). In Settings,
  the buttons are in its header.
- **Top sheet (Now playing):** folded top-right corner (`22 px`), compact horizontal header
  (`74 px` cover beside title and clickable artist, full seek bar, and all five transport
  controls underneath).
- **Bottom sheet (Queue / Library):** the view switcher along its top edge opens `Up next`, `Songs`,
  `Artists`, and `Playlists`, using compact two-line rows (`42 px` height: title + artist,
  right-aligned mono duration). The number of songs in the queue is at the top of `Up next`. Its
  folds lie on the desk, so the sheet ends below the search.
- **No fifth view in small windows:** the four fill a 380 px window.

## View switcher: folded figures on a string

It is on the top edge of the library sheet, and of the bottom sheet in small windows.

- **Each view has a folded-paper figure and its name:** a note for Songs, a person for Artists, a stack
  of sheets for Playlists and, in small windows, a play arrow for Up next. There are no tab shapes.
- **The open view:** its name is bold and its figure is in color, in the wren's cream shades in dark
  mode and ink shades in light mode, with one facet in the accent color. The other figures are grey.
- **The top edge of the sheet is a string.** Under the open view it is a wave in the accent
  color. The rest is a plain line, and all of it is while Settings is open.
- **Switching:** the wave runs along the string to the new view while its figure folds up from a flat
  square. After 0.9 s everything holds still. With reduced motion, the switch is instant.
- **Up next has no count** in the small-window switcher, to save space. The count goes at the top of the
  queue instead.

## Now playing and the playing song

- **Seek bar:** the song's loudness as folded strips of paper, in the accent color up to the current
  position and grey after it. Wrenn measures each song once, in the background. Until then, the bar is a
  plain line in the same space, and the strips rise when they're ready.
- **Play button:** no circle. Play is a faceted paper plane in the accent color pointing right, which folds into the two
  pause bars while the song plays. With reduced motion, it changes at once.
- **Cover:** the covers of the next three songs lie underneath, darker and a little crooked. The cover
  takes 90% of its space to make room. Without next songs it lies alone.
- **Playing song in a list:** a strip of paper, lifted off the sheet and pulled a little way past its
  left edge, with an end in the accent color, the speaker icon and a bold name. It follows the list when
  it scrolls. The queue marks its current row with a filled fold and an accent edge instead.

- **Covers in song lists:** every song has its cover beside its title, as a small print (28 px, with a
  2 px edge, white `#F4F2EC` in light mode and grey `#97948C` in dark mode, where white glares) turned by 2 to 5 degrees. A song's print is always turned the same
  way. The playing song's is larger (38 px), straight, and lies on top of the rows around it. Songs,
  artist pages and playlists have them, in every window size. Up next has them a little larger (31 px). A missing
  song in a playlist has a blank, faded print.
  A cover that isn't square gives a print of its own shape.
- **Title:** a click finds the song in the open list. If it isn't there, Songs opens, without a search.

## The big view

A click on the cover in the now-playing sheet opens it, in every window size. In the tucked strip,
a click on the cover opens the player instead.

- **Opening:** the sheets slide off the desk, and the cover and its pile move to the middle and grow, in
  0.45 s. Everything else waits where it was: the list comes back at the same place.
- **What is there:** the cover, and below it the title, the artist, the seek bar, the transport controls
  and the volume, straight on the desk. The cover takes all the room that is left. In the top right
  corner are buttons for the options, to spread the covers, for full screen, and to close.
- **The picture** is the one in the song's file, up to 2048 px, not the small copy the lists show. The
  small copy is there until it has been read.
- **Closing:** a click on the cover, `Esc`, or the button in the corner.
- **Full screen:** `F11` or the button. `F11` from the list opens the big view in full screen, and a
  second `F11` goes back to the list. `F11` from the big view only switches the screen. Closing always
  brings the window back as it was. With *Open in* set to Full screen, a click on the cover goes there.
- **Idle:** after 3 s without the pointer or a key, the buttons in the corner and the pointer fade. The
  controls stay, because the user wants them there. A setting can **dim** them to about a third, or
  **hide** them and let the cover grow into their room. The title and the artist always stay. Nothing
  fades while a menu, a dialog, the options or a toast is open. Once controls are hidden, the first
  click only brings them back.
- **Options:** the gear opens a short list under small headings. *When idle*: Controls (**Keep | Dim |
  Hide**, one choice because they exclude each other) and Wait (3, 5, 10 or 30 s). *Cover*: Show covers
  behind. *Screen*: Open in (**Window | Full screen**) and Keep screen on. While the list is open, the
  view shows at once what it looks like when idle. Otherwise a change would seem to do nothing until
  the wait is over. `Esc` or a click beside the list closes only the list.
- **The fan:** the button, or a click on the covers that peek out under the big one, spreads the
  covers of two songs before and two after. A click on one plays it, and the covers move over. The
  queue keeps its order.
- **The cover's menu and dropping an image on it** work as in the sheet.
- **Reduced motion:** everything happens at once.

## Up next: a folded strip

The queue is one long strip of paper that hangs on the player, folded once for every song (`ui/queue.rs`,
`up_next.rs`). In small windows it hangs below the search.

- **Folds:** 43 px for each song. The edges go in by 9 px over one song and out over the next. Folds that
  face up are lighter at the top, and those that face down get darker towards the bottom. Light mode has
  less than half the shade, because shadows look stronger on white.
- **The first line** has the title, the number of songs to come, and an icon that saves the queue as a
  playlist. Its lower corners follow the fold that is scrolled under it.
- **Closed folds:** up to five thin ones at the bottom stand for the songs that don't fit. They open one
  after the other while the queue is scrolled, and run out with the songs.
- **Under the pointer** a fold opens flat, and the time makes room for the × that removes the song.
- **It follows the music.** It opens at the next song, and when a song ends, the next fold moves up under
  the title. The playing song and those before it are above, a scroll away. After scrolling by hand,
  it stays there for 10 seconds, so nothing moves away while someone is looking.
- **Without songs** it is a short flat sheet that says how to add some.

## Changing a song's cover

- **Where:** *Set cover…* and *Remove cover…* are in a song's context menu, and are the whole menu
  when right-clicking the now-playing cover, in every layout. *Remove cover…* is red, and disabled
  when the song has no cover. Dropping an image on a song or on the now-playing cover is the same
  as *Set cover…*. The target gets an amber outline, and the big cover says "Drop to set cover".
- **Set dialog:** Current → New, the song, one sentence on what gets saved, Cancel and **Save
  cover**. Only when the image isn't square, a **Crop | Show whole image** switch appears. Crop is
  the default, and dragging the new cover moves the crop.
- **Remove dialog:** Current → After, where After shows the folder's cover if one takes over, and a
  red **Remove**. It says for how long the cover can be restored.
- **Undo:** the toast after saving, removing or restoring a cover has an amber **Undo** and stays for
  10 seconds. Undo doesn't ask first. If another app changed the cover meanwhile, Wrenn says so and
  leaves it.
- **Restore previous cover…** is between *Set cover…* and *Remove cover…* in a song's context menu,
  only while there is one. It isn't in the now-playing cover's menu. Its dialog shows Current →
  Previous ("No cover" if there was none) and an amber **Restore**. The two covers swap, so restoring
  can be undone the same way.
- **One song only.** There is no whole-album version.
- The dialog closes at once and a toast reports the result. Unreadable images show a toast and
  never open the dialog.

## Renaming a song and finding its file

- **Where:** *Show in file manager* and *Rename…* are in the context menu of songs, playlist entries,
  queue rows and the now-playing title, in every layout. The queue's menu also has *Remove from
  queue*.
- **Dialog:** the name without the extension, selected and ready to type over. Below it, what the file
  will be called, or in red why that name can't be used. `Enter` or the amber **Rename** saves.
- **A name that can't be used** keeps the dialog open, with what was typed. Otherwise it closes, and
  the toast has an amber **Undo**.
- **During a scan** the dialog closes at once, and a toast says the song will be renamed after it.

## Settings

A gear at the end of the string, beside the folders button, opens Settings in place of the library sheet's
content. While it is open, the gear is in the accent color on a tab-colored fill and no view is open in
the switcher. `Esc`, the gear or any view closes it. The back button goes to the previous page, which can
be another section.

- **Layout:** a header with a back button, a 150 px section list on the left, and the section's
  settings on the right. In small windows the list is a page of its own. When the sheet leaves the
  settings less than 265 px, the list shows only its icons (48 px), with the names in tooltips.
- **Sections have an icon** before their name, in the accent color for the open one. On the About page,
  each line has an icon too, and its button is only an icon with a tooltip.
- **A setting** is one row: its name, one sentence in muted ink, and its control at the right. Wide
  controls go below the text when there's no room beside it. Rows are divided by hairlines. A choice's
  label is never cut: each segment is as wide as its label needs.
- **Changes apply at once.** There is no Save button. A typed number counts when the user is done
  typing, and an invalid one goes back to the last valid one.
- **Appearance:** Theme, **System | Light | Dark**, and Adaptive colors, **Off | Accent only |
  Full**, Full by default.
- **Playback:** Remember volume for each song, **On | Off**, on by default. While it is on, *Volume for
  other songs* (1 to 100) sets the songs the user hasn't changed. It starts at 75, so a quiet song can
  still be turned up. The slider in the now-playing sheet always shows what the current song plays at.
- **Big view:** the same options as the list under the gear in the big view, with a sentence for each.
  Both show and change the same settings.
- **Covers:** how long previous covers are kept, **7 days | 30 days | 90 days | Custom** (1 to 3650
  days), and how many are saved. **Show covers** opens *Saved covers*, a list with *Restore…* and a
  delete button per song, and *Delete all…*, which asks first. Songs that are no longer in the
  library are dimmed and can only be deleted. Songs that had no cover aren't listed.
- **About:** version, links, and the library folder.

To add a section, see the top of `crates/wrenn/src/ui/settings.rs`.

## Color scheme: Graphite, Neutral and deep amber

Two neutral palettes — **Graphite** in dark mode and **Neutral** in light mode — paired with one
loud accent, **deep amber** (`#F59E0B`), at medium loudness. Starting tokens (exact shadow, border
and tint values will be fine-tuned once rendered in Rune):

| Role | Dark (Graphite) | Light (Neutral) | Notes |
|---|---|---|---|
| Desk | `#131313` | `#E8E8E5` | Window background behind the sheets. |
| Paper | `#242424` | `#FBFBF9` | Sheet surface. |
| Ink | `#EDEDEA` | `#131313` | Primary text and icons. |
| Muted ink | `#979795` | `#80807F` | Secondary text, column headers, timestamps, views that aren't open. |
| Small fields / quiet buttons | `#1C1C1C` | `#F1F1EE` | Sits between desk and paper. |
| Hairline / divider | `#383838` | `#E6E6E4` | Table header rule and seek track background. |
| Folded corner | `#3C3C3C` | `#D3D3D0` | The folded triangle on the now-playing sheet. |
| Row hover | `#2E2E2E` | `#F1F1EF` | Subtle neutral highlight on hovered rows. |
| Accent | `#F59E0B` | `#F59E0B` | Deep amber. |
| Accent icon / text | `#F59E0B` | `#96640E` | Darkened in light mode for small icons on paper. |
| On-accent ink | `#131313` | `#131313` | Text and icons on buttons filled with the accent. |
| Row selection | `#523F1E` | `#F9E3BB` | Accent mixed into paper (22% dark, 26% light). |

Rules for using amber and elevation:

- **Medium loudness.** Deep amber marks the play/pause button, the wave and one facet in the view
  switcher, the seek bar, active transport toggles (such as repeat), the end of the playing strip, and
  the selected-row tint. The now-playing sheet stays paper rather than solid amber.
- **No amber body text in light mode.** Raw `#F59E0B` on `#FBFBF9` has too little contrast. In
  light mode, the playing row uses bold primary ink (`#131313`) with the amber end of its strip, and
  small accent icons use the darkened amber (`#96640E`). In dark mode, `#F59E0B` reads cleanly on
  `#242424`.
- **Dark-mode elevation.** To keep dark sheets reading as layered paper instead of flat cards,
  Graphite pairs a clear desk-to-paper step (`#131313` to `#242424`) with heavier drop shadows and
  a faint light edge along each sheet (`#EDEDEA` at ~7% along the top, ~3.5% inner border).

## Adaptive colors

While a song plays or is paused, Wrenn takes its colors from that song's cover:

- **Main color:** a tint on the desk, the sheets, the hairlines and the hovered rows.
- **Second color:** everything that is amber otherwise. It is the strongest color on the cover that is
  clearly different from the main one (at least 45° away in hue). A cover with only one color gives
  both.
- **Black-and-white covers and songs without one** keep the neutral colors and amber.
- **Brightness is fixed.** Only the hue and the strength come from the cover, in OKLCH. Every color has
  the same lightness on every cover, so text and icons stay as readable as in the neutral palettes.
- **Red buttons that delete stay red.**
- **Fading:** new colors fade in over 0.7 s. While the next cover is being read, the last colors stay.
  With reduced motion, they change at once.

With **Accent only**, the second color is used as above, and the desk and the sheets stay neutral. With
**Off**, nothing follows the cover.

`theme::tinted` holds the lightness and strength of each color.

## Typography and density

Bundled OFL fonts loaded via `AppSpec::fonts` so Wrenn renders identically on Linux, macOS and
Windows:

- **Primary (UI, tables, headings):** **Bricolage Grotesque** (weights 400, 500, 600, 700).
- **Monospace (numbers & times):** **Spline Sans Mono** (weights 400, 500) — used for track `#`,
  track and queue durations, seek timestamps, and queue counts.

Starting scale and density (compact):

| Role | Font | Size | Weight | Notes |
|---|---|---|---|---|
| Search line | Bricolage Grotesque | 14 px | 400 | |
| Now-playing title | Bricolage Grotesque | 19 px | 700 | Tight tracking (`-0.02 em`), 1.2 line height. |
| View switcher | Bricolage Grotesque | 14 px, 13 px in small windows | 500 / 700 | 700 on the open view. |
| Body / table cells | Bricolage Grotesque | 13 px | 400 / 700 | 700 on the playing track title; 32 px row height. |
| Section & column headers | Bricolage Grotesque | 11 px | 600 | Uppercase, `+0.05 em` tracking, muted ink. |
| Secondary metadata | Bricolage Grotesque | 11.5–13 px | 400 | Artist subtitles, muted ink. |
| Numbers & durations | Spline Sans Mono | 11.5–12 px | 400 | Tabular alignment (`'tnum' 1`); right-aligned in time columns. |

## UI icons: sharp origami

Custom minimal SVGs embedded as static `rune::Icon::svg` constants on a `24×24` viewBox so every
icon matches the faceted paper wren and 3 px sheet corners:

- **Utility / chrome icons** (search, shuffle, repeat, volume, mute, folder, playlist, chevrons,
  disc): `1.75 px` stroke, `stroke-linecap="square"`, `stroke-linejoin="miter"`, crisp 90°/45°
  angles instead of rounded corners.
- **Transport glyphs** (play, pause, previous, next, queue play indicator): solid filled triangles
  and crisp sharp-cornered rectangles so playback controls read with clear visual weight.
- **No external icon dependency.** New icons added as Wrenn grows must follow the same `24×24`
  grid, `1.75 px` square/miter stroke, and solid-transport rule.

## Open

The core visual identity is settled. Motion, empty states (featuring the paper wren), and focus
rings will be refined in Rune as views are built.

## What Rune can draw for this layout

Checked with a headless probe at Rune `384de28`, in both themes and at 1× and 2×. Everything the
layout needs works:

| Need | Rune API | Result |
|---|---|---|
| Sheets placed freely, overlapping | `El::absolute(x, y)`; later children paint on top | Works |
| Soft paper shadows, several layers | `El::box_shadow(Shadow { x, y, blur, spread, .. })`, repeated | Works; `blur` is the CSS blur radius |
| Folded corner | `El::shape_with` drawing the sheet as a polygon with the corner cut, plus the fold triangle | Works, with clean anti-aliased edges |
| A shadow that follows the cut corner | `El::drop_shadow(x, y, blur, color)`, cast from the drawn shape | Works |
| A slightly turned sheet or print | `El::rotate(radians)`; layout keeps the upright box | Works, smooth edges |
| Cover placeholder gradients | `El::linear_gradient(angle, stops)` | Works |

**Dark mode needs its own elevation.** With dark paper on a dark desk, the same shadows almost
disappear, so the sheets only separate by fill color. The Graphite dark palette above addresses this
with a clear `#131313` → `#242424` step, heavier shadows, and a faint light edge on each sheet.
