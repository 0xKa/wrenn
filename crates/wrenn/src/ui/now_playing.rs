//! Now-playing paper sheet with folded top-right corner, cover, seek bar, transport, and volume.

use rune::shape::{LineCap, Shape};
use rune::{Align, Cursor, Drag, El, Icon, Phase, Tx, col, el, icon, row, text};
use wrenn_core::{Repeat, format_duration};

use super::cover::cover;
use crate::icons;
use crate::state::State;
use crate::theme::{self, Tokens};

const FOLD: f32 = 34.0;

pub fn sheet(s: &State, t: &Tokens, cover_size: f32) -> El {
    let tk = *t;
    let current = s.current_track.and_then(|id| s.track(id));
    let album_id = s.current_track.and_then(|id| s.album_for_track(id));

    let art = row()
        .key("np-cover-wrap")
        .w_full()
        .justify_center()
        .child(cover(
            s,
            album_id,
            current.and_then(|tr| tr.cover.as_ref()),
            cover_size,
            2.0,
            t,
        ));

    let (title, subtitle) = match current {
        Some(tr) => (tr.title.clone(), format!("{} · {}", tr.artist, tr.album)),
        None => (
            "Nothing playing".to_owned(),
            "Double-click a song or press Enter".to_owned(),
        ),
    };

    let meta = col()
        .key("np-meta")
        .w_full()
        .gap(3.0)
        .child(
            text(title.clone())
                .key("np-title")
                .font(theme::NP_TITLE)
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(title),
        )
        .child(
            text(subtitle.clone())
                .key("np-subtitle")
                .font(theme::BODY)
                .color(t.muted)
                .truncate()
                .w_full()
                .help_when_truncated(subtitle),
        );

    // Seek bar with tabular mono timestamps.
    let dur = s.duration_ms;
    let frac = match s.seek_preview {
        Some(f) => f.clamp(0.0, 1.0),
        None if dur > 0 => (s.position_ms as f64 / dur as f64).clamp(0.0, 1.0) as f32,
        None => 0.0,
    };
    let shown_pos = (frac as f64 * dur as f64).round() as u64;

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
        .child(seek_slider(frac, t))
        .child(
            text(format_duration(dur))
                .key("np-duration")
                .font(theme::MONO_SM)
                .color(t.muted)
                .w(36.0)
                .align(Align::End),
        );

    // Transport controls: shuffle, prev, play/pause, next, repeat.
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
        .size(40.0, 40.0)
        .radius(20.0)
        .fill(t.accent)
        .hover_brightness(1.08)
        .center()
        .role("button")
        .label(play_help)
        .help(play_help)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.toggle_play())
        .child(icon(play_icon, 20.0).color(t.on_accent));

    let transport = row()
        .key("np-controls")
        .w_full()
        .justify_center()
        .center_y()
        .gap(14.0)
        .child(transport_btn(
            "np-shuffle",
            &icons::SHUFFLE,
            17.0,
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
            20.0,
            "Previous",
            t.ink,
            t,
            |s: &mut State| s.prev_track(),
        ))
        .child(play_btn)
        .child(transport_btn(
            "np-next",
            &icons::NEXT,
            20.0,
            "Next",
            t.ink,
            t,
            |s: &mut State| s.next_track(),
        ))
        .child(transport_btn(
            "np-repeat",
            repeat_icon,
            17.0,
            repeat_help,
            if repeat == Repeat::Off {
                t.muted
            } else {
                t.accent_text
            },
            t,
            |s: &mut State| s.cycle_repeat(),
        ));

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
        .child(volume_slider(effective_vol as f32 / 100.0, t))
        .child(
            text(format!("{effective_vol}%"))
                .key("np-vol-pct")
                .font(theme::MONO_SM)
                .color(t.muted)
                .w(34.0)
                .align(Align::End),
        );

    // Pinned fold triangle overlay at top-right so the folded corner stays crisp above content.
    let fold_overlay = el()
        .key("np-fold-corner")
        .pin(None, Some(0.0), Some(0.0), None)
        .size(FOLD, FOLD)
        .shape_with(move |[w, h], _| {
            let mut sh = Shape::new().fill(vec![[0.0, 0.0], [0.0, h], [w, h]], tk.fold);
            if tk.dark {
                sh = sh.line([0.0, 0.0], [w, h], 1.0, LineCap::Butt, tk.edge_top);
            }
            sh
        });

    col()
        .key("now-playing")
        .w_full()
        .padding(20.0)
        .gap(11.0)
        .drop_shadow(0.0, 8.0, 14.0, t.fold_shadow)
        .shape_with(move |[w, h], _| {
            let cut = FOLD.min(w * 0.4).min(h * 0.4);
            let poly = vec![[0.0, 0.0], [w - cut, 0.0], [w, cut], [w, h], [0.0, h]];
            let mut sh = Shape::new().fill(poly.clone(), tk.paper);
            if tk.dark {
                sh = sh
                    .stroke_with(poly, true, 1.0, LineCap::Butt, tk.edge_inner)
                    .line([0.0, 0.5], [w - cut, 0.5], 1.0, LineCap::Butt, tk.edge_top);
            }
            sh
        })
        .child(art)
        .child(meta)
        .child(seek_row)
        .child(transport)
        .child(volume_row)
        .child(fold_overlay)
}

fn transport_btn(
    key: &'static str,
    ic: &'static Icon,
    size: f32,
    help: &'static str,
    color: rune::Color,
    t: &Tokens,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .size(32.0, 32.0)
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

fn seek_slider(frac: f32, t: &Tokens) -> El {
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
        .size(12.0, 12.0)
        .radius(6.0)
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
        .min_w(60.0)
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

fn volume_slider(frac: f32, t: &Tokens) -> El {
    let f = frac.clamp(0.0, 1.0);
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

    el().key("np-volume")
        .grow(1.0)
        .min_w(60.0)
        .h(18.0)
        .role("slider")
        .label("Volume")
        .cursor(Cursor::Pointer)
        .on_drag(|s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let f = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let vol = (f * 100.0).round() as u8;
            if matches!(d.phase, Phase::Down | Phase::Move | Phase::Up) {
                s.set_volume(vol);
            }
        })
        .child(track)
        .child(knob_layer)
}
