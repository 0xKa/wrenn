//! The big view of the playing song. Its cover leaves the now-playing sheet and grows in the middle of
//! the desk, while the sheets slide off. The covers under it can be fanned out, and the controls fade
//! while the pointer rests.

use rune::{
    Align, Cursor, El, Icon, PointerEvent, Spring, TextStyle, Transition, Tx, col, el, icon, row,
    text,
};
use rune_kit::{Kit, Placement, Popover};
use wrenn_core::TrackId;

use super::cover::{Lying, PILE_MAIN, lying_cover, on_pile};
use super::cover_dialog::now_playing_target;
use super::now_playing;
use super::settings::{BigViewControl, big_view_control};
use crate::focus::FAN_REACH;
use crate::icons;
use crate::settings::IdleControls;
use crate::state::State;
use crate::theme::{self, Tokens};

/// How the fanned covers lie, from the playing one outwards: how far beside it and below it they are,
/// their size, all as parts of its size, how far they are turned, and how dark they are.
const FAN: [[f32; 5]; 4] = [
    [0.0, 0.0, 1.0, 0.0, 0.0],
    [0.92, 0.0, 0.69, 5.0, 0.0],
    [1.45, 0.04, 0.58, 9.0, 0.14],
    [1.93, 0.08, 0.50, 12.0, 0.24],
];

/// The sizes of everything but the cover, which takes the room that is left.
struct Sizes {
    title: TextStyle,
    artist: TextStyle,
    names_height: f32,
    seek_height: f32,
    play: f32,
    button: f32,
    controls_width: f32,
    /// The space between the cover and the names, and between the other parts.
    gaps: [f32; 2],
    side: f32,
    top: f32,
}

const VOLUME_HEIGHT: f32 = 26.0;
const CORNER_BUTTON: f32 = 34.0;
const CORNER_MARGIN: f32 = 14.0;

impl Sizes {
    fn of((w, h): (f32, f32)) -> Self {
        if w < super::SMALL_MAX_W || h < 660.0 {
            Self {
                title: theme::FOCUS_TITLE_SMALL,
                artist: theme::FOCUS_ARTIST_SMALL,
                names_height: 43.0,
                seek_height: 32.0,
                play: 44.0,
                button: 32.0,
                controls_width: 380.0,
                gaps: [18.0, 8.0],
                side: 20.0,
                top: 22.0,
            }
        } else if w >= 1500.0 && h >= 920.0 {
            Self {
                title: theme::FOCUS_TITLE_LARGE,
                artist: theme::FOCUS_ARTIST_LARGE,
                names_height: 68.0,
                seek_height: 52.0,
                play: 62.0,
                button: 42.0,
                controls_width: 640.0,
                gaps: [38.0, 14.0],
                side: 48.0,
                top: 52.0,
            }
        } else {
            Self {
                title: theme::FOCUS_TITLE,
                artist: theme::FOCUS_ARTIST,
                names_height: 53.0,
                seek_height: 42.0,
                play: 52.0,
                button: 36.0,
                controls_width: 440.0,
                gaps: [28.0, 10.0],
                side: 32.0,
                top: 34.0,
            }
        }
    }

    fn controls_height(&self) -> f32 {
        self.seek_height + self.play + VOLUME_HEIGHT + 2.0 * self.gaps[1]
    }
}

/// The square with the pile of covers, and where the names below it start.
#[derive(Clone, Copy)]
struct Room {
    x: f32,
    y: f32,
    size: f32,
    names_y: f32,
}

impl Room {
    /// The largest square that leaves `below` points under it, in the middle of the window.
    fn new((w, h): (f32, f32), sizes: &Sizes, below: f32) -> Self {
        let fitting = |top: f32| (h - 2.0 * top - below).min(w - 2.0 * sizes.side).max(120.0);
        let mut size = fitting(sizes.top);
        let mut top = sizes.top;
        // It must not lie under the buttons in the corner.
        let corner = CORNER_MARGIN + 4.0 * CORNER_BUTTON + 24.0;
        if (w - size) / 2.0 < corner {
            top = CORNER_MARGIN + CORNER_BUTTON + 12.0;
            size = (h - top - sizes.top - below)
                .min(w - 2.0 * sizes.side)
                .max(120.0);
        }
        let y = ((h - size - below) / 2.0).max(top);
        Self {
            x: (w - size) / 2.0,
            y,
            size,
            names_y: y + size + sizes.gaps[0],
        }
    }

