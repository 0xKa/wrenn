//! Now-playing paper sheets across Desktop, Narrow (tucked & expanded), and Small layouts.

use rune::shape::{LineCap, Shape};
use rune::{Align, Cursor, Drag, El, Icon, Phase, Tx, col, el, icon, row, text};
use wrenn_core::{Repeat, format_duration};

use rune_kit::Kit;

use super::cover::cover;
use super::cover_dialog::now_playing_target;
use super::menu;
use crate::icons;
use crate::state::{SongMenuPlace, State, View};
use crate::theme::{self, Tokens};

const FOLD_DESKTOP: f32 = 34.0;
const FOLD_NARROW: f32 = 24.0;
const FOLD_SMALL: f32 = 22.0;

/// Desktop now-playing sheet (≥ 1080 px): big cover, metadata, seek, transport, and volume bar.
pub fn sheet(s: &State, k: &Kit, t: &Tokens, cover_size: f32, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));

    let art = row()
        .key("np-cover-wrap")
        .w_full()
        .justify_center()
        .child(now_playing_target(
            s,
            k,
            t,
            cover(
                s,
                album_id,
                current.and_then(|tr| tr.cover.as_ref()),
                cover_size,
                2.0,
                t,
            ),
            cover_size,
            layer,
        ));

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
        .child(title_with_menu(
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

    let (frac, shown_pos, dur) = seek_state(s);
    let seek_row = row()
        .key("np-seek-row")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            text(format_duration(shown_pos))
                .key("np-elapsed")
                .font(theme::MONO_SM)
                .color(t.muted)
                .w(36.0),
        )
        .child(seek_slider(frac, 12.0, t))
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_SM)
                .color(t.muted)
                .w(36.0)
                .align(Align::End),
        );

    let transport = transport_row(s, t, 40.0, 20.0, 20.0, 17.0, 32.0, 14.0);

    // Volume bar (mute toggle + slider + mono percentage).
    let effective_vol = if s.muted { 0 } else { s.volume };
    let vol_icon = if effective_vol == 0 {
        &icons::MUTE
    } else {
        &icons::VOLUME
    };
    let volume_row = row()
        .key("np-volume-row")
        .w_full()
        .pt(10.0)
        .gap(8.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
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
        );

    folded_sheet(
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
        FOLD_DESKTOP,
        t,
    )
}

/// Narrow-window expanded now-playing sheet (264 px rail): 168 px cover, tuck chevron, full seek
/// and all five transport controls.
pub fn narrow_expanded(s: &State, k: &Kit, t: &Tokens, cover_size: f32, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));

    let tuck_btn = rail_toggle_button(false, t).pin(Some(0.0), Some(0.0), None, None);

    let art = el()
        .key("np-cover-wrap")
        .w_full()
        .h(cover_size)
        .child(
            row()
                .w_full()
                .h_full()
                .justify_center()
                .child(now_playing_target(
                    s,
                    k,
                    t,
                    cover(
                        s,
                        album_id,
                        current.and_then(|tr| tr.cover.as_ref()),
                        cover_size,
                        2.0,
                        t,
                    ),
                    cover_size,
                    layer,
                )),
        )
        .child(tuck_btn);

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
        .child(title_with_menu(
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
        .child(seek_slider(frac, 11.0, t))
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0)
                .align(Align::End),
        );

    let transport = transport_row(s, t, 34.0, 16.0, 17.0, 15.0, 28.0, 10.0);

    folded_sheet(
        col()
            .key("now-playing")
            .w_full()
            .padding(16.0)
            .gap(9.0)
            .child(art)
            .child(meta)
            .child(seek_row)
            .child(transport),
        FOLD_NARROW,
        t,
    )
}

