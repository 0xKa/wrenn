//! Virtualized track table (`rune-kit` `Table`) with sorting, keyboard nav, and context menu.

use std::borrow::Cow;

use rune::{Align, Color, El, PointerPress, Shadow, Tx, col, icon, text};
use rune_kit::{Cell, Kit, Table, TableColumn, TableStyle};
use wrenn_core::{TrackId, format_duration};

use super::menu;
use crate::icons;
use crate::state::{State, View};
use crate::theme::{self, Tokens};

pub fn table(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    if s.visible_tracks.is_empty() && !s.search.text.trim().is_empty() {
        return col()
            .key("tracks-empty-search")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .gap(6.0)
            .child(
                text("No matching songs")
                    .font(theme::BODY_MEDIUM)
                    .color(t.ink),
            )
            .child(
                text("Try a different title, artist, or album.")
                    .font(theme::SECONDARY)
                    .color(t.muted),
            );
    }

    let mut style = TableStyle::from_kit(k);
    style.row_height = theme::ROW_HEIGHT;
    style.header_height = 30.0;
    style.cell_pad = 12.0;
    style.font = theme::BODY;
    style.mono = theme::MONO;
    style.header_font = theme::HEADER_LABEL;
    style.text = t.ink;
    style.muted = t.muted;
    style.header_text = t.muted;
    style.rule = t.line;
    style.selected = t.selected;
    style.stripe = Color::TRANSPARENT;

    let tk = *t;
    let in_album = matches!(s.view, View::Album(_));

    let table_el = Table::new(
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
            .width(44.0)
            .resizable(false)
            .sortable(),
    )
    .column(
        TableColumn::new("title", "TITLE")
            .label("Title")
            .flex(2.0)
            .min(120.0)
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
        TableColumn::new("album", "ALBUM")
            .label("Album")
            .flex(1.3)
            .min(80.0)
            .sortable(),
    )
    .column(
        TableColumn::new("time", "TIME")
            .label("Time")
            .width(68.0)
            .align(Align::End)
            .resizable(false)
            .sortable(),
    )
    .cell(move |s: &State, i, col_id| {
        let tr = &s.tracks[s.visible_tracks[i]];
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
            _ => Cell::text(format_duration(tr.duration_ms)).mono().muted(),
        }
    })
    .row(move |s: &State, i, row_el: El| {
        let idx = s.visible_tracks[i];
        let tr_id = s.tracks[idx].id;
        let row_key = s.track_keys[idx].clone();
        let is_selected = s.table.is_selected(&row_key);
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
        r.on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
            if !s.table.is_selected(&row_key) {
                s.table.select(row_key.clone());
            }
            s.menu_track = Some(tr_id);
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
        .px(8.0)
        .child(table_el);

    menu::wrap_with_track_menu(s, k, t, frame, layer)
}

fn parse_track_key(key: &str) -> Option<TrackId> {
    key.strip_prefix('t')?.parse::<i64>().ok().map(TrackId)
}
