//! Virtualized track table (`rune-kit` `Table`) and compact two-line list for small windows.

use std::borrow::Cow;

use rune::{
    Align, Color, Cursor, El, GrowthSpec, Key, KeyEvent, PointerPress, ScrollSpec, Shadow, Tx, col,
    icon, row, text,
};
use rune_kit::{Cell, Kit, Table, TableColumn, TableStyle};
use wrenn_core::TrackId;

use super::{cover_dialog, menu};
use crate::icons;
use crate::state::{DropTarget, State, View};
use crate::theme::{self, Tokens};

pub fn table(
    s: &State,
    k: &Kit,
    t: &Tokens,
    show_album: bool,
    compact_cols: bool,
    layer: &mut Vec<El>,
) -> El {
    if s.tracks.is_empty() {
        return super::empty::inline_prompt(s, t);
    }
    if s.visible_tracks.is_empty() && !s.search.text.trim().is_empty() {
        return empty_search(t);
    }

    let mut style = TableStyle::from_kit(k);
    style.row_height = theme::ROW_HEIGHT;
    style.header_height = if compact_cols { 28.0 } else { 30.0 };
    style.cell_pad = if compact_cols { 10.0 } else { 12.0 };
    style.font = theme::BODY;
    style.mono = theme::MONO;
    style.header_font = if compact_cols {
        theme::HEADER_LABEL_SM
    } else {
        theme::HEADER_LABEL
    };
    style.text = t.ink;
    style.muted = t.muted;
    style.header_text = t.muted;
    style.rule = t.line;
    style.selected = t.selected;
    style.stripe = Color::TRANSPARENT;

    let tk = *t;
    let in_album = matches!(s.view, View::Album(_));

    let mut builder = Table::new(
        |s: &State| &s.table,
        |s: &mut State| &mut s.table,
        |s: &State| s.visible_tracks.len(),
        |s: &State, i| Cow::Borrowed(s.track_keys[s.visible_tracks[i]].as_str()),
    )
    .name("Tracks")
    .style(style)
    .column(
        TableColumn::new("num", "#")
            .label("Track number")
            .width(if compact_cols { 36.0 } else { 44.0 })
            .resizable(false)
            .sortable(),
    )
    .column(
        TableColumn::new("title", "TITLE")
            .label("Title")
            .flex(2.0)
            .min(110.0)
            .sortable(),
    )
    .column(
        TableColumn::new("artist", "ARTIST")
            .label("Artist")
            .flex(1.3)
            .min(80.0)
            .sortable(),
    );

    if show_album {
        builder = builder.column(
            TableColumn::new("album", "ALBUM")
                .label("Album")
                .flex(1.3)
                .min(80.0)
                .sortable(),
        );
    }

    let table_el = builder
        .column(
            TableColumn::new("time", "TIME")
                .label("Time")
                .width(if compact_cols { 56.0 } else { 68.0 })
                .align(Align::End)
                .resizable(false)
                .sortable(),
        )
        .cell(move |s: &State, i, col_id| {
            let idx = s.visible_tracks[i];
            let tr = &s.tracks[idx];
            let is_playing = s.current_track == Some(tr.id);
            match col_id {
                "num" => {
                    if is_playing {
                        Cell::el(icon(&icons::VOLUME, 14.0).color(tk.accent_text))
                    } else {
                        let n = if in_album {
                            tr.track_no.unwrap_or((i + 1) as u32)
                        } else {
                            (i + 1) as u32
                        };
                        Cell::text(n.to_string()).mono().muted()
                    }
                }
                "title" => {
                    if is_playing {
                        // Per docs/design.md: playing row uses bold primary ink in both themes
                        // (no amber body text in light mode).
                        Cell::el(
                            text(tr.title.clone())
                                .font(theme::BODY_BOLD)
                                .color(tk.ink)
                                .truncate()
                                .shrink()
                                .min_w(0.0)
                                .help_when_truncated(tr.title.clone()),
                        )
                    } else {
                        Cell::text(&tr.title)
                    }
                }
                "artist" => Cell::text(&tr.artist),
                "album" => Cell::text(&tr.album),
                _ => Cell::text(&s.track_durations[idx]).mono().muted(),
            }
        })
        .row(move |s: &State, i, row_el: El| {
            let idx = s.visible_tracks[i];
            let tr_id = s.tracks[idx].id;
            let is_selected = s.table.is_selected(&s.track_keys[idx]);
            let is_playing = s.current_track == Some(tr_id);

            // Pitfall: override kit table hover color (stripe.mix(selected, 0.5)) with Wrenn's hover token.
            let mut r = if is_selected {
                row_el
            } else {
                row_el.hover(tk.hover)
            };
            if is_playing {
                r = r.box_shadow(Shadow {
                    x: 3.0,
                    y: 0.0,
                    blur: 0.0,
                    spread: 0.0,
                    color: tk.accent,
                    inset: true,
                });
            }
            if s.drop_target == Some(DropTarget::Track(tr_id)) {
                r = cover_dialog::drop_outline(r, &tk);
            }
            r = cover_dialog::accept_cover_drop(r, tr_id, DropTarget::Track(tr_id));
            r.on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
                if let Some(&tidx) = s.track_index.get(&tr_id) {
                    let row_key = &s.track_keys[tidx];
                    if !s.table.is_selected(row_key) {
                        s.table.select(row_key.clone());
                    }
                }
                s.menu_track = Some(tr_id);
                s.menu_playlist_entry = None;
                s.menu_playlist_sub = false;
                s.menu = Some(p);
            })
        })
        .on_sort(|s: &mut State, col_id: &str, dir, _tx: &mut Tx| {
            s.set_sort(col_id.to_owned(), dir);
        })
        .on_open(|s: &mut State, key: &str, _tx: &mut Tx| {
            if let Some(id) = parse_track_key(key) {
                s.play_from_visible(id);
            }
        })
        .build(s, k)
        .grow(1.0)
        .min_h(0.0);

    let frame = col()
        .key("tracks-frame")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(if compact_cols { 6.0 } else { 8.0 })
        .child(table_el);

    menu::wrap_with_track_menu(s, k, t, frame, layer)
}

