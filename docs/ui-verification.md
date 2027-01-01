# Checking UI changes

Every UI change can be checked headless, without opening a window. Rune renders with its real
renderer and layout engine on a virtual clock, with no display server.

**Don't open Wrenn's window on the user's desktop to check a change.** The user tries it on the
real desktop.

## The tools

Debug builds always include Rune's headless flags. Release builds include them only with the
`tooling` feature (`cargo build --release -p wrenn --features tooling`). **Without that feature, a
release build ignores `--snap` and the other flags, opens a real window and uses the real library.**
Check the binary's date before running it, as an older one may have been built without it. Note that `--help`/`-h`
print Wrenn's terminal CLI help (see `docs/cli.md`), and passing `--json` before `--` (such as
`wrenn --list-scenes --json`) dispatches to the CLI and exits `2`—use `--list-scenes` without
`--json`. Rune's headless tooling flags are documented below.

| Task | Command |
|---|---|
| Render every scene to `tmp/snaps/` | `scripts/snaps` |
| Render some scenes, at another size | `scripts/snaps small small-songs -- --size 380x560` |
| List the scenes | `target/debug/wrenn --list-scenes` |
| Render one scene at a specific size | `target/debug/wrenn --snap tmp/x.png --scene <name> --size 900x600 --settle --scale 1` |
| Render one scene in light mode | `target/debug/wrenn --snap tmp/x.png --scene <name> --theme light --settle --scale 1` |
| Run against an isolated temp data dir | `target/debug/wrenn --data-dir /tmp/wrenn-test --snap tmp/x.png --settle` |
| Dump layout, styles and the accessibility tree | `target/debug/wrenn --tree tmp/tree.json --scene <name> --settle` |
| Replay an interaction script | `target/debug/wrenn --scene <name> --script crates/wrenn/scripts/<file>.json --snap tmp/after.png` |
| Film an animation | `... --size 900x600 --script <file> --frames 12 --every 2 --strip tmp/strip.png` |

After rendering, **look at the PNG**. Check both themes and responsive widths (900×600 narrow,
420×620 small, and 380×560 minimum) when a change affects layout.

Rune scenes do not encode a window size themselves; `--size WxH` sets the headless viewport size.
`scripts/snaps` automatically passes `--size 900x600` for `narrow` / `narrow-*` scenes and
`--size 420x620` for `small` / `small-*` scenes unless an explicit `--size` is passed after `--`.

## README screenshots

The README shows four scenes from `assets/screenshots/`: `library`, `light`, `cover-colors` and
`focus-fan`. When their look changes, render each again with
`target/debug/wrenn --snap assets/screenshots/<scene>.png --scene <scene> --size 1280x800 --settle --scale 2`.

## Scenes

A scene is a named starting state, defined in `SCENES` in `crates/wrenn/src/main.rs`. Each scene is
a function that sets up `State`: a view selected, the queue open, a menu showing, the light theme.

- Add a scene for every new screen or state that matters, in the same change that adds the state.
- Scene names are short and lowercase, such as `library`, `light`, `menu`, `empty`.
- Scenes are also the starting point for interaction scripts.

Current scenes in `SCENES`:

