//! Playlists list view, inline creation/renaming, delete confirmation popover, and drag-reorderable
//! playlist detail view (showing missing entries dimmed).

use std::borrow::Cow;

use rune::{
    Align, Color, Cursor, El, GrowthSpec, Key, KeyEvent, PointerPress, ScrollSpec, Tx, col, el,
    icon, row, text,
};
use rune_kit::{
    Kit, Placement, Popover, ScrollBar, SortableItem, SortableList, SortableMove, TextInput,
};
use wrenn_core::{PlaylistEntry, PlaylistId, format_duration};

use super::artists::back_button;
use super::cover::{self, PRINT_GAP};
use super::{cover_dialog, menu, paper};
use crate::icons;
use crate::state::{DropTarget, State, View};
use crate::theme::{self, Tokens};

/// Playlists tab list view with "New playlist", "Import playlist", inline rename, and per-row
/// Play / Rename / Export / Delete actions.
pub fn list(s: &State, k: &Kit, t: &Tokens, small: bool) -> El {
    let pad_x = if small { 12.0 } else { 18.0 };

    let new_btn = row()
        .key("playlist-new-btn")
        .h(if small { 28.0 } else { 30.0 })
        .px(if small { 10.0 } else { 12.0 })
        .gap(6.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.accent)
        .hover_brightness(1.08)
        .role("button")
        .label("New playlist")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.start_new_playlist(tx))
        .child(icon(&icons::PLUS, 13.0).color(t.on_accent))
        .child(
            text("New playlist")
                .font(if small {
                    theme::BODY_SEMIBOLD
                } else {
                    theme::BODY_BOLD
                })
                .color(t.on_accent),
        );

    let import_label = if small { "Import" } else { "Import playlist" };
    let import_btn = row()
        .key("playlist-import-btn")
        .h(if small { 28.0 } else { 30.0 })
        .px(if small { 10.0 } else { 12.0 })
        .gap(6.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .role("button")
        .label("Import playlist")
        .help("Import .wrenn, .m3u, or .m3u8 playlist")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.request_import_playlist_dialog())
        .child(icon(&icons::IMPORT, 13.0).color(t.ink))
        .child(text(import_label).font(theme::BODY_MEDIUM).color(t.ink));

    let toolbar = row()
        .key("playlists-toolbar")
        .w_full()
        .px(pad_x)
        .py(if small { 8.0 } else { 10.0 })
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(new_btn)
        .child(import_btn)
        .child(el().grow(1.0).min_w(0.0));

    let mut root_col = col()
        .key("playlists-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar);

    if s.creating_playlist {
        let placeholder = if s.new_playlist_seed_tracks.is_empty() {
            "Playlist name"
        } else {
            "New playlist name…"
        };
        let input = TextInput::new(&s.new_playlist_edit)
            .placeholder(placeholder)
            .height(30.0)
            .label("New playlist name")
            .on_edit(|s: &mut State| &mut s.new_playlist_edit)
            .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Enter => {
                    s.commit_new_playlist();
                    tx.blur();
                    true
                }
                Key::Escape => {
                    s.cancel_new_playlist();
                    tx.blur();
                    true
                }
                _ => false,
            })
            .build(k)
            .key("new-playlist-input")
            .w_full()
            .radius(theme::CONTROL_RADIUS)
            .fill(t.tab);

        let create_row = row()
            .key("new-playlist-row")
            .w_full()
            .px(pad_x)
            .py(8.0)
            .gap(8.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(row().grow(1.0).min_w(0.0).child(input))
            .child(
                row()
                    .key("new-playlist-confirm")
                    .h(30.0)
                    .px(12.0)
                    .center_y()
                    .radius(theme::CONTROL_RADIUS)
                    .fill(t.accent)
                    .hover_brightness(1.08)
                    .role("button")
                    .label("Create playlist")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State| s.commit_new_playlist())
                    .child(text("Create").font(theme::BODY_BOLD).color(t.on_accent)),
            )
            .child(
                el().key("new-playlist-cancel")
                    .size(30.0, 30.0)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(t.hover)
                    .center()
                    .role("button")
                    .label("Cancel new playlist")
                    .help("Cancel")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State| s.cancel_new_playlist())
                    .child(icon(&icons::CLOSE, 13.0).color(t.muted)),
            );

        root_col = root_col.child(create_row);
    }

    if s.visible_playlists.is_empty() {
        let empty = col()
            .key("playlists-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(20.0)
            .center()
            .gap(6.0)
            .child(
                text(if s.search.text.trim().is_empty() {
                    "No playlists yet"
                } else {
                    "No matching playlists"
                })
                .font(theme::BODY_MEDIUM)
                .color(t.ink)
                .w_full()
                .wrap()
                .align(Align::Center),
            )
            .child(
                text("Create a new playlist or import a .wrenn or .m3u8 file.")
                    .font(theme::SECONDARY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(Align::Center),
            );
        return root_col.child(empty);
    }

    if !small {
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
            .child(
                text("SONGS")
                    .font(theme::HEADER_LABEL)
                    .color(t.muted)
                    .pr(134.0),
            );
        root_col = root_col.child(header_bar);
    }

    let tk = *t;
    let kit_clone = k.clone();
    let rows = col()
        .key("playlist-rows")
        .w_full()
        .pl(entry_inset(small))
        .pr(theme::SCROLL_BAR_GAP)
        .growth(GrowthSpec::default())
        .virtual_rows_version(s.playlists_version)
        .virtual_rows(
            s.visible_playlists.len(),
            48.0,
            |s: &State, i| format!("pl{}", s.playlists[s.visible_playlists[i]].id.0).into(),
            move |s: &State, i| {
                let p = &s.playlists[s.visible_playlists[i]];
                let pid = p.id;
                let is_renaming = s.renaming_playlist == Some(pid);
                let has_playable = s
                    .playlist_entries
                    .get(&pid)
                    .is_some_and(|list| list.iter().any(|e| e.track_id.is_some()));

                if is_renaming {
                    let input = TextInput::new(&s.rename_edit)
                        .placeholder("Playlist name")
                        .height(30.0)
                        .label("Rename playlist")
                        .on_edit(|s: &mut State| &mut s.rename_edit)
                        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                            Key::Enter => {
                                s.commit_rename_playlist();
                                tx.blur();
                                true
                            }
                            Key::Escape => {
                                s.cancel_rename_playlist();
                                tx.blur();
                                true
                            }
                            _ => false,
                        })
                        .build(&kit_clone)
                        .key("playlist-rename-input")
                        .w_full()
                        .radius(theme::CONTROL_RADIUS)
                        .fill(tk.tab);

                    return row()
                        .w_full()
                        .h(48.0)
                        .px(if small { 8.0 } else { 12.0 })
                        .gap(8.0)
                        .center_y()
                        .radius(theme::CONTROL_RADIUS)
                        .fill(tk.hover)
                        .child(
                            el().size(28.0, 28.0)
                                .radius(4.0)
                                .fill(tk.tab)
                                .border(1.0, tk.line)
                                .center()
                                .child(icon(&icons::PLAYLIST, 15.0).color(tk.accent_text)),
                        )
                        .child(row().grow(1.0).min_w(0.0).child(input))
                        .child(
                            el().key("playlist-rename-save")
                                .size(28.0, 28.0)
                                .radius(theme::CONTROL_RADIUS)
                                .fill(tk.accent)
                                .hover_brightness(1.08)
                                .center()
                                .role("button")
                                .label("Save playlist name")
                                .help("Save")
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut State| s.commit_rename_playlist())
                                .child(icon(&icons::CHECK, 13.0).color(tk.on_accent)),
                        )
                        .child(
                            el().key("playlist-rename-cancel")
                                .size(28.0, 28.0)
                                .radius(theme::CONTROL_RADIUS)
                                .hover_fill(tk.tab)
                                .center()
                                .role("button")
                                .label("Cancel rename")
                                .help("Cancel")
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut State| s.cancel_rename_playlist())
                                .child(icon(&icons::CLOSE, 13.0).color(tk.muted)),
                        );
                }

                let count_label = if small {
                    p.track_count.to_string()
                } else if p.track_count == 1 {
                    "1 song".to_owned()
                } else {
                    format!("{} songs", p.track_count)
                };

                let open_area = row()
                    .key(format!("pl-open-{}", pid.0))
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .gap(if small { 8.0 } else { 12.0 })
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.set_view(View::Playlist(pid)))
                    .child(
                        el().size(28.0, 28.0)
                            .radius(4.0)
                            .fill(tk.tab)
                            .border(1.0, tk.line)
                            .center()
                            .child(icon(&icons::PLAYLIST, 15.0).color(tk.muted)),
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
                    .child(
                        text(count_label)
                            .font(theme::MONO_SM)
                            .color(tk.muted)
                            .pr(if small { 2.0 } else { 8.0 }),
                    );

                let btn_sz = if small { 26.0 } else { 28.0 };
                let delete_key = format!("pl-delete-{}", pid.0);
                let delete_anchor = delete_key.clone();
                let is_delete_target = s
                    .delete_confirm
                    .as_ref()
                    .is_some_and(|(target_id, _)| *target_id == pid);

                let mut play_btn = el()
                    .key(format!("pl-play-{}", pid.0))
                    .size(btn_sz, btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .center()
                    .role("button")
                    .label(format!("Play {}", p.name))
                    .help("Play playlist")
                    .child(icon(&icons::PLAY, 12.0).color(if has_playable {
                        tk.ink
                    } else {
                        tk.muted.alpha(0.35)
                    }));
                if has_playable {
                    play_btn = play_btn
                        .hover_fill(tk.tab)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State| s.play_playlist(pid));
                }

                let rename_btn = el()
                    .key(format!("pl-rename-{}", pid.0))
                    .size(btn_sz, btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(tk.tab)
                    .center()
                    .role("button")
                    .label(format!("Rename {}", p.name))
                    .help("Rename")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.start_rename_playlist(pid, tx))
                    .child(icon(&icons::EDIT, 13.0).color(tk.muted));

                let export_btn = el()
                    .key(format!("pl-export-{}", pid.0))
                    .size(btn_sz, btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(tk.tab)
                    .center()
                    .role("button")
                    .label(format!("Export {}", p.name))
                    .help("Export playlist")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.request_export_playlist(pid))
                    .child(icon(&icons::EXPORT, 13.0).color(tk.muted));

                let delete_btn = el()
                    .key(delete_key)
                    .size(btn_sz, btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .fill(if is_delete_target {
                        tk.tab
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(tk.tab)
                    .center()
                    .role("button")
                    .label(format!("Delete {}", p.name))
                    .help("Delete")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        s.open_delete_confirm(pid, delete_anchor.clone());
                    })
                    .child(icon(&icons::TRASH, 13.0).color(if is_delete_target {
                        tk.danger
                    } else {
                        tk.muted
                    }));

                let actions = row()
                    .gap(2.0)
                    .center_y()
                    .child(play_btn)
                    .child(rename_btn)
                    .child(export_btn)
                    .child(delete_btn);

                row()
                    .w_full()
                    .h(48.0)
                    .px(if small { 8.0 } else { 12.0 })
                    .gap(6.0)
                    .center_y()
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(tk.hover)
                    .child(open_area)
                    .child(actions)
            },
        );

    root_col.child(
        s.keeps_scroll(
            col()
                .key("playlists-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .py(4.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .scroll_bar_styled(theme::scroll_bar(t, 0.0)),
    )
}

/// Mounts the playlist delete confirmation popover into `layer` when `s.delete_confirm` is set.
pub fn delete_popover(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) {
    let Some((pid, anchor_key)) = s.delete_confirm.as_ref() else {
        return;
    };
    let name = s
        .playlist(*pid)
        .map_or("this playlist".to_owned(), |p| p.name.clone());

    let cancel_btn = row()
        .key("playlist-delete-cancel")
        .h(30.0)
        .px(12.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .role("button")
        .label("Cancel delete")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.cancel_delete_confirm())
        .child(text("Cancel").font(theme::BODY_MEDIUM).color(t.ink));

    let confirm_btn = row()
        .key("playlist-delete-confirm")
        .h(30.0)
        .px(12.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.danger)
        .hover_brightness(1.08)
        .role("button")
        .label("Confirm delete playlist")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.confirm_delete_playlist())
        .child(text("Delete").font(theme::BODY_BOLD).color(t.on_danger));

    let body = col()
        .key("playlist-delete-body")
        .w_full()
        .gap(10.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    text(format!("Delete \"{name}\"?"))
                        .font(theme::BODY_MEDIUM)
                        .color(t.ink)
                        .w_full()
                        .wrap(),
                )
                .child(
                    text("Your audio files won't be removed from disk.")
                        .font(theme::SECONDARY)
                        .color(t.muted)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(el().grow(1.0).min_w(0.0))
                .child(cancel_btn)
                .child(confirm_btn),
        );

    let pop_w = 272.0_f32.min((win_w - 24.0).max(220.0));
    Popover::new("playlist-delete-popover")
        .anchor_key(anchor_key.clone())
        .title("Delete playlist")
        .open(true)
        .placement(Placement::BottomEnd)
        .gutter(6.0)
        .width(pop_w)
        .padding(14.0)
        .surface_fill(t.menu_bg)
        .on_close(|s: &mut State| s.cancel_delete_confirm())
        .child(body)
        .build_overlay(k, layer);
}

