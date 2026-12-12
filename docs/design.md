# Design

Wrenn's visual identity: what has been decided, why, and what is still open. Read it before
designing or styling any UI, and update it when a decision changes.

## Decided

| Decision | Choice | Why |
|---|---|---|
| Overall look | Wrenn's own look, not native Breeze. It follows the system light or dark setting. | One identity on Linux, macOS and Windows, while still respecting the user's theme choice. |
| App icon | The isometric white paper wren. See `docs/icon.md`. | |
| Main layout | **Paper sheets** (below). | It carries the origami icon into the whole UI, while keeping a familiar library-plus-player structure. |

## Layout: paper sheets

Every panel is a sheet of paper resting on a desk. At the default 1280×800 window:

```
┌───────────────────────────────────────────────────────────────────────┐
│ Desk: wren + "Wrenn"                                    search field  │
│ ┌Songs┐ Artists  Albums  Playlists                ┌─────────────────◸ │
│ ┌──────────────────────────────────────────────┐  │ Now playing     │ │
│ │ Library sheet                                │  │ big cover       │ │
│ │  track table, artist list, album grid or     │  │ title · artist  │ │
│ │  playlist, depending on the tab              │  │ seek, controls  │ │
│ │                                              │  └─────────────────┘ │
│ │                                              │  ┌─────────────────┐ │
│ │                                              │  │ Queue: up next  │ │
│ └──────────────────────────────────────────────┘  └─────────────────┘ │
└───────────────────────────────────────────────────────────────────────┘
```

- **Desk:** the window background. It holds the wordmark and the search field, and nothing else.
- **Library sheet:** the largest sheet, on the left. Folder-style tabs on its top edge switch
  between Songs, Artists, Albums and Playlists. The active tab is joined to the sheet.
- **Now-playing sheet:** top right, with the big cover, title, artist, seek bar and controls. Its
  top-right corner is folded.
- **Queue sheet:** under the now-playing sheet, showing what's up next. It is drawn as the top of a
  small stack of sheets.
- **No bottom bar.** The player lives in the now-playing sheet.

Rules for the paper look:

- **Restraint.** The metaphor lives in shape, layering and shadow. No paper textures, grain or
  torn edges.
- **One folded corner,** on the now-playing sheet. It marks what is playing.
- **Sheets have small corner radii (about 3 px) and soft shadows,** so they read as paper rather
  than cards.

## Open

- **Colors** in light and dark, and what "paper on a desk" looks like in dark mode.
- **Typography,** and fixed-width digits for times and durations.
- **Density:** row height and spacing. The spike used 32 px rows.
- **UI icon set.**
- **Narrow windows.** The minimum is 900×600, where the right-hand sheets don't fit beside the
  library sheet. They need to collapse, for example into a bottom strip or a slide-in panel.

## What Rune can draw for this layout

Checked with a headless probe at Rune `384de28`, in both themes and at 1× and 2×. Everything the
layout needs works:

| Need | Rune API | Result |
|---|---|---|
| Sheets placed freely, overlapping | `El::absolute(x, y)`; later children paint on top | Works |
| Soft paper shadows, several layers | `El::box_shadow(Shadow { x, y, blur, spread, .. })`, repeated | Works; `blur` is the CSS blur radius |
| Folder tabs joined to a sheet | `El::corners([tl, tr, br, bl])`, the active tab drawn after the sheet | Works |
| Folded corner | `El::shape_with` drawing the sheet as a polygon with the corner cut, plus the fold triangle | Works, with clean anti-aliased edges |
| A shadow that follows the cut corner | `El::drop_shadow(x, y, blur, color)`, cast from the drawn shape | Works |
| A slightly turned sheet under the queue | `El::rotate(radians)`; layout keeps the upright box | Works, smooth edges |
| Cover placeholder gradients | `El::linear_gradient(angle, stops)` | Works |

**Dark mode needs its own elevation.** With dark paper on a dark desk, the same shadows almost
disappear, so the sheets only separate by fill color. The color step must solve this, for example
with a larger paper-to-desk contrast, stronger shadows, or a thin light edge on each sheet.
