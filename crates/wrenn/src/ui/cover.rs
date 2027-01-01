//! Album cover component: loads real thumbnails via `ImageCache`, falling back to gradients.

use rune::{Color, El, Shadow, SurfaceFit, el, icon, row};
use wrenn_core::{AlbumId, CoverId, Track, TrackId};

use crate::demo;
use crate::icons;
use crate::state::State;
use crate::theme::Tokens;

/// Renders a cover image inside a `size × size` square with corner `radius`.
///
/// An image that isn't square keeps its own shape, centred, with nothing drawn around it. Without
/// an image (or when its file can't be read), the square shows a deterministic 135° linear gradient
/// derived from `album_id`, or a disc icon if the album isn't known either.
pub fn cover(
    s: &State,
    album_id: Option<AlbumId>,
    cover_id: Option<&CoverId>,
    size: f32,
    radius: f32,
    t: &Tokens,
) -> El {
    let base = el().size(size, size).radius(radius).clip_rounded(radius);

    // No gradient behind an image, not even while it loads: it would show as bars beside a wide or
    // tall one. `pixels_fit` rounds the image's own corners.
    match s.cover_image(cover_id, size) {
        Some(img) if img.error().is_none() => base.pixels_fit(img.pixels(), SurfaceFit::Fit),
        _ => match album_id {
            Some(aid) => {
                let (c0, c1) = demo::cover_gradient_colors(aid);
                base.linear_gradient(135.0_f32.to_radians(), [(0.0, c0), (1.0, c1)])
            }
            None => base
                .fill(t.tab)
                .center()
                .child(icon(&icons::DISC, (size * 0.34).clamp(16.0, 48.0)).color(t.muted)),
        },
    }
}

/// How the next three covers lie under the playing one, as they are on a 196-point cover: degrees
/// turned, and points moved right and down.
const PILE: [(f32, f32, f32); 3] = [(4.5, 8.0, 1.0), (-5.5, -9.0, 2.0), (9.0, 4.0, 3.0)];
const PILE_COVER: f32 = 196.0;
/// The part of the pile's box that the playing cover fills. The others stick out around it.
const PILE_MAIN: f32 = 0.9;

/// Puts the cover that `main` makes, for the size it is given, on a pile of the next songs' covers.
/// The deeper a cover lies, the darker it is. Without next songs, it is only the one cover.
pub fn pile(s: &State, size: f32, t: &Tokens, main: impl FnOnce(f32) -> El) -> El {
    let main_size = (size * PILE_MAIN).round();
    let inset = (size - main_size) / 2.0;
    let scale = main_size / PILE_COVER;
    let black = Color::srgb(0x000000);
    let mut pile = el().size(size, size);
    for (depth, track) in s
        .queue
        .upcoming_iter()
        .take(PILE.len())
        .enumerate()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let (turn, x, y) = PILE[depth];
        let cover_id = s.track(track).and_then(|tr| tr.cover.as_ref());
        let [w, h] = fitted(s, cover_id, main_size);
        let image = cover(s, s.album_for_track(track), cover_id, main_size, 2.0, t);
        pile = pile.child(
            el().key(format!("np-pile-{depth}"))
                .pin(
                    Some(inset + x * scale + (main_size - w) / 2.0),
                    Some(inset + y * scale + (main_size - h) / 2.0),
                    None,
                    None,
                )
                .size(w, h)
                .rotate(turn.to_radians())
                .radius(2.0)
                .box_shadow(pile_shadow(t))
                .child(image.pin(
                    Some((w - main_size) / 2.0),
                    Some((h - main_size) / 2.0),
                    None,
                    None,
                ))
                .child(
                    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(2.0)
                        .fill(black.alpha(0.13 * (depth + 1) as f32)),
                ),
        );
    }
    let current = s.current_track.and_then(|id| s.track(id));
    let [w, h] = fitted(s, current.and_then(|tr| tr.cover.as_ref()), main_size);
    pile.child(
        el().pin(
            Some(inset + (main_size - w) / 2.0),
            Some(inset + (main_size - h) / 2.0),
            None,
            None,
        )
        .size(w, h)
        .radius(2.0)
        .box_shadow(pile_shadow(t)),
    )
    .child(
        el().pin(Some(inset), Some(inset), None, None)
            .size(main_size, main_size)
            .child(main(main_size)),
    )
}

