//! Now-playing paper sheets across Desktop, Narrow (tucked & expanded), and Small layouts.

use rune::shape::{LineCap, Shape};
use rune::{Align, Cursor, Drag, El, Icon, Phase, Transition, Tx, col, el, icon, row, text};
use wrenn_core::{Repeat, format_duration};

use rune_kit::Kit;

use super::cover::{cover, pile};
use super::cover_dialog::now_playing_target;
use super::{menu, paper};
use crate::icons;
use crate::state::{SongMenuPlace, State, View};
use crate::theme::{self, Tokens};

const FOLD_DESKTOP: f32 = 34.0;
const FOLD_NARROW: f32 = 24.0;
const FOLD_SMALL: f32 = 22.0;
/// How much further a corner that can be pressed is turned over while the pointer is on it.
const FOLD_LIFT: f32 = 12.0;
/// The side of the square in the corner that can be pressed.
const FOLD_TARGET: f32 = 36.0;
/// How wide the accent edge of the tucked rail is.
const ACCENT_EDGE: f32 = 3.0;

const SEEK_HEIGHT: f32 = 36.0;
const SEEK_HEIGHT_SM: f32 = 28.0;
const SEEK_HEIGHT_TUCKED: f32 = 24.0;
/// The plain seek bar of a song that hasn't been measured.
const SEEK_BAR: f32 = 4.0;
/// Around the plane, so it is as easy to press as a button with a background.
const PLANE_MARGIN: f32 = 3.0;

/// [`playing_cover`], where a click opens the big view.
fn opening_cover(s: &State, k: &Kit, t: &Tokens, size: f32, layer: &mut Vec<El>) -> El {
    let cover = playing_cover(s, k, t, size, layer);
    if s.current_track.is_none() {
        return cover;
    }
    cover
        .role("button")
        .label("Open the big view")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_focus_from_cover(tx))
}

/// The playing song's cover on a pile of the next songs' covers, `size` points in all. It is gone
/// from here while the big view has it.
fn playing_cover(s: &State, k: &Kit, t: &Tokens, size: f32, layer: &mut Vec<El>) -> El {
    let place = el().key("np-cover-home").size(size, size).on_layout_tx(
        move |s: &mut State, rect: [f32; 4], tx: &mut Tx| {
            // Hidden elements have no size.
            if rect[2] >= size - 1.0 {
                s.focus.home.set(Some(rect));
            }
            if !s.focus.is_visible() {
                tx.live_only();
            }
        },
    );
    if s.focus.is_visible() {
        return place;
    }
    let track = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));
    let pile = pile(s, size, t, |main| {
        let image = cover(
            s,
            album_id,
            track.and_then(|tr| tr.cover.as_ref()),
            main,
            2.0,
            t,
        );
        now_playing_target(s, k, t, image, main, layer)
    });
    // The big view takes over from it in the same frame.
    place.child(pile.transition(Transition::none()))
}

/// Desktop now-playing sheet (≥ 1080 px): big cover, metadata, seek, transport, and volume bar.
pub fn sheet(s: &State, k: &Kit, t: &Tokens, cover_size: f32, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));

    let art = row()
        .key("np-cover-wrap")
        .w_full()
        .pb(4.0)
        .justify_center()
        .child(opening_cover(s, k, t, cover_size, layer));

    let (title, subtitle) = match current {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => (
            "Nothing playing".to_owned(),
            "Double-click a song or press Enter".to_owned(),
        ),
    };

    let meta = col()
        .key("np-meta")
        .w_full()
        .gap(3.0)
        .child(title_link(
            s,
            k,
            t,
            text(title.clone())
                .key("np-title")
                .font(theme::NP_TITLE)
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(title),
            layer,
        ))
        .child(
            text(subtitle.clone())
                .key("np-subtitle")
                .font(theme::BODY)
                .color(t.muted)
                .truncate()
                .w_full()
                .help_when_truncated(subtitle),
        );

    let seek_row = seek_row(s, SEEK_HEIGHT, t);

    let transport = transport_row(s, t, 46.0, 20.0, 17.0, 32.0, 12.0);

    let volume_row = volume_row(s, t)
        .pt(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line);

    turning_sheet(
        s,
        col()
            .key("now-playing")
            .w_full()
            .padding(20.0)
            .gap(11.0)
            .child(art)
            .child(meta)
            .child(seek_row)
            .child(transport)
            .child(volume_row),
        Corner::resting(FOLD_DESKTOP, false),
        t,
    )
}