    fn mix(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            size: mix(self.size, to.size),
            names_y: mix(self.names_y, to.names_y),
        }
    }

    fn middle(&self) -> [f32; 2] {
        [self.x + self.size / 2.0, self.y + self.size / 2.0]
    }
}

/// How a cover lies, and where its middle is.
#[derive(Clone, Copy)]
struct Pose {
    middle: [f32; 2],
    lying: Lying,
    opacity: f32,
}

impl Pose {
    fn mix(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            middle: [
                mix(self.middle[0], to.middle[0]),
                mix(self.middle[1], to.middle[1]),
            ],
            lying: Lying {
                size: mix(self.lying.size, to.lying.size),
                turn: mix(self.lying.turn, to.lying.turn),
                shade: mix(self.lying.shade, to.lying.shade),
                lift: mix(self.lying.lift, to.lying.lift),
            },
            opacity: mix(self.opacity, to.opacity),
        }
    }

    /// On the pile in `room`, `step` songs after the playing one. The songs before it are hidden
    /// behind it.
    fn piled(room: Room, step: i32, lift: f32) -> Self {
        let main = room.size * PILE_MAIN;
        let [x, y] = room.middle();
        let on_top = Lying {
            size: main,
            turn: 0.0,
            shade: 0.0,
            lift,
        };
        let below = usize::try_from(step)
            .ok()
            .and_then(|depth| on_pile(depth, main));
        match below {
            Some((lying, [dx, dy])) => Self {
                middle: [x + dx, y + dy],
                lying: Lying { lift, ..lying },
                opacity: 1.0,
            },
            None => Self {
                middle: [x, y],
                lying: on_top,
                opacity: if step == 0 { 1.0 } else { 0.0 },
            },
        }
    }

    /// In the fan around `middle`, `place` covers right of the playing one, which is `main` large.
    fn fanned(middle: [f32; 2], main: f32, place: f32) -> Self {
        let out = place.abs().min((FAN.len() - 1) as f32);
        let inner = (out.floor() as usize).min(FAN.len() - 2);
        let t = out - inner as f32;
        let [x, y, size, turn, shade] =
            std::array::from_fn(|i| FAN[inner][i] + (FAN[inner + 1][i] - FAN[inner][i]) * t);
        let side = place.signum();
        Self {
            middle: [middle[0] + side * x * main, middle[1] + y * main],
            lying: Lying {
                size: size * main,
                turn: side * turn,
                shade,
                lift: 1.0,
            },
            opacity: (FAN_REACH as f32 - out).clamp(0.0, 1.0),
        }
    }
}

/// How much of a part is to be seen when it only starts to appear at `from`.
fn appear(amount: f32, from: f32) -> f32 {
    ((amount - from) / (1.0 - from)).clamp(0.0, 1.0)
}

/// How far the sheets have slid off and faded, while the cover is on its way.
pub fn slid_off(s: &State) -> f32 {
    (s.focus.amount() * 1.5).min(1.0)
}

/// Slides one of the sheets off the desk by up to `x` and `y` points.
pub fn slide_off(s: &State, sheet: El, x: f32, y: f32) -> El {
    let off = slid_off(s);
    if off == 0.0 {
        return sheet;
    }
    sheet
        .offset(x * off, y * off)
        .offset_motion(Spring::NONE)
        .opacity(1.0 - off)
        .opacity_motion(Spring::NONE)
}

