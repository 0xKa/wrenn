//! The main and second color of a cover, for tinting the window with them.
//!
//! Only hue and chroma are kept, in OKLCH. How light a color is drawn is up to the UI, so text stays
//! readable on every cover.

use std::f32::consts::TAU;
use std::path::Path;

use image::RgbImage;

/// Covers are shrunk to this many pixels a side before their colors are counted.
const SAMPLE_SIDE: u32 = 64;
const HUE_BINS: usize = 36;
/// How far around a hue other hues still count as the same color, in radians (25°).
const SAME_COLOR: f32 = 0.436;
/// How far a second color has to be from the main one, in radians (45°).
const OTHER_COLOR: f32 = 0.785;
/// The part of a cover that has to have color at all. Less, and it counts as black and white.
const MIN_COLORED: f32 = 0.06;
/// The part of a cover its second color has to fill, and its weight next to the main color's.
const MIN_SECOND_AREA: f32 = 0.012;
const MIN_SECOND_WEIGHT: f32 = 0.06;

/// A color without its lightness: OKLCH hue in radians, and chroma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HueChroma {
    pub hue: f32,
    pub chroma: f32,
}

/// The colors that stand out most on a cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverColors {
    pub main: HueChroma,
    /// `None` if the cover has only one clear color.
    pub second: Option<HueChroma>,
}

/// Reads the colors of the cover image at `path`. `None` if it is black and white, or can't be read.
pub fn cover_colors(path: &Path) -> Option<CoverColors> {
    let image = image::open(path).ok()?;
    colors_of(&image.thumbnail(SAMPLE_SIDE, SAMPLE_SIDE).to_rgb8())
}

struct Sample {
    hue: f32,
    chroma: f32,
    /// How much of a color this is, `0.0..=1.0`. Greys, near-black and near-white are none.
    colored: f32,
    weight: f32,
}

fn colors_of(image: &RgbImage) -> Option<CoverColors> {
    let total = image.pixels().len() as f32;
    let samples: Vec<Sample> = image
        .pixels()
        .filter_map(|px| {
            let [lightness, a, b] = oklab(px.0);
            if !(0.12..=0.97).contains(&lightness) {
                return None;
            }
            let chroma = a.hypot(b);
            let colored = smoothstep((chroma - 0.02) / 0.05);
            (colored > 0.0).then(|| Sample {
                hue: b.atan2(a).rem_euclid(TAU),
                chroma,
                colored,
                // A small bright part stands out as much as a larger dull one.
                weight: colored * (0.3 + 4.0 * chroma),
            })
        })
        .collect();

    let colored: f32 = samples.iter().map(|s| s.colored).sum();
    if total == 0.0 || colored / total < MIN_COLORED {
        return None;
    }

    let main = strongest(&samples, |_| true)?;
    let second = strongest(&samples, |hue| {
        hue_distance(hue, main.color.hue) >= OTHER_COLOR
    })
    .filter(|second| {
        second.area / total >= MIN_SECOND_AREA && second.weight >= main.weight * MIN_SECOND_WEIGHT
    });
    Some(CoverColors {
        main: main.color,
        second: second.map(|second| second.color),
    })
}

struct Found {
    color: HueChroma,
    weight: f32,
    area: f32,
}

