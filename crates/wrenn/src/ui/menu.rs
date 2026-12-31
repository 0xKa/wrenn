//! Right-click context menu shared by track rows and playlist entries.

use rune::{El, Tx};
use rune_kit::{Kit, MenuEntry, MenuItem, context_menu};

use super::cover_dialog;
use crate::state::{State, View};
use crate::theme::Tokens;

/// Wraps `trigger` in the track context menu, lifting its surface and preserving flex growth.
pub fn wrap_with_track_menu(
    s: &State,
    k: &Kit,
    t: &Tokens,
    trigger: El,
    layer: &mut Vec<El>,
) -> El {
    // Pitfall: kit menu items do not close the menu automatically (`on_close` only fires on dismissal).
    let take_track = |s: &mut State| {
        let tid = s.menu_track;
        s.close_menu();
        tid
    };

    let has_track = s.menu_track.is_some();
    let playlist_entry = s.menu_playlist_entry;

    let mut menu = context_menu("track-menu", trigger, s.menu)
        .label("Track actions")
        // Pitfall: kit context menus paint with `layer_01`, matching the paper sheet; lift explicitly.
        .surface_fill(t.menu_bg);

    if has_track {
        // Build "Add to playlist" submenu entries: existing playlists + "New playlist…".
        let mut sub_entries: Vec<MenuEntry> = s
            .playlists
            .iter()
            .map(|pl| {
                let pid = pl.id;
                MenuEntry::item(
                    MenuItem::new(pl.name.clone())
                        .key(format!("ctx-add-pl-{}", pid.0))
                        .on_select(move |s: &mut State| {
                            if let Some(tid) = take_track(s) {
                                s.add_track_to_playlist(pid, tid);
                            }
                        }),
                )
            })
            .collect();
        if !sub_entries.is_empty() {
            sub_entries.push(MenuEntry::Separator);
        }
        sub_entries.push(MenuEntry::item(
            MenuItem::new("New playlist…")
                .key("ctx-add-pl-new")
                .on_select_tx(move |s: &mut State, tx: &mut Tx| {
                    if let Some(tid) = take_track(s) {
                        s.start_new_playlist_with_track(tid, tx);
                    }
                }),
        ));

        menu = menu
            .item(
                MenuItem::new("Play")
                    .key("ctx-play")
                    .on_select(move |s: &mut State| {
                        if let Some(id) = take_track(s) {
                            match s.view {
                                View::Playlist(pid) => s.play_from_playlist(pid, id),
                                _ => s.play_from_visible(id),
                            }
                        }
                    }),
            )
            .item(MenuItem::new("Play next").key("ctx-play-next").on_select(
                move |s: &mut State| {
                    if let Some(id) = take_track(s) {
                        s.play_next(id);
                    }
                },
            ))
            .item(
                MenuItem::new("Add to queue")
                    .key("ctx-add-queue")
                    .on_select(move |s: &mut State| {
                        if let Some(id) = take_track(s) {
                            s.add_to_queue(id);
                        }
                    }),
            )
            .separator()
            .item(
                MenuItem::new("Add to playlist")
                    .key("ctx-add-playlist")
                    .submenu(sub_entries, s.menu_playlist_sub)
                    .on_submenu(|s: &mut State, open| {
                        s.menu_playlist_sub = open;
                    }),
            );

        if let Some((pid, pos)) = playlist_entry {
            menu = menu.item(
                MenuItem::new("Remove from playlist")
                    .key("ctx-remove-from-playlist")
                    .danger(true)
                    .on_select(move |s: &mut State| {
                        s.close_menu();
                        s.remove_playlist_entry(pid, pos);
                    }),
            );
        }

        let has_cover = s
            .menu_track
            .and_then(|id| s.track(id))
            .is_some_and(|tr| tr.cover.is_some());
        let [set_cover, remove_cover] = cover_dialog::menu_items("ctx", has_cover, take_track);
        let previous = s
            .menu_track
            .and_then(|id| s.previous_cover_of(id))
            .map(|p| p.id);

        menu = menu
            .separator()
            .item(MenuItem::new("Go to album").key("ctx-go-album").on_select(
                move |s: &mut State| {
                    if let Some(id) = take_track(s)
                        && let Some(aid) = s.album_for_track(id)
                    {
                        s.set_view(View::Album(aid));
                    }
                },
            ))
            .item(
                MenuItem::new("Go to artist")
                    .key("ctx-go-artist")
                    .on_select(move |s: &mut State| {
                        if let Some(id) = take_track(s)
                            && let Some(tr) = s.track(id)
                        {
                            let artist = tr.artist.clone();
                            s.set_view(View::Artist(artist));
                        }
                    }),
            )
            .separator()
            .item(set_cover);
        if let Some(id) = previous {
            menu = menu.item(
                MenuItem::new("Restore previous cover…")
                    .key("ctx-restore-cover")
                    .on_select(move |s: &mut State| {
                        s.close_menu();
                        s.request_restore_cover(id);
                    }),
            );
        }
        menu = menu.item(remove_cover);
    } else if let Some((pid, pos)) = playlist_entry {
        menu = menu.item(
            MenuItem::new("Remove from playlist")
                .key("ctx-remove-from-playlist")
                .danger(true)
                .on_select(move |s: &mut State| {
                    s.close_menu();
                    s.remove_playlist_entry(pid, pos);
                }),
        );
    }

    menu.on_close(|s: &mut State| s.close_menu())
        .build(k, layer)
        // Pitfall: context_menu wraps its trigger in a box that must grow to fill the library sheet.
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}