/// Playlist detail view with header actions (Play, Rename, Export, Delete), drag-to-reorder entries
/// (`SortableList`), right-click "Remove from playlist", and dimmed missing entries.
pub fn detail(
    s: &State,
    pid: PlaylistId,
    k: &Kit,
    t: &Tokens,
    small: bool,
    layer: &mut Vec<El>,
) -> El {
    let entries = s.playlist_entries.get(&pid).map_or(&[][..], Vec::as_slice);
    let playlist_name = s
        .playlist(pid)
        .map_or("Playlist".to_owned(), |p| p.name.clone());
    let total_ms: u64 = entries
        .iter()
        .fold(0u64, |acc, e| acc.saturating_add(e.duration_ms));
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
    let is_renaming = s.renaming_playlist == Some(pid);

    let mut header_row = row()
        .key("playlist-header")
        .w_full()
        .px(if small { 12.0 } else { 18.0 })
        .py(if small { 10.0 } else { 14.0 })
        .gap(if small { 8.0 } else { 14.0 })
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(back_button("back-playlists", View::Playlists, t));

    if !small {
        header_row = header_row.child(
            el().size(48.0, 48.0)
                .radius(4.0)
                .fill(t.tab)
                .border(1.0, t.line)
                .center()
                .child(icon(&icons::PLAYLIST, 22.0).color(t.muted)),
        );
    }

    if is_renaming {
        let input = TextInput::new(&s.rename_edit)
            .placeholder("Playlist name")
            .height(32.0)
            .label("Rename playlist")
            .on_edit(|s: &mut State| &mut s.rename_edit)
            .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Enter => {
                    s.commit_rename_playlist();
                    tx.blur();
                    true
                }
                Key::Escape => {
                    s.cancel_rename_playlist();
                    tx.blur();
                    true
                }
                _ => false,
            })
            .build(k)
            .key("playlist-rename-input")
            .w_full()
            .radius(theme::CONTROL_RADIUS)
            .fill(t.tab);

        header_row = header_row
            .child(row().grow(1.0).min_w(0.0).child(input))
            .child(
                el().key("playlist-rename-save")
                    .size(30.0, 30.0)
                    .radius(theme::CONTROL_RADIUS)
                    .fill(t.accent)
                    .hover_brightness(1.08)
                    .center()
                    .role("button")
                    .label("Save playlist name")
                    .help("Save")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State| s.commit_rename_playlist())
                    .child(icon(&icons::CHECK, 14.0).color(t.on_accent)),
            )
            .child(
                el().key("playlist-rename-cancel")
                    .size(30.0, 30.0)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(t.hover)
                    .center()
                    .role("button")
                    .label("Cancel rename")
                    .help("Cancel")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State| s.cancel_rename_playlist())
                    .child(icon(&icons::CLOSE, 14.0).color(t.muted)),
            );
    } else {
        header_row = header_row.child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text("PLAYLIST").font(theme::HEADER_LABEL).color(t.muted))
                .child(
                    text(playlist_name.clone())
                        .font(if small {
                            theme::NP_TITLE_SMALL
                        } else {
                            theme::VIEW_TITLE
                        })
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

        let icon_btn_sz = if small { 28.0 } else { 32.0 };
        let mut actions = row().gap(4.0).center_y();

        if first_playable.is_some() {
            let mut play_el = row()
                .key("playlist-play")
                .h(icon_btn_sz)
                .px(if small { 8.0 } else { 14.0 })
                .gap(6.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .fill(t.accent)
                .hover_brightness(1.08)
                .role("button")
                .label("Play playlist")
                .help("Play playlist")
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.play_playlist(pid))
                .child(icon(&icons::PLAY, 14.0).color(t.on_accent));
            if !small {
                play_el = play_el.child(text("Play").font(theme::BODY_BOLD).color(t.on_accent));
            }
            actions = actions.child(play_el);
        }

        actions = actions
            .child(
                el().key("playlist-detail-rename")
                    .size(icon_btn_sz, icon_btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(t.hover)
                    .center()
                    .role("button")
                    .label("Rename playlist")
                    .help("Rename")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.start_rename_playlist(pid, tx))
                    .child(icon(&icons::EDIT, 14.0).color(t.muted)),
            )
            .child(
                el().key("playlist-detail-export")
                    .size(icon_btn_sz, icon_btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(t.hover)
                    .center()
                    .role("button")
                    .label("Export playlist")
                    .help("Export playlist")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.request_export_playlist(pid))
                    .child(icon(&icons::EXPORT, 14.0).color(t.muted)),
            )
            .child(
                el().key("playlist-detail-delete")
                    .size(icon_btn_sz, icon_btn_sz)
                    .radius(theme::CONTROL_RADIUS)
                    .hover_fill(t.hover)
                    .center()
                    .role("button")
                    .label("Delete playlist")
                    .help("Delete playlist")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        s.open_delete_confirm(pid, "playlist-detail-delete".to_owned());
                    })
                    .child(icon(&icons::TRASH, 14.0).color(t.muted)),
            );

        header_row = header_row.child(actions);
    }

    let list_body = if entries.is_empty() {
        col()
            .key("playlist-entries-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(20.0)
            .center()
            .gap(6.0)
            .child(
                text("This playlist is empty")
                    .font(theme::BODY_MEDIUM)
                    .color(t.ink)
                    .w_full()
                    .wrap()
                    .align(Align::Center),
            )
            .child(
                text("Right-click any song and choose Add to playlist.")
                    .font(theme::SECONDARY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(Align::Center),
            )
    } else if s.search.text.trim().is_empty() {
        sortable_entries_body(s, pid, k, t, small)
    } else {
        filtered_entries_body(s, pid, t, small)
    };

    let mut content = col()
        .key("playlist-detail")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header_row);

    if !small && !entries.is_empty() {
        let col_header = row()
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
        content = content.child(
            col_header
                .child(
                    text("TIME")
                        .font(theme::HEADER_LABEL)
                        .color(t.muted)
                        .w(56.0)
                        .align(Align::End),
                )
                .child(el().w(24.0)),
        );
    }

    let content = content.child(list_body);

    menu::wrap_with_track_menu(s, k, t, content, layer)
}