/// Narrow-window tucked peeking now-playing strip (88 px wide, flush on right edge).
pub fn narrow_tucked(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));

    let (title, artist) = match current {
        Some(tr) => (tr.title.clone(), tr.artist.clone()),
        None => ("Idle".to_owned(), "Wrenn".to_owned()),
    };

    let (frac, shown_pos, dur) = seek_state(s);
    let f = frac.clamp(0.0, 1.0);
    let progress_bar = el()
        .key("np-seek")
        .w_full()
        .h(12.0)
        .role("slider")
        .label("Seek")
        .cursor(Cursor::Pointer)
        .on_drag(|s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let frac = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match d.phase {
                Phase::Down | Phase::Move => s.seek_preview = Some(frac),
                Phase::Up => {
                    s.seek_frac(frac);
                    s.seek_preview = None;
                }
            }
        })
        .child(
            row()
                .key("seek-track")
                .pin(Some(0.0), Some(4.0), Some(0.0), None)
                .h(4.0)
                .radius(2.0)
                .clip_rounded(2.0)
                .child(el().h(4.0).grow(f.max(0.0001)).fill(t.accent))
                .child(el().h(4.0).grow((1.0 - f).max(0.0001)).fill(t.line)),
        );

    let timestamps = format!("{} / {}", format_duration(shown_pos), format_duration(dur));

    let play_icon = if s.playing {
        &icons::PAUSE
    } else {
        &icons::PLAY
    };
    let play_help = if s.playing {
        "Pause (Space)"
    } else {
        "Play (Space)"
    };
    let play_btn = el()
        .key("np-play")
        .size(36.0, 36.0)
        .radius(18.0)
        .fill(t.accent)
        .hover_brightness(1.08)
        .center()
        .role("button")
        .label(play_help)
        .help(play_help)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.toggle_play())
        .child(icon(play_icon, 16.0).color(t.on_accent));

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

    let amber_edge = el()
        .key("np-amber-edge")
        .pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w(3.0)
        .fill(t.accent);

    let peek_corners = [theme::SHEET_RADIUS, 0.0, 0.0, theme::SHEET_RADIUS];
    let inner = col()
        .w_full()
        .pl(8.0)
        .pr(6.0)
        .py(12.0)
        .gap(10.0)
        .center_y()
        .child(rail_toggle_button(true, t))
        .child(
            el().key("np-peek-cover")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.toggle_narrow_rail())
                .child(now_playing_target(
                    s,
                    k,
                    t,
                    cover(
                        s,
                        album_id,
                        current.and_then(|tr| tr.cover.as_ref()),
                        62.0,
                        2.0,
                        t,
                    ),
                    62.0,
                    layer,
                )),
        )
        .child(
            col()
                .key("np-meta")
                .w_full()
                .gap(1.0)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.toggle_narrow_rail())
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
                .child(progress_bar)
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
        .child(play_btn)
        .child(prev_next);

    theme::paper_sheet_corners(
        el().key("now-playing-peek")
            .w_full()
            .clip_corners(peek_corners)
            .child(inner)
            .child(amber_edge),
        t,
        peek_corners,
    )
}

/// Small-window (< 680 px) stacked top now-playing sheet: folded corner, 74 px cover beside
/// title/artist, full seek bar, and all five transport controls.
pub fn small_sheet(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let current = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));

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
        .child(title_with_menu(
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
        .child(now_playing_target(
            s,
            k,
            t,
            cover(
                s,
                album_id,
                current.and_then(|tr| tr.cover.as_ref()),
                74.0,
                2.0,
                t,
            ),
            74.0,
            layer,
        ))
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
        .child(seek_slider(frac, 11.0, t))
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_XS)
                .color(t.muted)
                .w(32.0)
                .align(Align::End),
        );

    let transport = transport_row(s, t, 34.0, 16.0, 18.0, 15.0, 30.0, 14.0);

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

fn rail_toggle_button(tucked: bool, t: &Tokens) -> El {
    let help = if tucked {
        "Expand player (Ctrl+E)"
    } else {
        "Tuck player (Ctrl+E)"
    };
    let ic = if tucked {
        &icons::CHEV_LEFT
    } else {
        &icons::CHEV_RIGHT
    };
    el().key("rail-toggle")
        .size(22.0, 22.0)
        .radius(5.0)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .center()
        .role("button")
        .label(help)
        .help(help)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.toggle_narrow_rail())
        .child(icon(ic, 13.0).color(t.muted))
}