pub fn view(
    s: &State,
    k: &Kit,
    t: &Tokens,
    window: (f32, f32),
    scale: f32,
    layer: &mut Vec<El>,
) -> El {
    options_popover(s, k, t, window.0, layer);
    let t = &on_desk(t);
    let (amount, fan) = (s.focus.amount(), s.focus.fan());
    let sizes = Sizes::of(window);
    let names = sizes.gaps[0] + sizes.names_height;
    let normal = Room::new(
        window,
        &sizes,
        names + sizes.gaps[1] + sizes.controls_height(),
    );
    let quiet = Room::new(window, &sizes, names);
    let side = (quiet.size * PILE_MAIN * scale).ceil() as u32;
    s.focus.picture_side.set(side);

    let there = normal.mix(quiet, s.focus.grow());
    let home = match s.focus.home.get() {
        Some([x, y, size, _]) => Room {
            x,
            y,
            size,
            ..there
        },
        None => there,
    };
    let pile = home.mix(there, amount);
    let fan_main = (normal.size * PILE_MAIN * 0.88).min(window.0 * 0.6);

    let shift = s.focus.shift();
    let mut covers: Vec<(f32, El)> = Vec::new();
    for step in -2 * FAN_REACH..=2 * FAN_REACH {
        let place = step as f32 + shift;
        let in_pile = (0..=3).contains(&step);
        if place.abs() > FAN_REACH as f32 || (fan == 0.0 && !in_pile) {
            continue;
        }
        let song = match step {
            0 => s.current_track.map(|id| (None, id)),
            _ => s.neighbour(step).map(|(place, id)| (Some(place), id)),
        };
        if song.is_none() && step != 0 {
            continue;
        }
        let mut piled = Pose::piled(pile, step, amount);
        if step != 0 {
            piled.opacity *= 1.0 - s.focus.bare() * slid_off(s);
        }
        let pose = piled.mix(Pose::fanned(normal.middle(), fan_main, place), fan);
        if pose.opacity <= 0.0 {
            continue;
        }
        let depth = if fan > 0.5 {
            place.abs()
        } else {
            step.abs() as f32
        };
        covers.push((depth, lay(s, k, t, song, pose, layer)));
    }
    // The playing one lies on top, and those farthest from it at the bottom.
    covers.sort_by(|(a, _), (b, _)| b.total_cmp(a));

    let shown = appear(amount, 0.5);
    let controls = shown * (1.0 - s.focus.fade());
    let corner = shown * (1.0 - s.focus.hush());
    let rise = (1.0 - shown) * 14.0;
    let names_width = (window.0 - 2.0 * sizes.side).min(820.0);
    let controls_width = sizes.controls_width.min(window.0 - 2.0 * sizes.side);
    let controls_y = there.names_y + sizes.names_height + sizes.gaps[1];

    let mut view = el()
        .key("focus")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        // Every step is drawn by `State::update_focus`, so Rune must not ease or fade anything too.
        .motion(Spring::NONE)
        .instant_entrances()
        .transition(Transition::none())
        .hit()
        .on_pointer_move_local(|s: &mut State, at: PointerEvent, tx: &mut Tx| {
            let moved = s.focus.pointer_moved([at.x, at.y]);
            if !(moved && s.focus.quiet) {
                // Nothing looks different. Only the time until the controls fade starts again.
                tx.live_only();
                if moved {
                    tx.request_poll();
                }
            }
        })
        .children(covers.into_iter().map(|(_, cover)| cover))
        .child(
            song_names(s, &sizes, t)
                .pin(
                    Some((window.0 - names_width) / 2.0),
                    Some(there.names_y + rise),
                    None,
                    None,
                )
                .w(names_width)
                .opacity(shown)
                .opacity_motion(Spring::NONE),
        );
    if controls > 0.0 {
        view = view.child(
            playback_controls(s, &sizes, t)
                .pin(
                    Some((window.0 - controls_width) / 2.0),
                    Some(controls_y + rise),
                    None,
                    None,
                )
                .w(controls_width)
                .opacity(controls)
                .opacity_motion(Spring::NONE)
                .transition(Transition::none()),
        );
    }
    if corner > 0.0 {
        view = view.child(
            corner_buttons(s, t)
                .pin(None, Some(CORNER_MARGIN), Some(CORNER_MARGIN), None)
                .opacity(corner)
                .opacity_motion(Spring::NONE)
                .transition(Transition::none()),
        );
    }
    if s.focus.quiet && s.settings.big_view.idle_controls == IdleControls::Hide {
        // Keeps a click that only brings the controls back from doing more.
        view = view.child(
            el().key("focus-quiet")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .on_press(|s: &mut State| s.stir_focus()),
        );
    }
    view
}