fn pile_shadow(t: &Tokens) -> Shadow {
    Shadow {
        x: 0.0,
        y: 2.0,
        blur: 8.0,
        spread: 0.0,
        color: Color::srgb(0x000000).alpha(if t.dark { 0.40 } else { 0.25 }),
        inset: false,
    }
}

/// The side of a song's print in a list, with its edge, and of the playing song's.
pub const PRINT: f32 = 28.0;
pub const PLAYING_PRINT: f32 = 38.0;
const PRINT_EDGE: f32 = 2.0;
const PRINT_RADIUS: f32 = 1.0;
/// How many degrees the prints are turned.
const PRINT_TURNS: [f32; 8] = [-4.0, 3.0, -2.0, 5.0, -3.0, 2.0, -5.0, 4.0];

/// A song's cover as a small printed photo with a pale edge, laid down a little crooked. The playing
/// song's is larger and straight. Without a song, such as for a missing one in a playlist, it is blank.
pub fn print(s: &State, track: Option<&Track>, playing: bool, t: &Tokens) -> El {
    let (size, turn) = if playing {
        (PLAYING_PRINT, 0.0)
    } else {
        (PRINT, print_turn(track.map_or(TrackId(0), |tr| tr.id)))
    };
    let image_size = size - 2.0 * PRINT_EDGE;
    let cover_id = track.and_then(|tr| tr.cover.as_ref());
    let album = track.and_then(|tr| s.album_for_track(tr.id));
    let [w, h] = fitted(s, cover_id, image_size);
    let image = cover(s, album, cover_id, image_size, 0.0, t);
    let photo = el()
        .size(w + 2.0 * PRINT_EDGE, h + 2.0 * PRINT_EDGE)
        .rotate(turn.to_radians())
        .radius(PRINT_RADIUS)
        // White would glare on dark sheets.
        .fill(Color::srgb(if t.dark { 0x97948C } else { 0xF4F2EC }))
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 4.0,
            spread: 0.0,
            color: Color::srgb(0x000000).alpha(if t.dark { 0.45 } else { 0.30 }),
            inset: false,
        })
        .child(
            // Shows until the image is read.
            el().pin(Some(PRINT_EDGE), Some(PRINT_EDGE), None, None)
                .size(w, h)
                .fill(t.tab),
        )
        .child(image.pin(
            Some(PRINT_EDGE + (w - image_size) / 2.0),
            Some(PRINT_EDGE + (h - image_size) / 2.0),
            None,
            None,
        ));
    el().size(size, size).center().child(photo)
}

/// A print for a row. The playing song's sticks out of its space, so every title starts at the same
/// place.
pub fn row_print(s: &State, track: Option<&Track>, playing: bool, t: &Tokens) -> El {
    row()
        .size(PRINT, PRINT)
        .center()
        .child(print(s, track, playing, t))
}

/// The space between a song's print and its title.
pub const PRINT_GAP: f32 = 10.0;

/// A song's print is always turned the same way, however the list is sorted.
fn print_turn(track: TrackId) -> f32 {
    // Mixes the ids up, because those of neighbours are often a fixed step apart.
    let mixed = (track.0 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    PRINT_TURNS[mixed as usize % PRINT_TURNS.len()]
}

/// The size of a cover inside a square of `size`. Covers that aren't square keep their shape.
fn fitted(s: &State, cover_id: Option<&CoverId>, size: f32) -> [f32; 2] {
    match s.cover_image(cover_id, size).and_then(|img| img.size()) {
        Some([w, h]) if w > 0 && h > 0 => {
            let longest = w.max(h) as f32;
            [w, h].map(|side| side as f32 / longest * size)
        }
        _ => [size, size],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_in_a_row_are_turned_differently() {
        for step in [1, 2, 8, 10, 12, 100, 800, 1000] {
            let turns: Vec<f32> = (1..=64).map(|i| print_turn(TrackId(i * step))).collect();
            let same = turns.windows(2).filter(|pair| pair[0] == pair[1]).count();
            assert!(
                same <= 16,
                "{same} of 63 neighbours match at a step of {step}"
            );
        }
    }
}
