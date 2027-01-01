//! The folded-paper shapes Wrenn draws: the view switcher's figures, the paper plane, the pleats of
//! the seek bar and the strip under the playing song.
//!
//! Each figure is a list of facets, and unfolds by moving the corners of one list to those of another.

use rune::shape::{Gradient, Shape};
use rune::{Color, El, col, el};

use crate::motion::Place;
use crate::state::Tab;
use crate::theme::{self, Tokens};
use crate::up_next::{ROW, UpNext};

type Point = [f32; 2];
type Facet = [Point; 4];

/// The box the figures are drawn in.
const FIGURE_BOX: f32 = 32.0;

const fn tri(a: Point, b: Point, c: Point) -> Facet {
    [a, b, c, c]
}

const fn none(p: Point) -> Facet {
    [p, p, p, p]
}

/// A flat square sheet, which the figures are folded from.
const SQUARE: [Facet; 8] = [
    tri([7.0, 8.0], [16.0, 8.0], [16.0, 17.0]),
    tri([16.0, 8.0], [25.0, 8.0], [16.0, 17.0]),
    tri([25.0, 8.0], [25.0, 17.0], [16.0, 17.0]),
    tri([25.0, 17.0], [25.0, 26.0], [16.0, 17.0]),
    tri([25.0, 26.0], [16.0, 26.0], [16.0, 17.0]),
    tri([16.0, 26.0], [7.0, 26.0], [16.0, 17.0]),
    tri([7.0, 26.0], [7.0, 17.0], [16.0, 17.0]),
    tri([7.0, 17.0], [7.0, 8.0], [16.0, 17.0]),
];

struct Figure {
    facets: [Facet; 8],
    /// Which shade each facet has: 0 is the accent, the others are [`Shades`].
    shades: [usize; 8],
}

/// A music note.
const NOTE: Figure = Figure {
    facets: [
        tri([5.0, 25.0], [9.0, 19.0], [11.0, 24.0]),
        tri([9.0, 19.0], [17.0, 19.0], [11.0, 24.0]),
        tri([17.0, 19.0], [16.0, 26.0], [11.0, 24.0]),
        tri([16.0, 26.0], [9.0, 29.5], [11.0, 24.0]),
        tri([9.0, 29.5], [5.0, 25.0], [11.0, 24.0]),
        [[13.6, 3.0], [17.0, 3.0], [17.0, 21.0], [13.6, 21.0]],
        tri([17.0, 3.0], [27.0, 11.0], [17.0, 12.0]),
        tri([27.0, 11.0], [24.0, 19.0], [17.0, 12.0]),
    ],
    shades: [2, 1, 3, 2, 4, 1, 3, 0],
};

/// A person, from head to shoulders.
const PERSON: Figure = Figure {
    facets: [
        [[16.0, 1.0], [21.5, 4.0], [22.5, 9.0], [16.0, 9.0]],
        [[22.5, 9.0], [20.5, 14.0], [16.0, 17.0], [16.0, 9.0]],
        [[16.0, 17.0], [11.5, 14.0], [9.5, 9.0], [16.0, 9.0]],
        [[9.5, 9.0], [10.5, 4.0], [16.0, 1.0], [16.0, 9.0]],
        [[9.0, 18.5], [12.0, 18.5], [16.0, 24.5], [4.0, 30.0]],
        tri([12.0, 18.5], [20.0, 18.5], [16.0, 24.5]),
        [[20.0, 18.5], [23.0, 18.5], [28.0, 30.0], [16.0, 24.5]],
        tri([4.0, 30.0], [16.0, 24.5], [28.0, 30.0]),
    ],
    shades: [3, 1, 4, 2, 2, 0, 1, 2],
};

/// A stack of sheets.
const STACK: Figure = Figure {
    facets: [
        tri([16.0, 3.0], [4.0, 9.0], [16.0, 15.0]),
        tri([16.0, 3.0], [28.0, 9.0], [16.0, 15.0]),
        [[4.0, 12.0], [16.0, 18.0], [16.0, 21.0], [4.0, 15.0]],
        [[28.0, 12.0], [16.0, 18.0], [16.0, 21.0], [28.0, 15.0]],
        [[4.0, 17.5], [16.0, 23.5], [16.0, 26.5], [4.0, 20.5]],
        [[28.0, 17.5], [16.0, 23.5], [16.0, 26.5], [28.0, 20.5]],
        [[4.0, 23.0], [16.0, 29.0], [16.0, 32.0], [4.0, 26.0]],
        [[28.0, 23.0], [16.0, 29.0], [16.0, 32.0], [28.0, 26.0]],
    ],
    shades: [1, 3, 2, 1, 4, 0, 2, 1],
};