/// The seek bar between the time that has passed and the length of the song.
pub fn seek_row(s: &State, height: f32, t: &Tokens) -> El {
    let (frac, shown_pos, dur) = seek_state(s);
    let time = |key: &'static str, ms: u64| {
        text(format_duration(ms))
            .key(key)
            .font(theme::MONO_SM)
            .color(t.muted)
            .w(36.0)
    };
    row()
        .key("np-seek-row")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(time("np-elapsed", shown_pos))
        .child(
            el().grow(1.0)
                .min_w(48.0)
                .child(seek_slider(s, frac, height, t)),
        )
        .child(time("np-duration", dur).align(Align::End))
}

/// The mute button, the volume slider and the volume in percent.
pub fn volume_row(s: &State, t: &Tokens) -> El {
    let effective_vol = if s.muted { 0 } else { s.volume };
    let vol_icon = if effective_vol == 0 {
        &icons::MUTE
    } else {
        &icons::VOLUME
    };
    row()
        .key("np-volume-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            el().key("np-mute")
                .size(26.0, 26.0)
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .center()
                .role("button")
                .label(if s.muted { "Unmute" } else { "Mute" })
                .help(if s.muted { "Unmute" } else { "Mute" })
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.toggle_mute())
                .child(icon(vol_icon, 16.0).color(if s.muted { t.accent_text } else { t.muted })),
        )
        .child(volume_slider(
            "np-volume",
            "Volume",
            effective_vol,
            t,
            |s, vol, phase| {
                s.drag_volume(vol, phase);
            },
        ))
        .child(
            text(format!("{effective_vol}%"))
                .key("np-vol-pct")
                .font(theme::MONO_SM)
                .color(t.muted)
                .w(34.0)
                .align(Align::End),
        )
}

/// Narrow-window expanded now-playing sheet (264 px rail): 168 px cover, full seek
/// and all five transport controls.
pub fn narrow_expanded(s: &State, k: &Kit, t: &Tokens, cover_size: f32, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));

    let art = el().key("np-cover-wrap").w_full().h(cover_size).child(
        row()
            .w_full()
            .h_full()
            .justify_center()
            .child(opening_cover(s, k, t, cover_size, layer)),
    );

    let (title, subtitle) = match current {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => (
            "Nothing playing".to_owned(),
            "Double-click a song or press Enter".to_owned(),
        ),
    };

    let meta = col()
        .key("np-meta")
        .w_full()
        .gap(2.0)
        .child(title_link(
            s,
            k,
            t,
            text(title.clone())
                .key("np-title")
                .font(theme::NP_TITLE_NARROW)
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(title),
            layer,
        ))
        .child(
            text(subtitle.clone())
                .key("np-subtitle")
                .font(theme::SECONDARY)
                .color(t.muted)
                .truncate()
                .w_full()
                .help_when_truncated(subtitle),
        );

    let (frac, shown_pos, dur) = seek_state(s);
    let seek_row = row()
        .key("np-seek-row")
        .w_full()
        .gap(7.0)
        .center_y()
        .child(
            text(format_duration(shown_pos))
                .key("np-elapsed")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0),
        )
        .child(
            el().grow(1.0)
                .min_w(48.0)
                .child(seek_slider(s, frac, SEEK_HEIGHT_SM, t)),
        )
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0)
                .align(Align::End),
        );

    let transport = transport_row(s, t, 40.0, 17.0, 15.0, 28.0, 8.0);

    turning_sheet(
        s,
        col()
            .key("now-playing")
            .w_full()
            .padding(16.0)
            .gap(9.0)
            .child(art)
            .child(meta)
            .child(seek_row)
            .child(transport),
        Corner::resting(FOLD_NARROW, false),
        t,
    )
}