/// The hue with the most weight around it, of those `allowed`, and the average of the color there.
fn strongest(samples: &[Sample], allowed: impl Fn(f32) -> bool) -> Option<Found> {
    let samples = || samples.iter().filter(|s| allowed(s.hue));
    let mut bins = [0.0_f32; HUE_BINS];
    for s in samples() {
        let bin = (s.hue / TAU * HUE_BINS as f32) as usize;
        bins[bin.min(HUE_BINS - 1)] += s.weight;
    }
    let smoothed = |i: usize| -> f32 {
        [(0, 3.0), (1, 2.0), (2, 1.0)]
            .into_iter()
            .map(|(d, k): (usize, f32)| {
                let both = bins[(i + d) % HUE_BINS] + bins[(i + HUE_BINS - d) % HUE_BINS];
                k * if d == 0 { both / 2.0 } else { both }
            })
            .sum()
    };
    let peak = (0..HUE_BINS).max_by(|&a, &b| smoothed(a).total_cmp(&smoothed(b)))?;
    let center = (peak as f32 + 0.5) / HUE_BINS as f32 * TAU;

    let (mut x, mut y, mut chroma, mut weight, mut area) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for s in samples().filter(|s| hue_distance(s.hue, center) <= SAME_COLOR) {
        x += s.weight * s.hue.cos();
        y += s.weight * s.hue.sin();
        chroma += s.weight * s.chroma;
        weight += s.weight;
        area += s.colored;
    }
    (weight > 0.0).then(|| Found {
        color: HueChroma {
            hue: f32::atan2(y, x).rem_euclid(TAU),
            chroma: chroma / weight,
        },
        weight,
        area,
    })
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    const RED: Rgb<u8> = Rgb([190, 50, 40]);
    const TEAL: Rgb<u8> = Rgb([40, 130, 130]);
    const BLACK: Rgb<u8> = Rgb([8, 8, 8]);
    const GREY: Rgb<u8> = Rgb([128, 128, 128]);

    /// A cover with `rest` everywhere except for `(rows, color)` stripes from the top.
    fn cover(rest: Rgb<u8>, stripes: &[(u32, Rgb<u8>)]) -> RgbImage {
        let mut image = RgbImage::from_pixel(64, 64, rest);
        let mut y = 0;
        for &(rows, color) in stripes {
            for y in y..y + rows {
                for x in 0..64 {
                    image.put_pixel(x, y, color);
                }
            }
            y += rows;
        }
        image
    }

    fn hue_of(color: Rgb<u8>) -> f32 {
        let [_, a, b] = oklab(color.0);
        b.atan2(a).rem_euclid(TAU)
    }

    #[test]
    fn finds_the_main_and_the_second_color() {
        let colors = colors_of(&cover(TEAL, &[(14, RED)])).unwrap();
        assert!(hue_distance(colors.main.hue, hue_of(TEAL)) < 0.05);
        let second = colors.second.expect("red covers a fifth of it");
        assert!(hue_distance(second.hue, hue_of(RED)) < 0.05);
        assert!(second.chroma > colors.main.chroma);
    }

    #[test]
    fn one_clear_color_has_no_second() {
        for rest in [BLACK, GREY, RED] {
            let colors = colors_of(&cover(rest, &[(20, RED)])).unwrap();
            assert!(hue_distance(colors.main.hue, hue_of(RED)) < 0.05);
            assert_eq!(colors.second, None);
        }
    }

    #[test]
    fn a_neighboring_hue_is_the_same_color() {
        let orange = Rgb([200, 90, 30]);
        let colors = colors_of(&cover(RED, &[(20, orange)])).unwrap();
        assert_eq!(colors.second, None);
    }

    #[test]
    fn black_and_white_covers_have_no_color() {
        let white = Rgb([250, 250, 250]);
        assert_eq!(colors_of(&cover(BLACK, &[(20, GREY), (20, white)])), None);
        // JPEG leaves a slight tint in greys, and one small sticker doesn't make a cover red.
        let almost_grey = Rgb([126, 128, 131]);
        assert_eq!(colors_of(&cover(almost_grey, &[(2, RED)])), None);
        assert_eq!(colors_of(&RgbImage::new(0, 0)), None);
    }

    #[test]
    fn a_hue_around_zero_is_not_split() {
        // These two are on both sides of hue 0.
        let (pink, rose) = (Rgb([200, 60, 110]), Rgb([200, 60, 85]));
        let colors = colors_of(&cover(pink, &[(32, rose)])).unwrap();
        assert!(hue_distance(colors.main.hue, 0.0) < 0.35);
        assert_eq!(colors.second, None);
    }

    #[test]
    fn a_file_that_is_no_image_has_no_color() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover.jpg");
        assert_eq!(cover_colors(&path), None);
        std::fs::write(&path, b"not a jpeg").unwrap();
        assert_eq!(cover_colors(&path), None);
        cover(TEAL, &[(14, RED)]).save(&path).unwrap();
        assert!(cover_colors(&path).unwrap().second.is_some());
    }
}