/// A play arrow.
const ARROW: Figure = Figure {
    facets: [
        tri([6.0, 4.0], [17.0, 10.0], [13.0, 16.0]),
        tri([17.0, 10.0], [28.0, 16.0], [13.0, 16.0]),
        tri([28.0, 16.0], [17.0, 22.0], [13.0, 16.0]),
        tri([17.0, 22.0], [6.0, 28.0], [13.0, 16.0]),
        tri([6.0, 28.0], [6.0, 16.0], [13.0, 16.0]),
        tri([6.0, 16.0], [6.0, 4.0], [13.0, 16.0]),
        none([13.0, 16.0]),
        none([13.0, 16.0]),
    ],
    // The fold below the tip is the accent.
    shades: [1, 3, 0, 4, 2, 1, 1, 1],
};

fn figure_of(place: Place) -> &'static Figure {
    match place {
        Place::Queue => &ARROW,
        Place::View(Tab::Songs) => &NOTE,
        Place::View(Tab::Artists) => &PERSON,
        Place::View(Tab::Playlists) => &STACK,
    }
}

/// Four shades of paper: of a figure that is open, and of the others.
fn figure_shades(dark: bool, open: bool) -> [Color; 4] {
    match (dark, open) {
        (true, true) => [0xFAF8F3, 0xDAD4C8, 0xFFFFFF, 0xB9B2A5],
        (false, true) => [0x3A3A39, 0x242424, 0x4C4C4A, 0x131313],
        (true, false) => [0x666664, 0x50504E, 0x767674, 0x444442],
        (false, false) => [0xA3A39F, 0x8C8C88, 0xB4B4B0, 0x7A7A76],
    }
    .map(Color::srgb)
}

/// The figure of a view, `size` points large. An open one has colors, has unfolded from a flat square
/// by `unfold`, and hops and tilts with `bounce`, `-1.0..=1.0`.
pub fn figure(place: Place, size: f32, open: bool, unfold: f32, bounce: f32, t: &Tokens) -> El {
    let figure = figure_of(place);
    let shades = figure_shades(t.dark, open);
    let accent = t.accent;
    let colors: [Color; 8] = std::array::from_fn(|i| match figure.shades[i] {
        _ if !open => shades[i % 4],
        0 => accent,
        shade => shades[shade - 1],
    });
    el().size(size, size).shape_with(move |[w, h], _| {
        let scale = w / FIGURE_BOX;
        let (sin, cos) = (5.0 * bounce).to_radians().sin_cos();
        facets(&SQUARE, &figure.facets, unfold, &colors, |[x, y]| {
            let (x, y) = (x * scale - w / 2.0, y * scale - h / 2.0);
            [
                x * cos - y * sin + w / 2.0,
                x * sin + y * cos + h / 2.0 - 3.5 * bounce,
            ]
        })
    })
}

/// The box the paper plane is drawn in.
const PLANE_BOX: f32 = 44.0;

const PLANE: [Facet; 5] = [
    [[4.0, 3.0], [43.0, 22.0], [43.0, 22.0], [8.0, 12.0]],
    [[8.0, 12.0], [43.0, 22.0], [43.0, 22.0], [12.0, 20.0]],
    [[12.0, 20.0], [43.0, 22.0], [43.0, 22.0], [12.0, 24.0]],
    [[12.0, 24.0], [43.0, 22.0], [43.0, 22.0], [8.0, 32.0]],
    [[8.0, 32.0], [43.0, 22.0], [43.0, 22.0], [4.0, 41.0]],
];

const PAUSE_BARS: [Facet; 5] = [
    [[9.0, 6.0], [18.0, 6.0], [18.0, 18.0], [9.0, 23.0]],
    [[9.0, 23.0], [18.0, 18.0], [18.0, 38.0], [9.0, 38.0]],
    none([22.0, 22.0]),
    [[26.0, 23.0], [35.0, 18.0], [35.0, 38.0], [26.0, 38.0]],
    [[26.0, 6.0], [35.0, 6.0], [35.0, 18.0], [26.0, 23.0]],
];

