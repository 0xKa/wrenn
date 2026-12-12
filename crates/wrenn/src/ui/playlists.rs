//! Playlists list view and playlist detail view (showing missing entries dimmed).

use rune::{
    Align, Cursor, El, GrowthSpec, PointerPress, ScrollSpec, Shadow, Tx, col, el, icon, row, text,
};
use rune_kit::Kit;
use wrenn_core::{PlaylistId, format_duration};

use super::artists::back_button;
use super::menu;
use crate::icons;
use crate::state::{State, View};
use crate::theme::{self, Tokens};

pub fn list(s: &State, t: &Tokens) -> El {
    if s.visible_playlists.is_empty() {
        return col()
            .key("playlists-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text("No playlists").font(theme::BODY_MEDIUM).color(t.muted));
    }

    let tk = *t;
    let header_bar = row()
        .key("playlists-col-header")
        .w_full()
        .h(30.0)
        .px(20.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(
            text("PLAYLIST")
                .font(theme::HEADER_LABEL)
                .color(t.muted)
                .grow(1.0),
        )
        .child(text("SONGS").font(theme::HEADER_LABEL).color(t.muted));

    let rows = col()
        .key("playlist-rows")
        .w_full()
        .px(8.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible_playlists.len(),
            46.0,
            |s: &State, i| format!("pl{}", s.playlists[s.visible_playlists[i]].id.0).into(),
            move |s: &State, i| {
                let p = &s.playlists[s.visible_playlists[i]];
                let pid = p.id;
                let count_label = if p.track_count == 1 {
                    "1 song".to_owned()
                } else {
                    format!("{} songs", p.track_count)
                };

                row()
                    .w_full()
                    .h(46.0)
                    .px(12.0)
                    .gap(12.0)
                    .center_y()
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(tk.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.set_view(View::Playlist(pid)))
                    .child(
                        el().size(30.0, 30.0)
                            .radius(4.0)
                            .fill(tk.tab)
                            .border(1.0, tk.line)
                            .center()
                            .child(icon(&icons::PLAYLIST, 16.0).color(tk.muted)),
                    )
                    .child(
                        text(p.name.clone())
                            .font(theme::BODY_MEDIUM)
                            .color(tk.ink)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0)
                            .help_when_truncated(p.name.clone()),
                    )
                    .child(text(count_label).font(theme::MONO_SM).color(tk.muted))
            },
        );

    col()
        .key("playlists-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header_bar)
        .child(
            col()
                .key("playlists-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .py(4.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
}

pub fn detail(
    s: &State,
    pid: PlaylistId,
    k: &Kit,
    t: &Tokens,
    show_album: bool,
    small: bool,
    layer: &mut Vec<El>,
) -> El {
    let entries = s.playlist_entries.get(&pid).map_or(&[][..], Vec::as_slice);
    let playlist_name = s
        .playlist(pid)
        .map_or("Playlist".to_owned(), |p| p.name.clone());
    let total_ms: u64 = entries.iter().map(|e| e.duration_ms).sum();
    let missing_count = entries.iter().filter(|e| e.is_missing()).count();
    let missing_part = if missing_count > 0 {
        format!(" · {missing_count} missing")
    } else {
        String::new()
    };
    let meta = format!(
        "{} {} · {}{missing_part}",
        entries.len(),
        if entries.len() == 1 { "song" } else { "songs" },
        format_duration(total_ms)
    );
    let first_playable = entries.iter().find_map(|e| e.track_id);

    let mut header_row = row()
        .key("playlist-header")
        .w_full()
        .px(if small { 12.0 } else { 18.0 })
        .py(if small { 10.0 } else { 14.0 })
        .gap(if small { 10.0 } else { 14.0 })
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(back_button(
            "back-playlists",
            "Back to playlists",
            View::Playlists,
            t,
        ))
        .child(
            el().size(
                if small { 38.0 } else { 48.0 },
                if small { 38.0 } else { 48.0 },
            )
            .radius(4.0)
            .fill(t.tab)
            .border(1.0, t.line)
            .center()
            .child(icon(&icons::PLAYLIST, if small { 18.0 } else { 22.0 }).color(t.muted)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text("PLAYLIST").font(theme::HEADER_LABEL).color(t.muted))
                .child(
                    text(playlist_name.clone())
                        .font(theme::VIEW_TITLE)
                        .color(t.ink)
                        .truncate()
                        .w_full()
                        .help_when_truncated(playlist_name),
                )
                .child(
                    text(meta)
                        .font(theme::SECONDARY)
                        .color(t.muted)
                        .truncate()
                        .w_full(),
                ),
        );

    if let Some(tid) = first_playable {
        header_row = header_row.child(
            row()
                .key("playlist-play")
                .h(32.0)
                .px(14.0)
                .gap(6.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .fill(t.accent)
                .hover_brightness(1.08)
                .role("button")
                .label("Play playlist")
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.play_from_playlist(pid, tid))
                .child(icon(&icons::PLAY, 14.0).color(t.on_accent))
                .child(text("Play").font(theme::BODY_BOLD).color(t.on_accent)),
        );
    }

    let tk = *t;
    let row_h = if small { 42.0 } else { theme::ROW_HEIGHT };
    let entry_rows = col()
        .key("playlist-entry-rows")
        .w_full()
        .px(if small { 4.0 } else { 8.0 })
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible_playlist_entries.len(),
            row_h,
            move |s: &State, i| format!("ple{}-{}", pid.0, s.visible_playlist_entries[i]).into(),
            move |s: &State, i| {
                let entry_idx = s.visible_playlist_entries[i];
                let e = &s.playlist_entries[&pid][entry_idx];
                let missing = e.is_missing();
                let is_playing = e.track_id.is_some() && s.current_track == e.track_id;

                let title_color = if missing { tk.muted.alpha(0.6) } else { tk.ink };
                let meta_color = if missing { tk.muted.alpha(0.5) } else { tk.ink };

                let mut r = if small {
                    let num_cell = if is_playing {
                        row()
                            .w(20.0)
                            .center()
                            .child(icon(&icons::VOLUME, 13.0).color(tk.accent_text))
                    } else {
                        row().w(20.0).center().child(
                            text((e.position + 1).to_string())
                                .font(theme::MONO_SM)
                                .color(if missing {
                                    tk.muted.alpha(0.5)
                                } else {
                                    tk.muted
                                }),
                        )
                    };
                    let mut title_line = row().w_full().min_w(0.0).gap(6.0).center_y().child(
                        text(e.title.clone())
                            .font(if is_playing {
                                theme::BODY_BOLD
                            } else {
                                theme::BODY
                            })
                            .color(title_color)
                            .truncate()
                            .shrink()
                            .min_w(0.0)
                            .help_when_truncated(e.title.clone()),
                    );
                    if missing {
                        title_line = title_line.child(
                            el().px(4.0)
                                .py(1.0)
                                .radius(3.0)
                                .fill(tk.tab)
                                .border(1.0, tk.line)
                                .child(
                                    text("MISSING")
                                        .font(theme::MONO_TINY)
                                        .color(tk.muted.alpha(0.75)),
                                ),
                        );
                    }
                    let sub = if e.album.is_empty() {
                        e.artist.clone()
                    } else {
                        format!("{} · {}", e.artist, e.album)
                    };
                    row()
                        .w_full()
                        .h(row_h)
                        .px(12.0)
                        .gap(10.0)
                        .center_y()
                        .corners(if is_playing {
                            [0.0, 4.0, 4.0, 0.0]
                        } else {
                            [5.0; 4]
                        })
                        .child(num_cell)
                        .child(
                            col().grow(1.0).min_w(0.0).gap(1.0).child(title_line).child(
                                text(sub)
                                    .font(theme::SECONDARY_SM)
                                    .color(if missing {
                                        tk.muted.alpha(0.5)
                                    } else {
                                        tk.muted
                                    })
                                    .truncate()
                                    .w_full(),
                            ),
                        )
                        .child(
                            text(format_duration(e.duration_ms))
                                .font(theme::MONO_SM)
                                .color(if missing {
                                    tk.muted.alpha(0.5)
                                } else {
                                    tk.muted
                                }),
                        )
                } else {
                    let num_cell = if is_playing {
                        row()
                            .w(32.0)
                            .center_y()
                            .child(icon(&icons::VOLUME, 14.0).color(tk.accent_text))
                    } else {
                        row().w(32.0).center_y().child(
                            text((e.position + 1).to_string()).font(theme::MONO).color(
                                if missing {
                                    tk.muted.alpha(0.5)
                                } else {
                                    tk.muted
                                },
                            ),
                        )
                    };

                    let mut title_cell =
                        row().w(0.0).grow(2.0).min_w(0.0).gap(8.0).center_y().child(
                            text(e.title.clone())
                                .font(if is_playing {
                                    theme::BODY_BOLD
                                } else {
                                    theme::BODY
                                })
                                .color(title_color)
                                .truncate()
                                .shrink()
                                .min_w(0.0)
                                .help_when_truncated(e.title.clone()),
                        );
                    if missing {
                        title_cell = title_cell.child(
                            el().px(5.0)
                                .py(1.0)
                                .radius(3.0)
                                .fill(tk.tab)
                                .border(1.0, tk.line)
                                .child(
                                    text("MISSING")
                                        .font(theme::MONO_SM)
                                        .color(tk.muted.alpha(0.75)),
                                ),
                        );
                    }

                    let mut r_wide = row()
                        .w_full()
                        .h(theme::ROW_HEIGHT)
                        .px(12.0)
                        .gap(12.0)
                        .center_y()
                        .corners(if is_playing {
                            [0.0, 4.0, 4.0, 0.0]
                        } else {
                            [theme::CONTROL_RADIUS; 4]
                        })
                        .child(num_cell)
                        .child(title_cell)
                        .child(
                            text(e.artist.clone())
                                .font(theme::BODY)
                                .color(meta_color)
                                .truncate()
                                .w(0.0)
                                .grow(1.3)
                                .min_w(0.0),
                        );
                    if show_album {
                        r_wide = r_wide.child(
                            text(e.album.clone())
                                .font(theme::BODY)
                                .color(meta_color)
                                .truncate()
                                .w(0.0)
                                .grow(1.3)
                                .min_w(0.0),
                        );
                    }
                    r_wide.child(
                        text(format_duration(e.duration_ms))
                            .font(theme::MONO)
                            .color(if missing {
                                tk.muted.alpha(0.5)
                            } else {
                                tk.muted
                            })
                            .w(56.0)
                            .align(Align::End),
                    )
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

                if let Some(tid) = e.track_id {
                    r = r
                        .hover_fill(tk.hover)
                        .cursor(Cursor::Pointer)
                        .on_double_press(move |s: &mut State| s.play_from_playlist(pid, tid))
                        .on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
                            s.menu_track = Some(tid);
                            s.menu = Some(p);
                        });
                }
                r
            },
        );

    let list_body = col()
        .key("playlist-entries-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .py(4.0)
        .scroll(ScrollSpec::default())
        .child(entry_rows);

    let mut content = col()
        .key("playlist-detail")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header_row);

    if !small {
        let mut col_header = row()
            .key("playlist-col-header")
            .w_full()
            .h(30.0)
            .px(20.0)
            .gap(12.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(text("#").font(theme::HEADER_LABEL).color(t.muted).w(32.0))
            .child(
                text("TITLE")
                    .font(theme::HEADER_LABEL)
                    .color(t.muted)
                    .w(0.0)
                    .grow(2.0),
            )
            .child(
                text("ARTIST")
                    .font(theme::HEADER_LABEL)
                    .color(t.muted)
                    .w(0.0)
                    .grow(1.3),
            );
        if show_album {
            col_header = col_header.child(
                text("ALBUM")
                    .font(theme::HEADER_LABEL)
                    .color(t.muted)
                    .w(0.0)
                    .grow(1.3),
            );
        }
        col_header = col_header.child(
            text("TIME")
                .font(theme::HEADER_LABEL)
                .color(t.muted)
                .w(56.0)
                .align(Align::End),
        );
        content = content.child(col_header);
    }

    let content = content.child(list_body);

    menu::wrap_with_track_menu(s, k, t, content, layer)
}