/// The space between a playlist's songs.
const ENTRY_GAP: f32 = 4.0;

fn sortable_entries_body(s: &State, pid: PlaylistId, k: &Kit, t: &Tokens, small: bool) -> El {
    let tk = *t;
    let row_h = if small { 42.0 } else { theme::ROW_HEIGHT };
    let count = s.playlist_entries.get(&pid).map_or(0, Vec::len);

    let keep = s.scroll_keeper();
    let sortable = SortableList::new("playlist-entries")
        .label("Playlist songs")
        .state(&s.plsort, |s: &mut State| &mut s.plsort)
        .virtual_rows_version((pid, s.playlists_version))
        .virtual_rows(
            count,
            row_h,
            move |s: &State, i| {
                s.playlist_entry_uids
                    .get(&pid)
                    .and_then(|u| u.get(i))
                    .map(|id| Cow::Borrowed(id.as_str()))
                    .unwrap_or_else(|| Cow::Owned(format!("ple{}-{i}", pid.0)))
            },
            move |s: &State, i| {
                let e = &s.playlist_entries[&pid][i];
                let uid = s
                    .playlist_entry_uids
                    .get(&pid)
                    .and_then(|u| u.get(i))
                    .cloned()
                    .unwrap_or_else(|| format!("ple{}-{i}", pid.0));
                let title_for_a11y = e.title.clone();
                let track_id = e.track_id;
                let row_el = render_entry_row(s, pid, i, e, &uid, &tk, small, row_h);
                let mut item = SortableItem::new(uid, title_for_a11y, row_el);
                if let Some(tid) = track_id {
                    item =
                        item.on_double_press(move |s: &mut State| s.play_from_playlist(pid, tid));
                }
                item
            },
        )
        .gap(ENTRY_GAP)
        .decorate_scroll_viewport(move |list| {
            keep(list)
                .pl(paper::STRIP_ROOM + entry_inset(small))
                // Inside the scroll area, so the first row's print isn't cut off.
                .pt(4.0)
                .scroll_bar_styled(theme::scroll_bar(&tk, theme::SCROLL_BAR_GAP))
        })
        .on_move(move |s: &mut State, mv: SortableMove| {
            s.move_playlist_entry(pid, mv.from_index, mv.to_index);
        })
        .build(k);

    col()
        .key("playlist-entries-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pr(theme::SCROLL_BAR_GAP)
        .pb(4.0)
        .child(paper::with_strip_room(sortable))
}

fn filtered_entries_body(s: &State, pid: PlaylistId, t: &Tokens, small: bool) -> El {
    let tk = *t;
    let row_h = if small { 42.0 } else { theme::ROW_HEIGHT };

    let entry_rows = col()
        .key("playlist-entry-rows")
        .w_full()
        .pl(entry_inset(small))
        .pr(theme::SCROLL_BAR_GAP)
        // As in the list without a search. The playing song's print needs it.
        .gap(ENTRY_GAP)
        .growth(GrowthSpec::default())
        .virtual_rows_version((pid, s.playlists_version))
        .virtual_rows(
            s.visible_playlist_entries.len(),
            row_h,
            move |s: &State, i| format!("ple{}-{}", pid.0, s.visible_playlist_entries[i]).into(),
            move |s: &State, i| {
                let entry_idx = s.visible_playlist_entries[i];
                let e = &s.playlist_entries[&pid][entry_idx];
                let uid = format!("f{}-{}", pid.0, entry_idx);
                let mut r = render_entry_row(s, pid, entry_idx, e, &uid, &tk, small, row_h);
                if let Some(tid) = e.track_id {
                    r = r.on_double_press(move |s: &mut State| s.play_from_playlist(pid, tid));
                }
                r
            },
        );

    let scroll = s
        .keeps_scroll(
            col()
                .key("playlist-entries-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pl(paper::STRIP_ROOM)
                .py(4.0)
                .scroll(ScrollSpec::default())
                .child(entry_rows),
        )
        .scroll_bar_styled(theme::scroll_bar(t, 0.0));
    paper::with_strip_room(scroll)
}

/// The space at the left of a playlist's songs.
fn entry_inset(small: bool) -> f32 {
    if small { 4.0 } else { 8.0 }
}

#[allow(clippy::too_many_arguments)]
fn render_entry_row(
    s: &State,
    pid: PlaylistId,
    entry_idx: usize,
    e: &PlaylistEntry,
    uid: &str,
    tk: &Tokens,
    small: bool,
    row_h: f32,
) -> El {
    let missing = e.is_missing();
    let is_playing = e.track_id.is_some() && s.current_track == e.track_id;

    let title_color = if missing { tk.muted.alpha(0.6) } else { tk.ink };
    let meta_color = if missing { tk.muted.alpha(0.5) } else { tk.ink };

    let song = e.track_id.and_then(|id| s.track(id));
    let mut print = cover::row_print(s, song, is_playing, tk);
    if missing {
        print = print.opacity(0.5);
    }
    if is_playing {
        print = print.key("playing-print");
    }

    let remove_btn = el()
        .key(format!("ple-remove-{uid}"))
        .size(22.0, 22.0)
        .radius(4.0)
        .hover_fill(tk.tab)
        .center()
        .group_opacity(0.0, 1.0)
        .role("button")
        .label("Remove from playlist")
        .help("Remove from playlist")
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| s.remove_playlist_entry(pid, entry_idx))
        .child(icon(&icons::CLOSE, 12.0).color(tk.muted));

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
        row()
            .w_full()
            .h(row_h)
            .pl(12.0)
            .pr(6.0)
            .gap(8.0)
            .center_y()
            .hover_group()
            .radius(5.0)
            .child(num_cell)
            .child(print)
            .child(
                col().grow(1.0).min_w(0.0).gap(1.0).child(title_line).child(
                    text(e.artist.clone())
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
            .child(remove_btn)
    } else {
        let num_cell = if is_playing {
            row()
                .w(32.0)
                .center_y()
                .child(icon(&icons::VOLUME, 14.0).color(tk.accent_text))
        } else {
            row().w(32.0).center_y().child(
                text((e.position + 1).to_string())
                    .font(theme::MONO)
                    .color(if missing {
                        tk.muted.alpha(0.5)
                    } else {
                        tk.muted
                    }),
            )
        };

        let mut title_cell = row()
            .w(0.0)
            .grow(2.0)
            .min_w(0.0)
            .gap(PRINT_GAP)
            .center_y()
            .child(print)
            .child(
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

        let r_wide = row()
            .w_full()
            .h(theme::ROW_HEIGHT)
            .pl(12.0)
            .pr(6.0)
            .gap(12.0)
            .center_y()
            .hover_group()
            .radius(theme::CONTROL_RADIUS)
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
        r_wide
            .child(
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
            .child(remove_btn)
    };

    if is_playing {
        r = paper::lifted_strip(r, entry_inset(small), false, tk);
    }

    let tid = e.track_id;
    r = r
        // Solid, for when it is dragged over the others.
        .fill(tk.paper)
        .hover_fill(tk.hover)
        .cursor(if missing {
            Cursor::Default
        } else {
            Cursor::Pointer
        })
        .on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
            s.menu_track = tid;
            s.menu_playlist_entry = Some((pid, entry_idx));
            s.menu_playlist_sub = false;
            s.menu = Some(p);
        });
    if let Some(id) = tid {
        if s.drop_target == Some(DropTarget::Track(id)) {
            r = cover_dialog::drop_outline(r, tk);
        }
        r = cover_dialog::accept_cover_drop(r, id, DropTarget::Track(id));
    }
    r
}