/// The paper plane, which `fold` turns into two pause bars, in the middle of the element.
pub fn plane(element: El, size: f32, fold: f32, t: &Tokens) -> El {
    let colors = [
        t.accent_lit,
        t.accent,
        t.accent_deep,
        t.accent_shade,
        t.accent,
    ];
    element.shape_with(move |[w, h], _| {
        let origin = [(w - size) / 2.0, (h - size) / 2.0];
        let scale = size / PLANE_BOX;
        facets(&PLANE, &PAUSE_BARS, fold, &colors, |[x, y]| {
            [origin[0] + x * scale, origin[1] + y * scale]
        })
    })
}

/// Draws facets that are `t` of the way `from` one fold `to` another, each corner where `place` puts
/// it.
///
/// They are one list of triangles, because separate polygons would show a hairline between them.
fn facets(
    from: &[Facet],
    to: &[Facet],
    t: f32,
    colors: &[Color],
    place: impl Fn(Point) -> Point,
) -> Shape {
    let mut points = Vec::with_capacity(from.len() * 6);
    let mut fills = Vec::with_capacity(from.len() * 2);
    for ((from, to), &color) in from.iter().zip(to).zip(colors) {
        let [a, b, c, d]: Facet = std::array::from_fn(|i| {
            let between = |axis: usize| from[i][axis] + (to[i][axis] - from[i][axis]) * t;
            place([between(0), between(1)])
        });
        for triangle in [[a, b, c], [a, c, d]] {
            if area(triangle) > 0.01 {
                points.extend(triangle);
                fills.push(color);
            }
        }
    }
    Shape::new().triangles(points, fills)
}

fn area([a, b, c]: [Point; 3]) -> f32 {
    ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
}

const PLEAT_PITCH: f32 = 4.0;
const PLEAT_GAP: f32 = 0.4;
/// How much higher one end of a pleat is than the other.
const PLEAT_SLANT: f32 = 2.5;

/// The song's loudness as a folded strip of paper, in the accent up to `position`. `rise` is how far
/// the pleats stand up.
pub fn pleats(
    element: El,
    loudness: std::rc::Rc<[u8]>,
    position: f32,
    rise: f32,
    t: &Tokens,
) -> El {
    let played = [t.accent_shade, t.accent];
    let rest = t.pleat;
    element.shape_with(move |[w, h], _| {
        let count = ((w + PLEAT_GAP) / PLEAT_PITCH).floor().max(1.0) as usize;
        // Spread what is left over, so the last pleat ends at the edge.
        let pitch = (w + PLEAT_GAP) / count as f32;
        let now = position * w;
        let middle = h / 2.0;
        let full = middle - PLEAT_SLANT / 2.0;
        let mut shape = Shape::with_capacity(count + 1);
        for i in 0..count {
            let half = (full * pleat_height(&loudness, i, count) * rise).max(1.5);
            let slant = PLEAT_SLANT / 2.0 * rise * if i % 2 == 0 { 1.0 } else { -1.0 };
            let (x0, x1) = (i as f32 * pitch, (i + 1) as f32 * pitch - PLEAT_GAP);
            // The top edge at `x`. The bottom mirrors it.
            let top = |x: f32| half - slant * (2.0 * (x - x0) / (x1 - x0) - 1.0);
            let piece = |shape: Shape, a: f32, b: f32, color: Color| {
                let (ta, tb) = (top(a), top(b));
                shape.fill(
                    vec![
                        [a, middle - ta],
                        [b, middle - tb],
                        [b, middle + tb],
                        [a, middle + ta],
                    ],
                    color,
                )
            };
            let side = i % 2;
            let split = now.clamp(x0, x1);
            if split > x0 {
                shape = piece(shape, x0, split, played[side]);
            }
            if split < x1 {
                shape = piece(shape, split, x1, rest[side]);
            }
        }
        shape
    })
}

/// How high pleat `i` of `count` is, `0.0..=1.0`. Never nothing, so silence still shows a bar.
fn pleat_height(loudness: &[u8], i: usize, count: usize) -> f32 {
    let start = i * loudness.len() / count;
    let end = ((i + 1) * loudness.len() / count)
        .max(start + 1)
        .min(loudness.len());
    let part = loudness.get(start..end).unwrap_or(&[]);
    let mean = part.iter().map(|&v| f32::from(v)).sum::<f32>() / part.len().max(1) as f32;
    // Most music is loud most of the time. This makes its quiet parts easier to see.
    0.14 + 0.86 * (mean / 255.0).powf(1.5)
}

