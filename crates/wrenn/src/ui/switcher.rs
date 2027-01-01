//! The view switcher: a folded-paper figure and a name for each view, on a string along the top edge
//! of the sheet. A wave runs along the string to the view that is opened.

use rune::{Cursor, El, TextStyle, el, row, text};

use super::paper::{self, Wave};
use crate::motion::Place;
use crate::state::{State, Tab};
use crate::theme::{self, Tokens};

/// How far the wave reaches from the string, and how far the sheet is filled in under it.
const WAVE_ROOM: f32 = 5.0;

struct Entry {
    place: Place,
    key: &'static str,
    label: &'static str,
    /// The width of the bold label at 14 and at 13 points. The entries have fixed widths, so the wave
    /// knows where they are and nothing moves when another one turns bold.
    label_w: [f32; 2],
}

const QUEUE: Entry = Entry {
    place: Place::Queue,
    key: "tab-queue",
    label: "Up next",
    label_w: [55.0, 51.0],
};

const VIEWS: [Entry; 3] = [
    Entry {
        place: Place::View(Tab::Songs),
        key: "tab-songs",
        label: "Songs",
        label_w: [43.0, 40.0],
    },
    Entry {
        place: Place::View(Tab::Artists),
        key: "tab-artists",
        label: "Artists",
        label_w: [46.0, 43.0],
    },
    Entry {
        place: Place::View(Tab::Playlists),
        key: "tab-playlists",
        label: "Playlists",
        label_w: [59.0, 55.0],
    },
];

/// The measures of the switcher in one layout.
#[derive(Clone, Copy)]
pub struct Size {
    /// From the top of the switcher to the edge of the sheet.
    pub height: f32,
    figure: f32,
    /// How far the figures stand above the sheet.
    pub lift: f32,
    /// Between a figure and its label.
    label_gap: f32,
    gap: f32,
    fonts: [TextStyle; 2],
    label_w: usize,
    wave: f32,
    wave_length: f32,
}

pub const DESKTOP: Size = Size {
    height: 34.0,
    figure: 28.0,
    lift: 6.0,
    label_gap: 7.0,
    gap: 20.0,
    fonts: [theme::TAB, theme::TAB_ACTIVE],
    label_w: 0,
    wave: 4.6,
    wave_length: 15.0,
};

pub const NARROW: Size = Size {
    height: 32.0,
    figure: 26.0,
    gap: 18.0,
    ..DESKTOP
};

pub const SMALL: Size = Size {
    height: 28.0,
    figure: 21.0,
    lift: 5.0,
    label_gap: 4.0,
    gap: 11.0,
    fonts: [theme::TAB_SM, theme::TAB_SM_ACTIVE],
    label_w: 1,
    wave: 3.4,
    wave_length: 12.0,
};

impl Size {
    /// The space the three views take.
    pub fn views_width(&self) -> f32 {
        VIEWS.iter().map(|view| self.width(view)).sum::<f32>() + self.gap * 2.0
    }

    fn width(&self, entry: &Entry) -> f32 {
        self.figure + self.label_gap + entry.label_w[self.label_w]
    }
}

/// Lays `body` on a sheet with the switcher along its top edge, and `end` at the end of that edge.
/// `top` is the space above the body.
///
/// With `paper`, the sheet ends that far into the body, which draws the rest itself.
///
/// The body may draw up to [`paper::STRIP_ROOM`] out of the sheet's left edge.
#[allow(clippy::too_many_arguments)]
pub fn sheet(
    s: &State,
    small: bool,
    size: Size,
    top: f32,
    body: El,
    end: Option<El>,
    paper: Option<f32>,
    t: &Tokens,
) -> El {
    let entries: Vec<&Entry> = small.then_some(&QUEUE).into_iter().chain(&VIEWS).collect();
    // The middle and half the width of an entry.
    let span_of = |place: Place| {
        let mut x = 0.0;
        for entry in &entries {
            let half = size.width(entry) / 2.0;
            if entry.place == place {
                return (x + half, half);
            }
            x += half * 2.0 + size.gap;
        }
        (0.0, 1.0)
    };

    let now = s.switcher(small);
    let to = now.to.or(now.from).map_or((0.0, 1.0), span_of);
    let from = now.from.map_or(to, span_of);
    let lerp = |a: f32, b: f32| a + (b - a) * now.travel;
    let toward_right = to.0 >= from.0;
    let wave = Wave {
        center: lerp(from.0, to.0),
        half: lerp(from.1, to.1),
        height: size.wave * now.height,
        length: size.wave_length,
        phase: if toward_right { -now.phase } else { now.phase },
    };

    let mut row = row()
        .key("library-tabs")
        .pin(Some(0.0), Some(0.0), None, None)
        .gap(size.gap);
    for entry in &entries {
        let open = now.to == Some(entry.place);
        row = row.child(tab(entry, size, open, now.unfold, now.bounce, t));
    }

    // The sheet begins below the string, so the desk shows between the two where the wave goes down.
    let paper_sheet = theme::paper_sheet_corners(
        el().key("library-sheet").pin(
            Some(0.0),
            Some(size.height + WAVE_ROOM),
            Some(0.0),
            paper.is_none().then_some(0.0),
        ),
        t,
        if paper.is_some() {
            [0.0; 4]
        } else {
            paper::SHEET_CORNERS
        },
    );
    let paper_sheet = match paper {
        Some(height) => paper_sheet.h(top + height - WAVE_ROOM),
        None => paper_sheet,
    };
    // Wider than the sheet on the left, where the strip of the playing song sticks out.
    let out = paper::STRIP_ROOM;
    let content = rune::col()
        .key("library-body")
        .pin(Some(-out), Some(size.height), Some(0.0), Some(0.0))
        .pl(out)
        .pt(top)
        .clip_corners([0.0, 0.0, theme::SHEET_RADIUS, 0.0])
        .child(body);
    let string = paper::string(
        el().key("library-string")
            .pin(Some(0.0), Some(0.0), Some(0.0), None)
            .h(size.height + top),
        wave,
        size.height - 1.0,
        // One more than the edge, to cover the highlight along the top of the sheet.
        size.height + WAVE_ROOM + 1.0,
        t,
    );

    el().key("library-col")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .child(paper_sheet)
        .child(string)
        .child(content)
        .child(row)
        .children(end.map(|end| end.pin(None, Some(0.0), Some(0.0), None)))
}

fn tab(entry: &Entry, size: Size, open: bool, unfold: f32, bounce: f32, t: &Tokens) -> El {
    let place = entry.place;
    let (unfold, bounce) = if open { (unfold, bounce) } else { (1.0, 0.0) };
    let figure = paper::figure(place, size.figure, open, unfold, bounce, t);
    row()
        .key(entry.key)
        .w(size.width(entry))
        .h(size.height)
        .pb(size.lift)
        .gap(size.label_gap)
        .center_y()
        .hover_group()
        .role("tab")
        .label(entry.label)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| match place {
            Place::Queue => s.show_queue(),
            Place::View(tab) => s.set_tab(tab),
        })
        .child(figure)
        .child(
            text(entry.label)
                .font(size.fonts[usize::from(open)])
                .color(if open { t.ink } else { t.muted })
                .group_color(t.ink)
                .pb(2.0),
        )
}
