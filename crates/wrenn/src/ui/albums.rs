//! Virtualized album cover grid and album detail header.

use std::borrow::Cow;

use rune::{Cursor, El, ScrollSpec, col, icon, row, text};
use wrenn_core::{AlbumId, format_duration};

use super::artists::back_button;
use super::cover::cover;
use crate::icons;
use crate::state::{State, View};
use crate::theme::{self, Tokens};

const TILE: f32 = 176.0;

pub fn grid(s: &State, t: &Tokens, avail_w: f32) -> El {
    if s.visible_albums.is_empty() {
        let label = if s.albums.is_empty() && s.search.text.trim().is_empty() {
            "No albums yet"
        } else {
            "No matching albums"
        };
        return col()
            .key("albums-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text(label).font(theme::BODY_MEDIUM).color(t.muted));
    }

    let compact = avail_w < 440.0;
    let pad = if compact { 14.0 } else { 24.0 };
    let gap = if compact { 12.0 } else { 22.0 };
    let tile = if compact {
        ((avail_w - pad * 2.0 - gap) / 2.0)
            .floor()
            .clamp(124.0, TILE)
    } else {
        TILE
    };

    let tk = *t;
    let grid_el = col()
        .key("album-grid")
        .w_full()
        .gap(gap)
        .virtual_rows_version(s.albums_version)
        .virtual_grid(
            s.visible_albums.len(),
            (tile, tile + 46.0),
            // Pitfall: virtual-row keys must be globally unique; album titles repeat, so use IDs.
            |s: &State, i| Cow::Borrowed(s.album_keys[s.visible_albums[i]].as_str()),
            move |s: &State, i| {
                let a = &s.albums[s.visible_albums[i]];
                let aid = a.id;
                col()
                    .w(tile)
                    .gap(5.0)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.set_view(View::Album(aid)))
                    .child(
                        cover(s, Some(aid), a.cover.as_ref(), tile, 4.0, &tk)
                            .hover_brightness(1.06),
                    )
                    .child(
                        text(a.title.clone())
                            .font(theme::BODY_MEDIUM)
                            .color(tk.ink)
                            .truncate()
                            .w(tile)
                            .help_when_truncated(a.title.clone()),
                    )
                    .child(
                        text(a.album_artist.clone())
                            .font(theme::SECONDARY)
                            .color(tk.muted)
                            .truncate()
                            .w(tile),
                    )
            },
        );

    col()
        .key("albums-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(col().key("albums-pad").w_full().padding(pad).child(grid_el))
}

pub fn album_header(s: &State, album_id: AlbumId, t: &Tokens, small: bool) -> El {
    let Some(a) = s.album(album_id) else {
        return col().key("album-header-missing");
    };
    let year_part = a.year.map_or(String::new(), |y| format!(" · {y}"));
    let tracks_word = if a.track_count == 1 { "song" } else { "songs" };
    let meta = format!(
        "{}{year_part} · {} {tracks_word} · {}",
        a.album_artist,
        a.track_count,
        format_duration(a.total_duration_ms)
    );
    let first_track = s
        .album_tracks
        .get(&album_id)
        .and_then(|v| v.first())
        .map(|&i| s.tracks[i].id);

    let mut header_row = row()
        .key("album-header")
        .w_full()
        .px(if small { 12.0 } else { 18.0 })
        .py(if small { 10.0 } else { 16.0 })
        .gap(if small { 10.0 } else { 16.0 })
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(back_button(
            "back-albums",
            "Back to albums",
            View::Albums,
            t,
        ))
        .child(cover(
            s,
            Some(a.id),
            a.cover.as_ref(),
            if small { 60.0 } else { 96.0 },
            4.0,
            t,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text("ALBUM").font(theme::HEADER_LABEL).color(t.muted))
                .child(
                    text(a.title.clone())
                        .font(theme::VIEW_TITLE)
                        .color(t.ink)
                        .truncate()
                        .w_full()
                        .help_when_truncated(a.title.clone()),
                )
                .child(
                    text(meta)
                        .font(theme::SECONDARY)
                        .color(t.muted)
                        .truncate()
                        .w_full(),
                ),
        );

    if let Some(tid) = first_track {
        header_row = header_row.child(
            row()
                .key("album-play")
                .h(32.0)
                .px(14.0)
                .gap(6.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .fill(t.accent)
                .hover_brightness(1.08)
                .role("button")
                .label("Play album")
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.play_from_visible(tid))
                .child(icon(&icons::PLAY, 14.0).color(t.on_accent))
                .child(text("Play").font(theme::BODY_BOLD).color(t.on_accent)),
        );
    }

    header_row
}