/// How far the edges of the folded queue go in at every other fold.
const FOLD_IN: f32 = 9.0;
/// How high a closed fold at the end of the queue is, and how many there are at most.
const CLOSED: f32 = 5.6;
const CLOSED_MOST: f32 = 5.0;
pub const CLOSED_ROOM: f32 = CLOSED * CLOSED_MOST;

/// How far the edge of the folded queue is in, `y` points from its start. It goes in over one song and
/// out over the next.
fn fold_inset(y: f32) -> f32 {
    let at = (y / ROW).max(0.0);
    let part = at.fract();
    FOLD_IN
        * if (at as usize).is_multiple_of(2) {
            part
        } else {
            1.0 - part
        }
}

/// `amount` of the way from `color` to black or white, in the steps the eye sees.
fn shade(color: Color, to: f32, amount: f32) -> Color {
    let mix = |v: f32| {
        let v = v.max(0.0).powf(1.0 / 2.2);
        (v + (to - v) * amount).powf(2.2)
    };
    Color {
        r: mix(color.r),
        g: mix(color.g),
        b: mix(color.b),
        ..color
    }
}

/// The light on a fold, from its top to its bottom. Every other one faces down.
fn fold_light(place: usize, paper: Color, dark: bool) -> Gradient {
    // Shadows look much stronger on white paper.
    let strength = if dark { 1.0 } else { 0.42 };
    let (top, bottom) = if place.is_multiple_of(2) {
        (
            shade(paper, 0.0, 0.05 * strength),
            shade(paper, 0.0, 0.22 * strength),
        )
    } else {
        (shade(paper, 1.0, 0.085), shade(paper, 0.0, 0.04 * strength))
    };
    Gradient::vertical(top, bottom)
}

/// Draws the row of the song at `place` in the queue as one fold of a long strip of paper. The playing
/// song's has an accent edge.
pub fn fold(row: El, place: usize, playing: bool, t: &Tokens) -> El {
    let (paper, dark, accent) = (if playing { t.selected } else { t.paper }, t.dark, t.accent);
    row.shape_with(move |[w, h], _| {
        let (a, b) = if place.is_multiple_of(2) {
            (0.0, FOLD_IN)
        } else {
            (FOLD_IN, 0.0)
        };
        // A little under the next one, so the desk doesn't show between them.
        let end = h + 0.5;
        let shape = Shape::new().fill_gradient(
            vec![[a, 0.0], [w - a, 0.0], [w - b, end], [b, end]],
            fold_light(place, paper, dark),
        );
        if !playing {
            return shape;
        }
        let edge = 3.0;
        shape.fill(
            vec![[a, 0.0], [a + edge, 0.0], [b + edge, h], [b, h]],
            accent,
        )
    })
}

/// The same fold, opened flat.
pub fn open_fold(element: El, place: usize, playing: bool, t: &Tokens) -> El {
    let (paper, dark, accent) = (if playing { t.selected } else { t.paper }, t.dark, t.accent);
    element.shape_with(move |[w, h], _| {
        let shape = Shape::new().rect_gradient([0.0, 0.0, w, h], fold_light(place, paper, dark));
        if playing {
            shape.rect([0.0, 0.0, 3.0, h], accent)
        } else {
            shape
        }
    })
}

/// The flat start of the folded queue. Its lower corners meet the fold that is scrolled under it.
pub fn fold_start(element: El, queue: &UpNext, t: &Tokens) -> El {
    let (at, paper) = (queue.at.clone(), t.paper);
    element.shape_with_rev(queue.rev.clone(), move |[w, h], _, shape| {
        let x = fold_inset(at.get().offset);
        let end = h + 0.5;
        shape.fill(vec![[0.0, 0.0], [w, 0.0], [w - x, end], [x, end]], paper)
    })
}