| Scene | State |
|---|---|
| `library` | Default Graphite dark theme, Songs tab, "Paper Boats" playing at 1:26 with Repeat All |
| `light` | Neutral light theme, same playing state as `library` |
| `cover-colors` | `library` playing a song with violet and purple read from its cover |
| `cover-colors-light` | `cover-colors` in the light theme |
| `cover-accent-only` | `cover-colors` with Adaptive colors set to Accent only |
| `cover-accent-only-light` | `cover-accent-only` in the light theme |
| `cover-one-color` | The same with a cover that only has one color, blue |
| `narrow-cover-colors` | `cover-colors` in a narrow window (`900×600`) |
| `small-cover-colors` | `cover-colors` in a small window (`420×620`) |
| `small-cover-colors-light` | `small-cover-colors` in the light theme |
| `focus` | The big view of the playing song, in the middle of a queue of eight |
| `focus-light` | `focus` in the light theme |
| `focus-quiet` | `focus` while idle: no buttons in the corner |
| `focus-dim` | `focus-quiet` with the controls set to dim |
| `focus-hide` | `focus-quiet` with the controls set to hide, and a larger cover |
| `focus-alone` | `focus` without the covers behind |
| `focus-options` | `focus` with the list of options open |
| `focus-options-light` | `focus-options` in the light theme |
| `focus-fan` | `focus` with the covers of the songs before and after spread out |
| `focus-fan-light` | `focus-fan` in the light theme |
| `narrow-focus` | `focus` in a narrow window (`900×600`) |
| `small-focus` | `focus` in a small window (`420×620`) |
| `small-focus-light` | `small-focus` in the light theme |
| `small-focus-hide` | `focus-hide` in a small window |
| `small-focus-options` | `focus-options` in a small window |
| `small-focus-fan` | `focus-fan` in a small window |
| `not-measured` | `library` before the song's loudness is known: the plain seek bar |
| `search` | Songs tab filtered by `"harbor"` |
| `artists` | Artists tab |
| `artist` | Artist drill-down ("The Lanterns") |
| `swipe` | The arrow of a swipe back, not far enough yet |
| `swipe-far` | The same arrow, far enough to go back |
| `swipe-forward-light` | The arrow of a swipe forward, far enough, in the light theme |
| `playlists` | Playlists tab with New playlist, Import playlist, and per-row actions (follows `--theme`) |
| `playlist` | Playlist drill-down ("Late Night Paper") showing header actions, reorderable entries, and dimmed missing entries (follows `--theme`) |
| `playlist-menu` | Songs tab with track context menu and "Add to playlist" submenu open (follows `--theme`) |
| `playlist-rename` | Playlists tab with inline rename `TextInput` open on "Late Night Paper" (follows `--theme`) |
| `playlist-delete-confirm` | Playlists tab with the delete confirmation popover open on "Late Night Paper" (follows `--theme`) |
| `menu` | Songs tab with track right-click context menu open |
| `empty` | Empty library state with paper wren and "Add music folder" button (follows `--theme`) |
| `empty-with-playlists` | Empty library with an imported playlist: normal paper-sheets shell, inline empty prompt inside Songs tab, and visible Playlists tab (follows `--theme`) |
| `empty-queue` | Library loaded with nothing playing and empty queue (verifies wrapped hint text) |
| `paused` | Same as `library`, paused (Play icon shown) |
| `folders` | Songs tab with the Music folders popover open (follows `--theme`) |
| `scanning` | Songs tab with scanning progress on the search line (`Scanning 1,234 / 5,000`, follows `--theme`) |
| `tucked` | Graphite dark wide window with the player and the queue tucked away |
| `tucked-light` | `tucked` in light mode |
| `player-corner` | `library` with the pointer on the folded corner that tucks the player away |
| `narrow` | Graphite dark narrow window (`900×600`), tucked 88 px right rail |
| `narrow-expanded` | Graphite dark narrow window (`900×600`), expanded 264 px right rail |
| `narrow-light` | Neutral light narrow window (`900×600`), tucked right rail |
| `narrow-expanded-light` | Neutral light narrow window (`900×600`), expanded right rail |
| `narrow-corner` | `narrow` with the pointer on the folded corner that expands the rail |
| `narrow-expanded-corner` | `narrow-expanded` with the pointer on the folded corner that tucks it away |
| `small` | Graphite dark small window (`420×620`), stacked sheets on the `Up next` tab |
| `small-songs` | Graphite dark small window (`420×620`), stacked sheets on the `Songs` tab |
| `small-artists` | Graphite dark small window (`420×620`), stacked sheets on the `Artists` tab |
| `small-light` | Neutral light small window (`420×620`), stacked sheets on the `Up next` tab |
| `small-songs-light` | Neutral light small window (`420×620`), stacked sheets on the `Songs` tab |
| `cover-menu` | Now-playing cover's context menu open (follows `--theme`) |
| `cover-set` | Set cover dialog with a square image (follows `--theme`) |
| `cover-crop` | Set cover dialog with a wide image, on Crop (follows `--theme`) |
| `cover-whole` | Set cover dialog with a wide image, on Show whole image (follows `--theme`) |
| `cover-remove` | Remove cover dialog (follows `--theme`) |
| `cover-drop` | An image dragged over the now-playing cover (follows `--theme`) |
| `cover-drop-row` | An image dragged over a song row (follows `--theme`) |
| `narrow-cover-crop` | `cover-crop` in a narrow window (`900×600`) (follows `--theme`) |
| `small-cover-crop` | `cover-crop` in a small window (`420×620`) (follows `--theme`) |
| `small-cover-crop-light` | `small-cover-crop` in the light theme |
| `cover-restore` | Restore previous cover dialog (follows `--theme`) |
| `cover-restore-none` | Restore dialog for a song that had no cover (follows `--theme`) |
| `cover-undo` | "Cover saved" toast with Undo (follows `--theme`) |
| `song-menu-restore` | Song context menu with "Restore previous cover…" (follows `--theme`) |
| `title-menu` | The now-playing title's context menu (follows `--theme`) |
| `queue-menu` | A queue row's context menu (follows `--theme`) |
| `song-rename` | "Rename song" dialog (follows `--theme`) |
| `song-rename-light` | `song-rename` in the light theme |
| `song-rename-refused` | `song-rename` with a name that can't be used (follows `--theme`) |
| `small-song-rename` | `song-rename` in a small window (`420×620`) (follows `--theme`) |
| `song-rename-undo` | "Renamed to…" toast with Undo and a name too long for it (follows `--theme`) |
| `small-song-rename-undo` | `song-rename-undo` in a small window (`420×620`) (follows `--theme`) |
| `settings` | Settings, on Appearance (follows `--theme`) |
| `settings-light` | `settings` in the light theme |
| `settings-playback` | Settings, on Playback (follows `--theme`) |
| `settings-big-view` | Settings with the Big view section open |
| `settings-covers` | Settings, on Covers, with a custom number of days (follows `--theme`) |
| `settings-saved` | The list of saved covers, one of a song that is gone (follows `--theme`) |
| `settings-delete-all` | Saved covers with the Delete all confirmation open (follows `--theme`) |
| `settings-about` | Settings, on About (follows `--theme`) |
| `settings-empty-library` | Settings without any songs (follows `--theme`) |
| `narrow-settings-covers` | `settings-covers` in a narrow window (`900×600`) (follows `--theme`) |
| `narrow-settings-saved` | `settings-saved` in a narrow window (`900×600`) (follows `--theme`) |
| `narrow-settings-player` | `settings` in a narrow window with the player open (follows `--theme`) |
| `narrow-settings-covers-player` | `settings-covers` in a narrow window with the player open (follows `--theme`); add `--size 680x520` for the section list with only icons |
| `small-settings` | The section list as a page, in a small window (`420×620`) (follows `--theme`) |
| `small-settings-playback` | Settings, on Playback, in a small window in the light theme |
| `small-settings-big-view` | `settings-big-view` in a small window |
| `small-settings-covers` | `settings-covers` in a small window (follows `--theme`) |
| `small-settings-covers-light` | Settings, on Covers, in a small window in the light theme |
| `small-settings-saved` | `settings-saved` in a small window (follows `--theme`) |
| `small-settings-about` | `settings-about` in a small window (follows `--theme`) |
| `small-cover-undo` | `cover-undo` in a small window (follows `--theme`) |