/// Tucked peeking now-playing strip (88 px wide, flush on right edge).
pub fn tucked(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));

    let (title, artist) = match current {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => ("Idle".to_owned(), "Wrenn".to_owned()),
    };

    let (frac, shown_pos, dur) = seek_state(s);
    let timestamps = format!("{} / {}", format_duration(shown_pos), format_duration(dur));

    let prev_next = row()
        .key("np-controls")
        .gap(8.0)
        .center_y()
        .child(
            el().key("np-prev")
                .size(26.0, 26.0)
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .center()
                .role("button")
                .label("Previous")
                .help("Previous")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.prev_track())
                .child(icon(&icons::PREV, 15.0).color(t.ink.alpha(0.85))),
        )
        .child(
            el().key("np-next")
                .size(26.0, 26.0)
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .center()
                .role("button")
                .label("Next")
                .help("Next")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.next_track())
                .child(icon(&icons::NEXT, 15.0).color(t.ink.alpha(0.85))),
        );

    let inner = col()
        .w_full()
        .pl(8.0)
        .pr(6.0)
        // Clear of the folded corner.
        .pt(34.0)
        .pb(12.0)
        .gap(10.0)
        .center_y()
        .child(
            el().key("np-peek-cover")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.toggle_player())
                .child(playing_cover(s, k, t, 62.0, layer)),
        )
        .child(
            col()
                .key("np-meta")
                .w_full()
                .gap(1.0)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.toggle_player())
                .child(title_with_menu(
                    s,
                    k,
                    t,
                    text(title.clone())
                        .key("np-title")
                        .font(theme::MICRO_BOLD)
                        .color(t.ink)
                        .truncate()
                        .w_full()
                        .align(Align::Center)
                        .help_when_truncated(title),
                    layer,
                ))
                .child(
                    text(artist.clone())
                        .key("np-subtitle")
                        .font(theme::MICRO)
                        .color(t.muted)
                        .truncate()
                        .w_full()
                        .align(Align::Center)
                        .help_when_truncated(artist),
                ),
        )
        .child(
            col()
                .key("np-seek-row")
                .w_full()
                .gap(2.0)
                .center_y()
                .child(seek_slider(s, frac, SEEK_HEIGHT_TUCKED, t))
                .child(
                    text(timestamps)
                        .key("np-elapsed")
                        .font(theme::MONO_TINY)
                        .color(t.muted)
                        .truncate()
                        .w_full()
                        .align(Align::Center),
                ),
        )
        .child(play_button(s, 42.0, t))
        .child(prev_next);

    turning_sheet(
        s,
        el().key("now-playing-peek").w_full().child(inner),
        Corner::resting(FOLD_NARROW, true),
        t,
    )
}

/// Small-window (< 680 px) stacked top now-playing sheet: folded corner, 74 px cover beside
/// title/artist, full seek bar, and all five transport controls.
pub fn small_sheet(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));

    let (title, artist) = match current {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => (
            "Nothing playing".to_owned(),
            "Double-click a song or press Enter".to_owned(),
        ),
    };

    let artist_el = if current.is_some() {
        let nav_artist = artist.clone();
        text(artist.clone())
            .key("np-artist")
            .font(theme::SECONDARY)
            .color(t.muted)
            .truncate()
            .w_full()
            .cursor(Cursor::Pointer)
            .help("Go to artist")
            .on_press(move |s: &mut State| s.set_view(View::Artist(nav_artist.clone())))
    } else {
        text(artist)
            .key("np-artist")
            .font(theme::SECONDARY)
            .color(t.muted)
            .truncate()
            .w_full()
    };

    let meta = col()
        .key("np-meta")
        .grow(1.0)
        .min_w(0.0)
        .pr(14.0)
        .gap(2.0)
        .child(title_link(
            s,
            k,
            t,
            text(title.clone())
                .key("np-title")
                .font(theme::NP_TITLE_SMALL)
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(title),
            layer,
        ))
        .child(artist_el);

    let header_row = row()
        .key("np-header")
        .w_full()
        .gap(13.0)
        .center_y()
        .child(opening_cover(s, k, t, 74.0, layer))
        .child(meta);

    let (frac, shown_pos, dur) = seek_state(s);
    let seek_row = row()
        .key("np-seek-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(format_duration(shown_pos))
                .key("np-elapsed")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0),
        )
        .child(
            el().grow(1.0)
                .min_w(48.0)
                .child(seek_slider(s, frac, SEEK_HEIGHT_SM, t)),
        )
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0)
                .align(Align::End),
        );

    let transport = transport_row(s, t, 42.0, 18.0, 15.0, 30.0, 12.0);

    folded_sheet(
        col()
            .key("now-playing")
            .w_full()
            .px(16.0)
            .py(14.0)
            .gap(10.0)
            .child(header_row)
            .child(seek_row)
            .child(transport),
        FOLD_SMALL,
        t,
    )
}

