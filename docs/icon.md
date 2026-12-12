# App icon

Wrenn's icon is a white paper wren on an isometric grid: a hexagon body, a diamond tail held
upright, a triangle head and an orange beak. It has no background tile, the way many Breeze app
icons are drawn, and a soft shadow under it.

## Files

| Path | What it is |
|---|---|
| `assets/icons/wrenn.svg` | The source. Edit this file only; everything else is rendered from it. |
| `assets/icons/png/wrenn-<size>.png` | Renders at 16, 22, 24, 32, 48, 64, 128, 256, 512 and 1024 px. |

The PNG sizes cover the freedesktop `hicolor` theme on Linux. A packaging step copies them to
`share/icons/hicolor/<size>x<size>/apps/` and the SVG to `share/icons/hicolor/scalable/apps/`,
renamed to the app ID once Wrenn has one. 1024 px is the source for a macOS `.icns` later.

## Rendering

After changing the SVG, run `scripts/icons` and commit the SVG and the PNGs together. It needs
ImageMagick 7 built with librsvg (`magick -list format | grep RSVG`). The renders are
reproducible: re-running the script on an unchanged SVG changes no file.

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

- A Windows `.ico`. ImageMagick stores the 256 px entry uncompressed (about 300 KB), so it was left
  out until Windows support starts.
- A macOS `.icns`, and a one-color symbolic icon for the system tray and media controls.
- Setting the icon on the window, and a `.desktop` file that points to it.