Named scenes always reset `State` to isolated demo/empty data and never touch the real XDG data
directory or start real audio. Headless runs without `--data-dir` likewise stay on demo data; pass
`--data-dir <dir>` to test real SQLite library loading and scanning in an isolated temp directory
(headless runs with `--data-dir` use `MpvConfig { audio_output: Some("null") }`).

## Interaction scripts

Scripts in `crates/wrenn/scripts/*.json` replay clicks, drags, keys and typing against element
keys, on the virtual clock, so they don't break when the layout moves and they give the same
result on every run. Rune's script format is documented in its `crates/rune/README.md` under
"Headless input scripts" (find it with `scripts/rune-src`). The pitfalls are in `docs/rune.md`.

Current scripts:

- `crates/wrenn/scripts/search-and-play.json`: focuses search with `/`, types `"harbor"`, selects a
  matching track, and presses `Enter` to play it.
- `crates/wrenn/scripts/queue-reorder.json`: drags a queue row in the Queue sheet to reorder it.
- `crates/wrenn/scripts/switch-view.json`: opens Playlists and then pauses, in `library`. Film it with
  `--frames 110 --every 5 --strip` to see the switcher's wave and figure and the play button fold.
- `crates/wrenn/scripts/big-view.json`: for `library`. Opens the big view, spreads the covers,
  plays one of them and closes it.
- `crates/wrenn/scripts/narrow-rail-toggle.json`: triggers `Ctrl+E` (`cmd: true, name: "e"`) in the
  `narrow` scene (or `library` and `tucked`) to verify the rail width animation with `--frames 12 --every 2 --strip`.

Give every element that a script, a test or a `--tree` query needs a stable `.key()`.

## Tests

Interaction tests that must keep passing go in `cargo test` using Rune's headless `Runtime`:
create it with the view and a state, call `frame`, then drive it with `find`, `pointer_down`,
`pointer_up`, key and text input, and assert on `state` and on element positions. The test in
`crates/wrenn/src/main.rs` shows the shape. These tests run in CI.

## When headless isn't enough

Headless runs can't show:

- a real drag and drop from the file manager
- real GPU or Wayland presentation timing
- IME input
- how the window behaves under KDE (decorations, fractional scaling, tiling)

Say in your report which of these a change touches, so the user can check them on the real desktop.