/// The now-playing sheet, with its top right corner folded over.
fn folded_sheet(content: El, fold: f32, t: &Tokens) -> El {
    sheet_with_corner(content, Corner::resting(fold, false), t)
}

/// A folded sheet whose corner opens the player and tucks it away. The corner is on the side the sheet
/// grows or shrinks to, on the left when it is tucked, and turns over further while the pointer is on
/// it.
fn turning_sheet(s: &State, content: El, corner: Corner, t: &Tokens) -> El {
    let help = if corner.left {
        "Expand player (Ctrl+E)"
    } else {
        "Tuck player (Ctrl+E)"
    };
    let corner = Corner {
        lift: s.motion.corner_lift(),
        ..corner
    };
    let (left, right) = corner.pins();
    sheet_with_corner(content, corner, t).child(
        el().key("rail-toggle")
            .pin(left, Some(0.0), right, None)
            .size(FOLD_TARGET, FOLD_TARGET)
            .role("button")
            .label(help)
            .help(help)
            .cursor(Cursor::Pointer)
            .on_hover_change(|s: &mut State, on, tx| {
                s.corner_hovered = on;
                tx.request_poll();
            })
            .on_press(|s: &mut State| s.toggle_player()),
    )
}

/// The folded corner of a sheet.
#[derive(Clone, Copy)]
struct Corner {
    /// How much of each edge is folded over at rest.
    size: f32,
    left: bool,
    /// How far it is turned over further, which uncovers the sheet under it.
    lift: f32,
}

impl Corner {
    fn resting(size: f32, left: bool) -> Self {
        Self {
            size,
            left,
            lift: 0.0,
        }
    }

    fn pins(self) -> (Option<f32>, Option<f32>) {
        if self.left {
            (Some(0.0), None)
        } else {
            (None, Some(0.0))
        }
    }

    /// How much is folded over now.
    fn cut(self) -> f32 {
        self.size + FOLD_LIFT * self.lift
    }

    /// Mirrors points that are given for a corner on the right of something `w` wide.
    fn place(self, w: f32, points: &[[f32; 2]]) -> Vec<[f32; 2]> {
        let x = |x: f32| if self.left { w - x } else { x };
        points.iter().map(|&[px, y]| [x(px), y]).collect()
    }
}