/// The songs below the queue's lower edge, as closed folds. They open one after the other while it is
/// scrolled.
pub fn closed_folds(element: El, queue: &UpNext, t: &Tokens) -> El {
    let (at, paper, dark) = (queue.at.clone(), t.paper, t.dark);
    element.shape_with_rev(queue.rev.clone(), move |[w, _], _, mut shape| {
        let at = at.get();
        for fold in closed(at.offset + at.height, at.below) {
            let color = match (fold.place.is_multiple_of(2), dark) {
                (true, true) => shade(paper, 0.0, 0.07),
                (true, false) => shade(paper, 0.0, 0.20),
                (false, _) => shade(paper, 1.0, 0.15),
            };
            let ([y0, y1], [a, b]) = (fold.y, fold.inset);
            shape = shape.fill(vec![[a, y0], [w - a, y0], [w - b, y1], [b, y1]], color);
        }
        shape
    })
}

#[derive(Clone, Copy, Debug)]
struct ClosedFold {
    place: usize,
    y: [f32; 2],
    inset: [f32; 2],
}

/// The closed folds of a queue that is cut off at `cut`, with `below` points of it left.
fn closed(cut: f32, below: f32) -> Vec<ClosedFold> {
    let height = (below / ROW).clamp(0.0, CLOSED_MOST) * CLOSED;
    let mut folds = Vec::new();
    let (mut y, mut from) = (0.0, cut);
    while height - y > 0.05 {
        let place = (from / ROW) as usize;
        let to = (place + 1) as f32 * ROW;
        // What shows of the first one doesn't count, and the last one only fits in part.
        let whole = (to - from) / ROW * CLOSED;
        let end = (y + whole).min(height);
        let inset = fold_inset(from);
        // At its end, and not at the start of the next one, where it would be the same.
        let last = if place.is_multiple_of(2) {
            FOLD_IN
        } else {
            0.0
        };
        if whole > 0.01 {
            folds.push(ClosedFold {
                place,
                y: [y, end],
                inset: [inset, inset + (last - inset) * (end - y) / whole],
            });
        }
        (y, from) = (end, to);
    }
    folds
}

/// How far the strip under the playing song sticks out of the sheet.
const STRIP_OUT: f32 = 12.0;
/// The space at the left of the sheet for the strip and its shadow.
pub const STRIP_ROOM: f32 = STRIP_OUT + 4.0;
const STRIP_END: f32 = 5.0;

/// Lifts a row off the sheet: a strip of paper with an accent end, which sticks out of the sheet's
/// left edge. `inset` is how far the row is inside the sheet.
///
/// It is drawn as the row's own shape, so it is under what is in the row, and its shadow reaches the
/// rows around it.
pub fn lifted_strip(row: El, inset: f32, selected: bool, t: &Tokens) -> El {
    let (fill, shadow, accent) = (
        if selected { t.selected } else { t.lifted },
        t.lifted_shadow,
        t.accent,
    );
    row.shape_with(move |[w, h], _| {
        const SHADOW: [f32; 4] = [4.0, 2.8, 1.6, 0.6];
        let x = -inset - STRIP_OUT;
        let w = w - x;
        let r = 2.0;
        let mut shape = Shape::with_capacity(SHADOW.len() + 2);
        for grow in SHADOW {
            shape = shape.rounded_rect(
                [x - grow / 2.0, 1.5 - grow / 2.0, w + grow, h - 1.0 + grow],
                r + grow / 2.0,
                shadow.alpha(shadow.a * 0.28),
            );
        }
        shape
            .rounded_rect([x, 0.0, w, h], r, fill)
            .rounded_rect_corners([x, 0.0, STRIP_END, h], [r, 0.0, 0.0, r], accent)
    })
}

/// Widens a scroll area at its left by [`STRIP_ROOM`], because a scroll area clips what is in it on
/// all sides. Its content has to be inset by as much.
pub fn with_strip_room(scroll_area: El) -> El {
    el().w_full().grow(1.0).min_h(0.0).child(
        col()
            .pin(Some(-STRIP_ROOM), Some(0.0), Some(0.0), Some(0.0))
            .child(scroll_area.grow(1.0).min_h(0.0)),
    )
}

/// The wave of the view switcher, in the points of the string's element.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub center: f32,
    /// Half the width of what it is under.
    pub half: f32,
    pub height: f32,
    pub length: f32,
    pub phase: f32,
}

impl Wave {
    fn y(&self, x: f32) -> f32 {
        let d = x - self.center;
        let envelope = (-(d / (self.half * 0.72)).powi(4)).exp();
        self.height * envelope * (d / self.length * std::f32::consts::TAU + self.phase).sin()
    }

