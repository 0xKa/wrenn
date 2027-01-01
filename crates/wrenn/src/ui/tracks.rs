//! Virtualized track table (`rune-kit` `Table`) and compact two-line list for small windows.

use std::borrow::Cow;

use rune::{
    Align, Color, Cursor, El, GrowthSpec, Key, KeyEvent, Live, PointerPress, ScrollPos, ScrollSpec,
    Tx, col, el, icon, row, text,
};
use rune_kit::{Cell, Kit, ScrollBar, Table, TableColumn, TableStyle};
use wrenn_core::TrackId;

use super::cover::{self, PLAYING_PRINT, PRINT};
use super::{cover_dialog, menu, paper};
use crate::icons;
use crate::state::{DropTarget, State};
use crate::theme::{self, Tokens};

/// The narrowest a column can be without a minimum of its own.
const NUMBER_WIDTH: f32 = 48.0;
/// How far the playing song's print sticks out above and below its row.
const PRINT_OUT: f32 = (PLAYING_PRINT - theme::ROW_HEIGHT) / 2.0;
/// The space between a song's print and its title.
const PRINT_GAP: f32 = 10.0;

pub fn table(s: &State, k: &Kit, t: &Tokens, compact_cols: bool, layer: &mut Vec<El>) -> El {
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
    let title_x = NUMBER_WIDTH + style.cell_pad;
    let header_height = style.header_height;

    let gap = if compact_cols {
        6.0
    } else {
        theme::SCROLL_BAR_GAP
    };
    let mut table_el = Table::new(
        |s: &State| &s.table,
        |s: &mut State| &mut s.table,
        |s: &State| s.visible_tracks.len(),
        |s: &State, i| Cow::Borrowed(s.track_keys[s.visible_tracks[i]].as_str()),
    )
    .name("Tracks")
    .style(style)
    .scroll_bar_styled(theme::scroll_bar(t, gap))
    .column(
        TableColumn::new("num", "#")
            .label("Track number")
            .width(NUMBER_WIDTH)
            .resizable(false)
            .sortable(),
    )
    .column(
        TableColumn::new("title", "TITLE")
            .label("Title")
            .flex(2.0)
            .min(130.0)
            .sortable(),
    )
    .column(
        TableColumn::new("artist", "ARTIST")
            .label("Artist")
            .flex(1.3)
            .min(80.0)
            .sortable(),
    )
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
                    Cell::text((i + 1).to_string()).mono().muted()
                }
            }
            "title" => {
                // The playing song's print is larger than its row, so it lies on top of the table.
                let print = if is_playing {
                    el().size(PRINT, PRINT)
                } else {
                    cover::print(s, tr, false, &tk)
                };
                Cell::el(
                    row()
                        .shrink()
                        .min_w(0.0)
                        .gap(PRINT_GAP)
                        .center_y()
                        .child(print)
                        .child(
                            text(tr.title.clone())
                                // Per docs/design.md: the playing song has a bold name, not one in
                                // the accent color.
                                .font(if is_playing {
                                    theme::BODY_BOLD
                                } else {
                                    theme::BODY
                                })
                                .color(tk.ink)
                                .truncate()
                                .shrink()
                                .min_w(0.0)
                                .help_when_truncated(tr.title.clone()),
                        ),
                )
            }
            "artist" => Cell::text(&tr.artist),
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
            // The row shows the strip under the table.
            r = r.fill(Color::TRANSPARENT);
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
    // The scroll bar is in the gap beside the table, which clips its sides by default.
    .clip_y()
    .grow(1.0)
    .min_h(0.0);

    let playing = playing_parts(s, &mut table_el, gap, header_height, title_x, t);
    let (strip, print) = playing.unzip();
    let frame = col()
        .key("tracks-frame")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(gap)
        .children(strip)
        .child(table_el)
        .children(print);

    menu::wrap_with_track_menu(s, k, t, frame, layer)
}

/// The strip of the playing song, which lies under the table, and its print, which lies on top. Both
/// follow the table's scrolling.
///
/// They can't be in the table. It clips its rows at the sides and can't be widened without its
/// header, and it clips its cells, which are lower than the print.
fn playing_parts(
    s: &State,
    table: &mut El,
    gap: f32,
    header_height: f32,
    title_x: f32,
    t: &Tokens,
) -> Option<(El, El)> {
    let playing = *s.track_index.get(&s.current_track?)?;
    let row = s.visible_tracks.iter().position(|&i| i == playing)?;
    let top = (row as f64) * f64::from(theme::ROW_HEIGHT);
    let viewport = find_mut(table, "viewport")?;

    let offset = Live::new([0.0, -1000.0]);
    let follow = offset.clone();
    *viewport = std::mem::replace(viewport, el()).chain_scroll_offset(move |at: ScrollPos| {
        follow.set([0.0, (top - f64::from(at.offset[1])) as f32]);
    });

    let strip = el()
        .key("playing-strip")
        .pin(Some(paper::STRIP_ROOM + gap), Some(0.0), Some(0.0), None)
        .h(theme::ROW_HEIGHT)
        .live_offset(&offset);
    let selected = s.table.is_selected(&s.track_keys[playing]);
    let print = cover::print(s, &s.tracks[playing], true, t)
        .key("playing-print")
        .pin(
            Some(paper::STRIP_ROOM + gap + title_x + (PRINT - PLAYING_PRINT) / 2.0),
            // Its area starts that much higher, so the first row's print isn't cut off.
            Some(0.0),
            None,
            None,
        )
        .live_offset(&offset);
    let area = |key: &'static str, top: f32| {
        el().key(key)
            .pin(Some(-paper::STRIP_ROOM), Some(top), Some(gap), Some(0.0))
            .clip_soft(0.0)
    };
    Some((
        area("playing-strip-area", header_height)
            .child(paper::lifted_strip(strip, gap, selected, t)),
        area("playing-print-area", header_height - PRINT_OUT).child(print),
    ))
}

fn find_mut<'a>(el: &'a mut El, key: &str) -> Option<&'a mut El> {
    if el.key_ref() == Some(key) {
        return Some(el);
    }
    el.children
        .iter_mut()
        .find_map(|child| find_mut(child, key))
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
                    row().w(20.0).center().child(
                        text((i + 1).to_string())
                            .font(theme::MONO_SM)
                            .color(tk.muted),
                    )
                };

                let mut r = row()
                    .w_full()
                    .h(42.0)
                    .px(12.0)
                    .gap(10.0)
                    .center_y()
                    .radius(5.0)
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
                        // Every title starts at the same place.
                        row()
                            .size(PRINT, PRINT)
                            .center()
                            .child(cover::print(s, tr, is_playing, &tk)),
                    )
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
                                text(tr.artist.clone())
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
                    r = paper::lifted_strip(r, 4.0, is_selected, &tk);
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
        .pl(paper::STRIP_ROOM)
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
        .child(rows)
        .scroll_bar_styled(theme::scroll_bar(t, 0.0));

    menu::wrap_with_track_menu(s, k, t, paper::with_strip_room(scroll), layer)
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
            text("Try a different title or artist.")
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