fn sheet_with_corner(content: El, corner: Corner, t: &Tokens) -> El {
    let tk = *t;
    let (left, right) = corner.pins();
    let cut = corner.cut();
    let mut flap = el()
        .key("np-fold-corner")
        .pin(left, Some(0.0), right, None)
        .size(cut, cut)
        .shape_with(move |[w, h], _| {
            let paper = tk.fold.mix(tk.ink, 0.05 * corner.lift);
            let mut sh = Shape::new().fill(corner.place(w, &[[0.0, 0.0], [0.0, h], [w, h]]), paper);
            if tk.dark {
                let edge = corner.place(w, &[[0.0, 0.0], [w, h]]);
                sh = sh.line(edge[0], edge[1], 1.0, LineCap::Butt, tk.edge_top);
            }
            sh
        });
    if corner.lift > 0.0 {
        let shadow = tk
            .fold_shadow
            .mix(tk.fold_shadow.alpha(0.0), 1.0 - corner.lift);
        flap = flap.drop_shadow(if corner.left { 1.0 } else { -1.0 }, 1.5, 2.0, shadow);
    }

    content
        .drop_shadow(0.0, 8.0, 14.0, t.fold_shadow)
        .shape_with(move |[w, h], _| {
            let cut = cut.min(w * 0.4).min(h * 0.4);
            let poly = corner.place(w, &[[0.0, 0.0], [w - cut, 0.0], [w, cut], [w, h], [0.0, h]]);
            let mut sh = Shape::new();
            if corner.lift > 0.0 {
                let under = corner.place(w, &[[w - cut, 0.0], [w, 0.0], [w, cut]]);
                sh = sh.fill(under, tk.accent.alpha(corner.lift));
            }
            sh = sh.fill(poly.clone(), tk.paper);
            if tk.dark {
                let top = corner.place(w, &[[0.0, 0.5], [w - cut, 0.5]]);
                sh = sh
                    .stroke_with(poly, true, 1.0, LineCap::Butt, tk.edge_inner)
                    .line(top[0], top[1], 1.0, LineCap::Butt, tk.edge_top);
            }
            if corner.left {
                // The accent edge that marks the tucked rail as what is playing.
                let edge = ACCENT_EDGE;
                sh = sh.fill(
                    vec![[0.0, cut], [edge, cut - edge], [edge, h], [0.0, h]],
                    tk.accent,
                );
            }
            sh
        })
        .child(flap)
}

fn seek_state(s: &State) -> (f32, u64, u64) {
    let dur = s.duration_ms;
    let frac = match s.seek_preview {
        Some(f) => f.clamp(0.0, 1.0),
        None if dur > 0 => (s.position_ms as f64 / dur as f64).clamp(0.0, 1.0) as f32,
        None => 0.0,
    };
    let shown_pos = (frac as f64 * dur as f64).round() as u64;
    (frac, shown_pos, dur)
}

#[allow(clippy::too_many_arguments)]
pub fn transport_row(
    s: &State,
    t: &Tokens,
    play_size: f32,
    skip_icon_size: f32,
    aux_icon_size: f32,
    btn_box: f32,
    gap: f32,
) -> El {
    let shuffled = s.queue.is_shuffled();
    let repeat = s.queue.repeat();
    let repeat_icon = match repeat {
        Repeat::One => &icons::REPEAT_ONE,
        Repeat::Off | Repeat::All => &icons::REPEAT,
    };
    let repeat_help = match repeat {
        Repeat::Off => "Repeat: off",
        Repeat::All => "Repeat: all",
        Repeat::One => "Repeat: one",
    };

    row()
        .key("np-controls")
        .w_full()
        .justify_center()
        .center_y()
        .gap(gap)
        .child(transport_btn(
            "np-shuffle",
            &icons::SHUFFLE,
            aux_icon_size,
            btn_box,
            if shuffled {
                "Shuffle: on"
            } else {
                "Shuffle: off"
            },
            if shuffled { t.accent_text } else { t.muted },
            t,
            |s: &mut State| s.toggle_shuffle(),
        ))
        .child(transport_btn(
            "np-prev",
            &icons::PREV,
            skip_icon_size,
            btn_box,
            "Previous",
            t.ink,
            t,
            |s: &mut State| s.prev_track(),
        ))
        .child(play_button(s, play_size, t))
        .child(transport_btn(
            "np-next",
            &icons::NEXT,
            skip_icon_size,
            btn_box,
            "Next",
            t.ink,
            t,
            |s: &mut State| s.next_track(),
        ))
        .child(transport_btn(
            "np-repeat",
            repeat_icon,
            aux_icon_size,
            btn_box,
            repeat_help,
            if repeat == Repeat::Off {
                t.muted
            } else {
                t.accent_text
            },
            t,
            |s: &mut State| s.cycle_repeat(),
        ))
}

#[allow(clippy::too_many_arguments)]
fn transport_btn(
    key: &'static str,
    ic: &'static Icon,
    size: f32,
    btn_box: f32,
    help: &'static str,
    color: rune::Color,
    t: &Tokens,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .size(btn_box, btn_box)
        .radius(theme::CONTROL_RADIUS)
        .hover_fill(t.hover)
        .center()
        .role("button")
        .label(help)
        .help(help)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(icon(ic, size).color(color))
}