fn folded_sheet(content: El, fold: f32, t: &Tokens) -> El {
    let tk = *t;
    let fold_overlay = el()
        .key("np-fold-corner")
        .pin(None, Some(0.0), Some(0.0), None)
        .size(fold, fold)
        .shape_with(move |[w, h], _| {
            let mut sh = Shape::new().fill(vec![[0.0, 0.0], [0.0, h], [w, h]], tk.fold);
            if tk.dark {
                sh = sh.line([0.0, 0.0], [w, h], 1.0, LineCap::Butt, tk.edge_top);
            }
            sh
        });

    content
        .drop_shadow(0.0, 8.0, 14.0, t.fold_shadow)
        .shape_with(move |[w, h], _| {
            let cut = fold.min(w * 0.4).min(h * 0.4);
            let poly = vec![[0.0, 0.0], [w - cut, 0.0], [w, cut], [w, h], [0.0, h]];
            let mut sh = Shape::new().fill(poly.clone(), tk.paper);
            if tk.dark {
                sh = sh
                    .stroke_with(poly, true, 1.0, LineCap::Butt, tk.edge_inner)
                    .line([0.0, 0.5], [w - cut, 0.5], 1.0, LineCap::Butt, tk.edge_top);
            }
            sh
        })
        .child(fold_overlay)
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
fn transport_row(
    s: &State,
    t: &Tokens,
    play_size: f32,
    play_icon_size: f32,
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

    let play_icon = if s.playing {
        &icons::PAUSE
    } else {
        &icons::PLAY
    };
    let play_help = if s.playing {
        "Pause (Space)"
    } else {
        "Play (Space)"
    };
    let play_btn = el()
        .key("np-play")
        .size(play_size, play_size)
        .radius(play_size * 0.5)
        .fill(t.accent)
        .hover_brightness(1.08)
        .center()
        .role("button")
        .label(play_help)
        .help(play_help)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.toggle_play())
        .child(icon(play_icon, play_icon_size).color(t.on_accent));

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
        .child(play_btn)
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

fn seek_slider(frac: f32, knob_size: f32, t: &Tokens) -> El {
    let f = frac.clamp(0.0, 1.0);
    let track = row()
        .key("seek-track")
        .pin(Some(0.0), Some(8.0), Some(0.0), None)
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .child(
            el().key("seek-fill")
                .h(4.0)
                .grow(f.max(0.0001))
                .fill(t.accent),
        )
        .child(
            el().key("seek-rest")
                .h(4.0)
                .grow((1.0 - f).max(0.0001))
                .fill(t.line),
        );

    let knob = el()
        .key("seek-knob")
        .size(knob_size, knob_size)
        .radius(knob_size * 0.5)
        .fill(t.paper)
        .border(2.0, t.accent);
    let knob_layer = row()
        .key("seek-knob-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center_y()
        .child(el().grow(f.max(0.0001)).h(1.0))
        .child(knob)
        .child(el().grow((1.0 - f).max(0.0001)).h(1.0));

    el().key("np-seek")
        .grow(1.0)
        .min_w(48.0)
        .h(20.0)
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
        })
        .child(track)
        .child(knob_layer)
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

/// Adds the current song's right-click menu to its title.
fn title_with_menu(s: &State, k: &Kit, t: &Tokens, title: El, layer: &mut Vec<El>) -> El {
    let Some(track) = s.current_track.filter(|id| s.track(*id).is_some()) else {
        return title;
    };
    let title = title.on_secondary_press(menu::open_song_menu(SongMenuPlace::NowPlaying, track));
    menu::wrap_with_song_menu(s, k, t, "np-title-menu", title, layer)
}
