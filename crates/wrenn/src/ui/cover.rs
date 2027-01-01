//! Album cover component: loads real thumbnails via `ImageCache`, falling back to gradients.

use rune::{Color, El, Image, Pixels, Shadow, SurfaceFit, el, icon, row};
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
    let image = s.cover_image(cover_id, size);
    let image = image.filter(|img| img.error().is_none());
    cover_of(
        image.as_ref().map(|img| img.pixels()),
        album_id,
        size,
        radius,
        t,
    )
}

fn cover_of(
    image: Option<&Pixels>,
    album_id: Option<AlbumId>,
    size: f32,
    radius: f32,
    t: &Tokens,
) -> El {
    let base = el().size(size, size).radius(radius).clip_rounded(radius);

    // No gradient behind an image, not even while it loads: it would show as bars beside a wide or
    // tall one. `pixels_fit` rounds the image's own corners.
    match (image, album_id) {
        (Some(image), _) => base.pixels_fit(image, SurfaceFit::Fit),
        (None, Some(album)) => {
            let (c0, c1) = demo::cover_gradient_colors(album);
            base.linear_gradient(135.0_f32.to_radians(), [(0.0, c0), (1.0, c1)])
        }
        (None, None) => base
            .fill(t.tab)
            .center()
            .child(icon(&icons::DISC, (size * 0.34).clamp(16.0, 48.0)).color(t.muted)),
    }
}

/// How a cover lies on the desk or on a pile.
#[derive(Clone, Copy)]
pub struct Lying {
    /// The side of the square it fits in.
    pub size: f32,
    /// Degrees.
    pub turn: f32,
    /// How much darker it is.
    pub shade: f32,
    /// How far it is lifted off the sheet onto the desk of the big view.
    pub lift: f32,
}

/// A song's cover with a shadow, in the middle of a square of its size.
pub fn lying_cover(s: &State, track: Option<TrackId>, at: Lying, t: &Tokens) -> El {
    let Lying { size, .. } = at;
    let cover_id = track
        .and_then(|id| s.track(id))
        .and_then(|tr| tr.cover.as_ref());
    // While its size changes all the time, it must not be decoded for each of them.
    let decoded = if s.focus.is_visible() {
        LARGEST_THUMBNAIL
    } else {
        size
    };
    let thumbnail = s
        .cover_image(cover_id, decoded)
        .filter(|img| img.error().is_none());
    let picture = cover_id.and_then(|id| s.focus.picture(id));
    // Once the picture shows, nothing shows the thumbnail, so it's dropped whenever the window rests
    // and its size isn't known again until it has loaded.
    let [w, h] = match picture {
        Some(picture) => fit(Some(picture.size().into()), size),
        None => fit(thumbnail.as_ref().and_then(Image::size), size),
    };
    let image = picture.or_else(|| thumbnail.as_ref().map(|img| img.pixels()));
    let album = track.and_then(|id| s.album_for_track(id));
    let photo = el()
        .size(w, h)
        .radius(2.0)
        .box_shadow(Shadow {
            x: 0.0,
            y: 2.0 + 8.0 * at.lift,
            blur: 8.0 + 22.0 * at.lift,
            spread: 0.0,
            color: Color::srgb(0x000000).alpha(if t.dark { 0.40 } else { 0.25 }),
            inset: false,
        })
        .child(cover_of(image, album, size, 2.0, t).pin(
            Some((w - size) / 2.0),
            Some((h - size) / 2.0),
            None,
            None,
        ))
        .children((at.shade > 0.0).then(|| {
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(2.0)
                .fill(Color::srgb(0x000000).alpha(at.shade))
        }));
    el().size(size, size)
        .rotate(at.turn.to_radians())
        .center()
        .child(photo)
}

/// The side of the largest copies of covers that Wrenn keeps, in pixels.
const LARGEST_THUMBNAIL: f32 = 256.0;

/// How the next three covers lie under the playing one, as they are on a 196-point cover: degrees
/// turned, and points moved right and down.
const PILE: [(f32, f32, f32); 3] = [(4.5, 8.0, 1.0), (-5.5, -9.0, 2.0), (9.0, 4.0, 3.0)];
const PILE_COVER: f32 = 196.0;
/// The part of the pile's box that the playing cover fills. The others stick out around it.
pub const PILE_MAIN: f32 = 0.9;

/// Where the cover `depth` songs after the playing one lies on a pile whose playing cover is `main`
/// large: how it lies, and how far it is moved right and down.
pub fn on_pile(depth: usize, main: f32) -> Option<(Lying, [f32; 2])> {
    let &(turn, x, y) = PILE.get(depth.checked_sub(1)?)?;
    let scale = main / PILE_COVER;
    let lying = Lying {
        size: main,
        turn,
        shade: 0.13 * depth as f32,
        lift: 0.0,
    };
    Some((lying, [x * scale, y * scale]))
}

/// Puts the cover that `main` makes, for the size it is given, on a pile of the next songs' covers.
/// The deeper a cover lies, the darker it is. Without next songs, it is only the one cover.
pub fn pile(s: &State, size: f32, t: &Tokens, main: impl FnOnce(f32) -> El) -> El {
    let main_size = (size * PILE_MAIN).round();
    let inset = (size - main_size) / 2.0;
    let next: Vec<TrackId> = s.queue.upcoming_iter().take(PILE.len()).collect();
    let below = (1..=next.len()).rev().filter_map(|depth| {
        let (lying, [x, y]) = on_pile(depth, main_size)?;
        let cover = lying_cover(s, Some(next[depth - 1]), lying, t);
        Some(cover.key(format!("np-pile-{depth}")).pin(
            Some(inset + x),
            Some(inset + y),
            None,
            None,
        ))
    });
    let current = s.current_track.and_then(|id| s.track(id));
    let [w, h] = fitted(s, current.and_then(|tr| tr.cover.as_ref()), main_size);
    el().size(size, size)
        .children(below)
        .child(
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
const QUEUE_PRINT: f32 = 31.0;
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
    turned_print(s, track, size, turn, t)
}

/// A song's print in the queue.
pub fn queue_print(s: &State, track: Option<&Track>, t: &Tokens) -> El {
    let turn = print_turn(track.map_or(TrackId(0), |tr| tr.id));
    turned_print(s, track, QUEUE_PRINT, turn, t)
}

fn turned_print(s: &State, track: Option<&Track>, size: f32, turn: f32, t: &Tokens) -> El {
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
    let image = s.cover_image(cover_id, size);
    fit(image.as_ref().and_then(Image::size), size)
}

fn fit(image: Option<[u32; 2]>, size: f32) -> [f32; 2] {
    match image {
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