/// The song's loudness as pleats, or a plain bar until it has been measured.
fn seek_slider(s: &State, frac: f32, height: f32, t: &Tokens) -> El {
    let f = frac.clamp(0.0, 1.0);
    let slider = el()
        .key("np-seek")
        .w_full()
        .h(height)
        .role("slider")
        .label("Seek")
        .cursor(Cursor::Pointer)
        .on_drag(|s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let f = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match d.phase {
                Phase::Down | Phase::Move => s.seek_preview = Some(f),
                Phase::Up => {
                    s.seek_frac(f);
                    s.seek_preview = None;
                }
            }
        });
    match s.loudness() {
        Some(loudness) => paper::pleats(slider, loudness.clone(), f, s.motion.pleat_rise(), t),
        None => slider.child(
            row()
                .key("seek-track")
                .pin(Some(0.0), Some((height - SEEK_BAR) / 2.0), Some(0.0), None)
                .h(SEEK_BAR)
                .radius(SEEK_BAR / 2.0)
                .clip_rounded(SEEK_BAR / 2.0)
                .child(el().h(SEEK_BAR).grow(f.max(0.0001)).fill(t.accent))
                .child(el().h(SEEK_BAR).grow((1.0 - f).max(0.0001)).fill(t.line)),
        ),
    }
}

/// The paper plane, or the two bars it folds into while a song plays.
fn play_button(s: &State, size: f32, t: &Tokens) -> El {
    let help = if s.playing {
        "Pause (Space)"
    } else {
        "Play (Space)"
    };
    let button = el()
        .key("np-play")
        .size(size, size)
        .hover_brightness(1.08)
        .role("button")
        .label(help)
        .help(help)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.toggle_play());
    paper::plane(button, size - PLANE_MARGIN * 2.0, s.motion.plane_fold(), t)
}

pub fn volume_slider(
    key: &'static str,
    label: &'static str,
    volume: u8,
    t: &Tokens,
    on_drag: impl Fn(&mut State, u8, Phase) + 'static,
) -> El {
    let f = (f32::from(volume) / 100.0).clamp(0.0, 1.0);
    let track = row()
        .key("vol-track")
        .pin(Some(0.0), Some(7.0), Some(0.0), None)
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .child(
            el().key("vol-fill")
                .h(4.0)
                .grow(f.max(0.0001))
                .fill(t.accent),
        )
        .child(
            el().key("vol-rest")
                .h(4.0)
                .grow((1.0 - f).max(0.0001))
                .fill(t.line),
        );

    let knob = el()
        .key("vol-knob")
        .size(10.0, 10.0)
        .radius(5.0)
        .fill(t.paper)
        .border(2.0, t.accent);
    let knob_layer = row()
        .key("vol-knob-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center_y()
        .child(el().grow(f.max(0.0001)).h(1.0))
        .child(knob)
        .child(el().grow((1.0 - f).max(0.0001)).h(1.0));

    el().key(key)
        .grow(1.0)
        .min_w(60.0)
        .h(18.0)
        .role("slider")
        .label(label)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let f = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            on_drag(s, (f * 100.0).round() as u8, d.phase);
        })
        .child(track)
        .child(knob_layer)
}

/// Makes a click on the current song's title show it in the list, and adds its right-click menu.
fn title_link(s: &State, k: &Kit, t: &Tokens, title: El, layer: &mut Vec<El>) -> El {
    let title = title
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.show_playing_song(tx));
    title_with_menu(s, k, t, title, layer)
}

/// Adds the current song's right-click menu to its title.
fn title_with_menu(s: &State, k: &Kit, t: &Tokens, title: El, layer: &mut Vec<El>) -> El {
    let Some(track) = s.current_track.filter(|id| s.track(*id).is_some()) else {
        return title;
    };
    let title = title.on_secondary_press(menu::open_song_menu(SongMenuPlace::NowPlaying, track));
    menu::wrap_with_song_menu(s, k, t, "np-title-menu", title, layer)
}
