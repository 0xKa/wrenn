//! Artists list view and artist drill-down header.

use std::borrow::Cow;

use rune::{Cursor, El, GrowthSpec, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::ScrollBar;

use super::cover::cover;
use crate::history::Step;
use crate::icons;
use crate::state::{State, View, format_count};
use crate::theme::{self, Tokens};

pub fn list(s: &State, t: &Tokens) -> El {
    if s.visible_artists.is_empty() {
        let label = if s.artists.is_empty() && s.search.text.trim().is_empty() {
            "No artists yet"
        } else {
            "No matching artists"
        };
        return col()
            .key("artists-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text(label).font(theme::BODY_MEDIUM).color(t.muted));
    }

    let tk = *t;
    let header_bar = row()
        .key("artists-col-header")
        .w_full()
        .h(30.0)
        .px(20.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(
            text("ARTIST")
                .font(theme::HEADER_LABEL)
                .color(t.muted)
                .grow(1.0),
        )
        .child(text("SONGS").font(theme::HEADER_LABEL).color(t.muted));

    let rows = col()
        .key("artist-rows")
        .w_full()
        .px(8.0)
        .growth(GrowthSpec::default())
        .virtual_rows_version(s.artists_version)
        .virtual_rows(
            s.visible_artists.len(),
            42.0,
            |s: &State, i| Cow::Borrowed(s.artist_keys[s.visible_artists[i]].as_str()),
            move |s: &State, i| {
                let a = &s.artists[s.visible_artists[i]];
                let name = a.name.clone();
                let song = s.cover_song_of_artist(&a.name);
                row()
                    .w_full()
                    .h(42.0)
                    .px(12.0)
                    .gap(12.0)
                    .center_y()
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(tk.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.set_view(View::Artist(name.clone())))
                    .child(cover(
                        s,
                        song.and_then(|tr| s.album_for_track(tr.id)),
                        song.and_then(|tr| tr.cover.as_ref()),
                        28.0,
                        3.0,
                        &tk,
                    ))
                    .child(
                        text(a.name.clone())
                            .font(theme::BODY_MEDIUM)
                            .color(tk.ink)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0)
                            .help_when_truncated(a.name.clone()),
                    )
                    .child(
                        text(format_count(a.track_count as usize))
                            .font(theme::MONO_SM)
                            .color(tk.muted),
                    )
            },
        );

    col()
        .key("artists-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header_bar)
        .child(
            s.keeps_scroll(
                col()
                    .key("artists-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .py(4.0)
                    .scroll(ScrollSpec::default())
                    .child(rows),
            )
            .scroll_bar_styled(theme::scroll_bar(&tk, 0.0)),
        )
}

pub fn artist_header(s: &State, artist_name: &str, t: &Tokens, small: bool) -> El {
    let info = s.artists.iter().find(|a| a.name == artist_name);
    let track_count = info.map_or(s.visible_tracks.len() as u32, |a| a.track_count);
    let meta = format!(
        "{track_count} {}",
        if track_count == 1 { "song" } else { "songs" }
    );

    let mut title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text("ARTIST").font(theme::HEADER_LABEL).color(t.muted))
        .child(
            text(artist_name.to_owned())
                .font(theme::VIEW_TITLE)
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(artist_name.to_owned()),
        );
    if small {
        title_col = title_col.child(
            text(meta.clone())
                .font(theme::MONO_SM)
                .color(t.muted)
                .truncate()
                .w_full(),
        );
    }

    let mut header = row()
        .key("artist-header")
        .w_full()
        .px(if small { 12.0 } else { 18.0 })
        .py(if small { 10.0 } else { 14.0 })
        .gap(if small { 10.0 } else { 12.0 })
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(back_button("back-artists", View::Artists, t))
        .child(title_col);

    if !small {
        header = header.child(text(meta).font(theme::MONO_SM).color(t.muted));
    }
    header
}

/// The back button of an artist or a playlist. Without a page to go back to, it opens `fallback`.
pub fn back_button(key: &'static str, fallback: View, t: &Tokens) -> El {
    el().key(key)
        .size(30.0, 30.0)
        .radius(theme::CONTROL_RADIUS)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .center()
        .role("button")
        .label("Back")
        .help("Back (Alt+Left)")
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if !s.go(Step::Back, tx) {
                s.set_view(fallback.clone());
            }
        })
        .child(icon(&icons::CHEV_LEFT, 15.0).color(t.ink))
}
