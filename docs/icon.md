# App icon

Wrenn's icon is a white paper wren on an isometric grid: a hexagon body, a diamond tail held
upright, a triangle head and an orange beak. It has no background tile, the way many Breeze app
icons are drawn, and a soft shadow under it.

## Files

| Path | What it is |
|---|---|
| `assets/icons/wrenn.svg` | The source. Edit this file only; everything else is rendered from it. |
| `assets/icons/wrenn.ico` | The PNGs up to 256 px in one file, for `wrenn.exe` and its installer. |
| `assets/icons/png/wrenn-<size>.png` | Renders at 16, 22, 24, 32, 48, 64, 128, 256, 512 and 1024 px. |

The PNG sizes cover the freedesktop `hicolor` theme on Linux. `scripts/install-desktop` copies them
to `$XDG_DATA_HOME/icons/hicolor/<size>x<size>/apps/dev.wrenn.Wrenn.png` and the SVG to
`$XDG_DATA_HOME/icons/hicolor/scalable/apps/dev.wrenn.Wrenn.svg`, alongside
`packaging/linux/dev.wrenn.Wrenn.desktop`. At runtime, `crates/wrenn/src/main.rs` also embeds
`assets/icons/png/wrenn-256.png` via `rune::set_app_icon` (Wayland `xdg-toplevel-icon-v1` and X11
`_NET_WM_ICON`). On Windows, `crates/wrenn/build.rs` puts the `.ico` in `wrenn.exe`, and
`rune::set_app_icon_resource` gives it to the window. 1024 px is the source for a macOS `.icns` later.

## Rendering

After changing the SVG, run `scripts/icons` and commit the SVG, the PNGs and the `.ico` together. It
needs Python 3 and ImageMagick 7 built with librsvg (`magick -list format | grep RSVG`). The renders are
reproducible: re-running the script on an unchanged SVG changes no file.

The script packs the `.ico` itself, because ImageMagick stores the 256 px image uncompressed. Up to
128 px the images are bitmaps, as Rune asks for.

## Design

| Part | Color |
|---|---|
| Paper, light to dark | `#FFFFFF`, `#FAF8F3`, `#ECE7DE`, `#DAD4C8`, `#C4BDB0` |
| Beak | `#EE9A4D` |
| Eye | `#2E2A26` |

- Every facet is a triangle on the same 60° grid. Keep new shapes on that grid.
- Light comes from the upper right: upper facets are lightest, the underside and the back of the
  tail are darkest. On a light panel the darker facets and the shadow are what hold the outline.
- The small sizes are plain renders of the SVG, not hand-tuned drawings. If 16 or 22 px ever needs
  hand tuning, add a separate SVG for those sizes rather than changing the main one.

## Not done yet

- A macOS `.icns`, and a one-color symbolic icon for the system tray and media controls.