/// The tokens, with the quiet colors a little stronger, because the desk is darker than paper in the
/// light theme and has nothing else on it.
fn on_desk(t: &Tokens) -> Tokens {
    let stronger = |color: rune::Color, by: f32| color.mix(t.ink, by);
    Tokens {
        muted: stronger(t.muted, 0.3),
        line: stronger(t.line, if t.dark { 0.03 } else { 0.3 }),
        pleat: if t.dark {
            t.pleat
        } else {
            [stronger(t.pleat[0], 0.2), stronger(t.pleat[1], 0.2)]
        },
        ..*t
    }
}

/// Puts a cover where `pose` says. The playing one closes the big view. The others play their song in
/// the fan, and spread the fan out while they are on the pile.
fn lay(
    s: &State,
    k: &Kit,
    t: &Tokens,
    song: Option<(Option<usize>, TrackId)>,
    pose: Pose,
    layer: &mut Vec<El>,
) -> El {
    let size = pose.lying.size;
    let track = song.map(|(_, id)| id);
    let image = lying_cover(s, track, pose.lying, t);
    let cover = match song {
        Some((Some(place), id)) => {
            let title = s.track(id).map_or("", |tr| tr.title.as_str());
            let label = if s.focus.fanned {
                format!("Play {title}")
            } else {
                "Spread the covers".to_owned()
            };
            el().key(format!("focus-cover-{place}"))
                .size(size, size)
                .role("button")
                .help(label.clone())
                .label(label)
                .cursor(Cursor::Pointer)
                .hover_scale(if s.focus.fanned { 1.03 } else { 1.0 })
                .on_press(move |s: &mut State| {
                    if s.focus.fanned {
                        s.jump_to_queue_index(place);
                    } else {
                        s.toggle_fan();
                    }
                })
                .child(image)
        }
        _ => el()
            .key("focus-cover")
            .size(size, size)
            .role("button")
            .label("Close the big view")
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut Tx| s.close_focus(tx))
            .child(now_playing_target(s, k, t, image, size, layer)),
    };
    cover
        .pin(
            Some(pose.middle[0] - size / 2.0),
            Some(pose.middle[1] - size / 2.0),
            None,
            None,
        )
        .opacity(pose.opacity)
        .opacity_motion(Spring::NONE)
        .transition(Transition::none())
}

fn song_names(s: &State, sizes: &Sizes, t: &Tokens) -> El {
    let (title, artist) = match s.current_track.and_then(|id| s.track(id)) {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => ("Nothing playing".to_owned(), String::new()),
    };
    let line = |key: &'static str, words: String, font: TextStyle, color: rune::Color| {
        text(words.clone())
            .key(key)
            .font(font)
            .color(color)
            .truncate()
            .w_full()
            .align(Align::Center)
            .help_when_truncated(words)
    };
    col()
        .key("focus-names")
        .gap(3.0)
        .child(line("focus-title", title, sizes.title, t.ink))
        .child(line("focus-artist", artist, sizes.artist, t.muted))
}

fn playback_controls(s: &State, sizes: &Sizes, t: &Tokens) -> El {
    let icon_size = sizes.button * 0.6;
    col()
        .key("focus-controls")
        .center_y()
        .gap(sizes.gaps[1])
        .child(now_playing::seek_row(s, sizes.seek_height, t))
        .child(
            now_playing::transport_row(
                s,
                t,
                sizes.play,
                icon_size,
                icon_size * 0.85,
                sizes.button,
                sizes.button * 0.4,
            )
            .h(sizes.play),
        )
        .child(now_playing::volume_row(s, t).w(240.0).h(VOLUME_HEIGHT))
}