    /// How much of the accent the string has at `x`.
    fn accent(&self, x: f32) -> f32 {
        let d = (x - self.center).abs() / (self.half * 1.2);
        // Full in the middle, and gone at the ends.
        ((1.0 - d) / 0.4).clamp(0.0, 1.0)
    }
}

/// The string along the top edge of the sheet. `edge` is where it rests, in points from the top of
/// the element. Below it, the sheet is filled in down to `bottom`.
pub fn string(element: El, wave: Wave, edge: f32, bottom: f32, t: &Tokens) -> El {
    const STEP: f32 = 1.5;
    let (paper, rest, accent) = (t.paper, t.string, t.accent);
    element.shape_with(move |[w, _], _| {
        // Outside of this, the string is straight.
        let reach = wave.half * 1.3;
        let left = (wave.center - reach).clamp(0.0, w);
        let right = (wave.center + reach).clamp(0.0, w);
        let amount = (wave.height / 2.0).clamp(0.0, 1.0);

        let steps = ((right - left) / STEP).ceil().max(1.0) as usize;
        let points: Vec<Point> = (0..=steps)
            .map(|i| {
                let x = left + (right - left) * i as f32 / steps as f32;
                [x, edge + wave.y(x)]
            })
            .collect();

        let mut under = vec![[0.0, edge]];
        under.extend(&points);
        under.extend([[w, edge], [w, bottom], [0.0, bottom]]);
        let mut shape = Shape::with_capacity(points.len() + 3).fill(under, paper);
        let mut line = |a: Point, b: Point, color: Color| {
            let old = std::mem::take(&mut shape);
            shape = old.line(a, b, 2.0, rune::shape::LineCap::Round, color);
        };
        line([1.0, edge], [left.max(1.0), edge], rest);
        line([right.min(w - 1.0), edge], [w - 1.0, edge], rest);
        for pair in points.windows(2) {
            let middle = (pair[0][0] + pair[1][0]) / 2.0;
            line(
                pair[0],
                pair[1],
                rest.mix(accent, wave.accent(middle) * amount),
            );
        }
        shape
    })
}

/// The corners of a sheet whose top edge is the string.
pub const SHEET_CORNERS: [f32; 4] = [0.0, 0.0, theme::SHEET_RADIUS, theme::SHEET_RADIUS];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pleats_cover_every_part_of_the_song_and_are_never_nothing() {
        let loud: Vec<u8> = (0..200).map(|i| if i < 100 { 0 } else { 255 }).collect();
        for count in [1, 7, 46, 200, 333] {
            let heights: Vec<f32> = (0..count).map(|i| pleat_height(&loud, i, count)).collect();
            assert!(heights.iter().all(|h| (0.14..=1.0).contains(h)));
            if count > 1 {
                assert_eq!(heights[0], 0.14);
                assert_eq!(heights[count - 1], 1.0);
            }
        }
        assert_eq!(pleat_height(&[], 3, 46), 0.14);
    }

    #[test]
    fn closed_folds_go_on_where_the_queue_is_cut_off() {
        for step in 0..400 {
            let cut = 100.0 + step as f32 * 1.7;
            let folds = closed(cut, 2000.0);
            assert_eq!(folds[0].inset[0], fold_inset(cut));
            for pair in folds.windows(2) {
                assert_eq!(pair[0].y[1], pair[1].y[0]);
                assert!((pair[0].inset[1] - pair[1].inset[0]).abs() < 0.01);
                assert_ne!(pair[0].place % 2, pair[1].place % 2);
            }
            let end = folds.last().unwrap().y[1];
            assert!((end - CLOSED_ROOM).abs() < 0.06, "{end} at {cut}");
        }
        // They run out with the songs.
        assert_eq!(closed(500.0, 0.0).len(), 0);
        let last = closed(ROW * 10.0, ROW * 2.0);
        assert_eq!(last.len(), 2);
        assert!((last[1].y[1] - 2.0 * CLOSED).abs() < 0.01);
    }

    #[test]
    fn the_wave_stays_under_its_view() {
        let wave = Wave {
            center: 100.0,
            half: 40.0,
            height: 4.6,
            length: 15.0,
            phase: 0.0,
        };
        for x in [0.0, 40.0, 160.0, 300.0] {
            assert!(wave.y(x).abs() < 0.05, "at {x}");
            assert_eq!(wave.accent(x), 0.0, "at {x}");
        }
        assert_eq!(wave.accent(100.0), 1.0);
    }
}
