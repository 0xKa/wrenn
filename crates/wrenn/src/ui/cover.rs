//! Album cover component: loads real thumbnails via `ImageCache`, falling back to gradients.

use rune::{El, el, icon};
use wrenn_core::{AlbumId, CoverId};

use crate::demo;
use crate::icons;
use crate::state::State;
use crate::theme::Tokens;

/// Renders a square cover image at `size × size` with corner `radius`.
///
/// Uses the decoded thumbnail from `State::cover_image` when `covers_dir` and `cover_id` are
/// present, and falls back to a deterministic 135° linear gradient derived from `album_id`.
pub fn cover(
    s: &State,
    album_id: Option<AlbumId>,
    cover_id: Option<&CoverId>,
    size: f32,
    radius: f32,
    t: &Tokens,
) -> El {
    let base = el().size(size, size).radius(radius).clip_rounded(radius);

    let Some(aid) = album_id else {
        return base
            .fill(t.tab)
            .center()
            .child(icon(&icons::DISC, (size * 0.34).clamp(16.0, 48.0)).color(t.muted));
    };

    let (c0, c1) = demo::cover_gradient_colors(aid);
    let graded = base.linear_gradient(135.0_f32.to_radians(), [(0.0, c0), (1.0, c1)]);

    match s.cover_image(cover_id, size) {
        Some(img) => graded.pixels(img.pixels()),
        None => graded,
    }
}