/// The list of options under the gear. Settings has the same ones, with more words.
fn options_popover(s: &State, k: &Kit, t: &Tokens, window_w: f32, layer: &mut Vec<El>) {
    let heading =
        |words: &'static str| text(words).font(theme::HEADER_LABEL).color(t.muted).pb(2.0);
    let option = |name: &'static str, control: BigViewControl| {
        row()
            .w_full()
            .min_h(30.0)
            .gap(14.0)
            .center_y()
            .child(
                text(name)
                    .font(theme::BODY)
                    .color(t.ink)
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(big_view_control(s, control, "focus-").fit().build(k))
    };
    let group = || col().w_full().gap(6.0);
    let line = || el().w_full().h(1.0).fill(t.line);
    let list = col()
        .key("focus-options-list")
        .w_full()
        .gap(12.0)
        .child(
            group()
                .child(heading("WHEN IDLE"))
                .child(option("Controls", BigViewControl::IdleControls))
                .child(option("Wait", BigViewControl::IdleWait)),
        )
        .child(line())
        .child(
            group()
                .child(heading("COVER"))
                .child(option("Show covers behind", BigViewControl::ShowPile)),
        )
        .child(line())
        .child(
            group()
                .child(heading("SCREEN"))
                .child(option("Open in", BigViewControl::OpenIn))
                .child(option("Keep screen on", BigViewControl::KeepAwake)),
        );
    Popover::new("focus-options-popover")
        // Beside the cover rather than under the gear, so the changes can be seen.
        .anchor_key("focus-corner")
        .focus_return_key("focus-options")
        .label("Big view options")
        .open(s.focus.options_open)
        .placement(Placement::BottomEnd)
        .gutter(6.0)
        .width(330.0_f32.min(window_w - 24.0))
        .padding(14.0)
        .surface_fill(t.menu_bg)
        .on_close(|s: &mut State| {
            if s.focus.options_open {
                s.toggle_focus_options();
            }
        })
        .child(list)
        .build_overlay(k, layer);
}

fn corner_buttons(s: &State, t: &Tokens) -> El {
    let button = |key: &'static str, label: &'static str, ic: &'static Icon, on: bool| {
        el().key(key)
            .size(CORNER_BUTTON, CORNER_BUTTON)
            .radius(theme::CONTROL_RADIUS)
            .hover_fill(t.hover)
            .center()
            .role("button")
            .label(label)
            .help(label)
            .cursor(Cursor::Pointer)
            .child(icon(ic, 18.0).color(if on { t.accent_text } else { t.muted }))
    };
    let (fan_label, full_screen) = (
        if s.focus.fanned {
            "Gather the covers"
        } else {
            "Spread the covers"
        },
        s.full_screen.get(),
    );
    let has_neighbours = s.neighbour(1).is_some() || s.neighbour(-1).is_some();
    row()
        .key("focus-corner")
        .child(
            button(
                "focus-options",
                "Options",
                &icons::SETTINGS,
                s.focus.options_open,
            )
            .on_press(|s: &mut State| s.toggle_focus_options()),
        )
        .children((has_neighbours || s.focus.fanned).then(|| {
            button("focus-fan", fan_label, &icons::FAN, s.focus.fanned)
                .on_press(|s: &mut State| s.toggle_fan())
        }))
        .child(
            if full_screen {
                button(
                    "focus-full-screen",
                    "Leave full screen (F11)",
                    &icons::LEAVE_FULL_SCREEN,
                    false,
                )
            } else {
                button(
                    "focus-full-screen",
                    "Full screen (F11)",
                    &icons::FULL_SCREEN,
                    false,
                )
            }
            .on_press(|s: &mut State, tx: &mut Tx| s.toggle_focus_full_screen(tx)),
        )
        .child(
            button("focus-close", "Close (Esc)", &icons::CLOSE, false)
                .on_press(|s: &mut State, tx: &mut Tx| s.close_focus(tx)),
        )
}
