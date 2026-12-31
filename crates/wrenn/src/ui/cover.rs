//! Album cover component: loads real thumbnails via `ImageCache`, falling back to gradients.

use rune::{El, SurfaceFit, el, icon};
use wrenn_core::{AlbumId, CoverId};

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