/// Compact two-line virtualized track list used in small windows (< 680 px).
/// Shares `s.table` selection so resizing across breakpoints preserves the selected track.
pub fn compact_list(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    if s.tracks.is_empty() {
        return super::empty::inline_prompt(s, t);
    }
    if s.visible_tracks.is_empty() && !s.search.text.trim().is_empty() {
        return empty_search(t);
    }

    let tk = *t;
    let in_album = matches!(s.view, View::Album(_));

    let rows = col()
        .key("tracks-compact-rows")
        .w_full()
        .px(4.0)
        .growth(GrowthSpec::default())
        .virtual_rows_version(s.tracks_version)
        .virtual_rows(
            s.visible_tracks.len(),
            42.0,
            |s: &State, i| Cow::Borrowed(s.track_keys[s.visible_tracks[i]].as_str()),
            move |s: &State, i| {
                let idx = s.visible_tracks[i];
                let tr = &s.tracks[idx];
                let tr_id = tr.id;
                let is_selected = s.table.is_selected(&s.track_keys[idx]);
                let is_playing = s.current_track == Some(tr_id);

                let num_cell = if is_playing {
                    row()
                        .w(20.0)
                        .center()
                        .child(icon(&icons::VOLUME, 13.0).color(tk.accent_text))
                } else {
                    let n = if in_album {
                        tr.track_no.unwrap_or((i + 1) as u32)
                    } else {
                        (i + 1) as u32
                    };
                    row()
                        .w(20.0)
                        .center()
                        .child(text(n.to_string()).font(theme::MONO_SM).color(tk.muted))
                };

                let subtitle = if tr.album.is_empty() {
                    tr.artist.clone()
                } else {
                    format!("{} · {}", tr.artist, tr.album)
                };

                let mut r = row()
                    .w_full()
                    .h(42.0)
                    .px(12.0)
                    .gap(10.0)
                    .center_y()
                    .corners(if is_playing {
                        [0.0, 4.0, 4.0, 0.0]
                    } else {
                        [5.0; 4]
                    })
                    .fill(if is_selected {
                        tk.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if is_selected { tk.selected } else { tk.hover })
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        if let Some(&tidx) = s.track_index.get(&tr_id) {
                            s.table.select(s.track_keys[tidx].clone());
                        }
                    })
                    .on_double_press(move |s: &mut State| {
                        s.play_from_visible(tr_id);
                    })
                    .on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
                        if let Some(&tidx) = s.track_index.get(&tr_id) {
                            let key = &s.track_keys[tidx];
                            if !s.table.is_selected(key) {
                                s.table.select(key.clone());
                            }
                        }
                        s.menu_track = Some(tr_id);
                        s.menu_playlist_entry = None;
                        s.menu_playlist_sub = false;
                        s.menu = Some(p);
                    })
                    .child(num_cell)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(tr.title.clone())
                                    .font(if is_playing {
                                        theme::BODY_BOLD
                                    } else {
                                        theme::BODY
                                    })
                                    .color(tk.ink)
                                    .truncate()
                                    .w_full()
                                    .help_when_truncated(tr.title.clone()),
                            )
                            .child(
                                text(subtitle)
                                    .font(theme::SECONDARY_SM)
                                    .color(tk.muted)
                                    .truncate()
                                    .w_full(),
                            ),
                    )
                    .child(
                        text(s.track_durations[idx].as_str())
                            .font(theme::MONO_SM)
                            .color(tk.muted),
                    );

                if is_playing {
                    r = r.box_shadow(Shadow {
                        x: 3.0,
                        y: 0.0,
                        blur: 0.0,
                        spread: 0.0,
                        color: tk.accent,
                        inset: true,
                    });
                }
                if s.drop_target == Some(DropTarget::Track(tr_id)) {
                    r = cover_dialog::drop_outline(r, &tk);
                }
                cover_dialog::accept_cover_drop(r, tr_id, DropTarget::Track(tr_id))
            },
        );

    let scroll = col()
        .key("tracks-compact-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .py(4.0)
        .focusable(true)
        .on_key(|s: &mut State, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Enter {
                let id = s.table.selected().next().and_then(parse_track_key);
                if let Some(id) = id {
                    s.play_from_visible(id);
                    return true;
                }
            }
            false
        })
        .scroll(ScrollSpec::default())
        .child(rows);

    menu::wrap_with_track_menu(s, k, t, scroll, layer)
}

fn empty_search(t: &Tokens) -> El {
    col()
        .key("tracks-empty-search")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(16.0)
        .center()
        .gap(6.0)
        .child(
            text("No matching songs")
                .font(theme::BODY_MEDIUM)
                .color(t.ink)
                .w_full()
                .wrap()
                .align(Align::Center),
        )
        .child(
            text("Try a different title, artist, or album.")
                .font(theme::SECONDARY)
                .color(t.muted)
                .w_full()
                .wrap()
                .align(Align::Center),
        )
}

fn parse_track_key(key: &str) -> Option<TrackId> {
    key.strip_prefix('t')?.parse::<i64>().ok().map(TrackId)
}
