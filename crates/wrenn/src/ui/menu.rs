//! Right-click context menu shared by track rows and playlist entries.

use rune::{El, PointerPress, Tx};
use rune_kit::{Kit, MenuEntry, MenuItem, context_menu};

use wrenn_core::TrackId;

use super::cover_dialog;
use crate::state::{SongMenu, SongMenuPlace, State, View};
use crate::theme::Tokens;

/// "Show in file manager" and "Rename…". `target` closes the menu and returns the song it was opened
/// for.
fn file_items(prefix: &str, target: fn(&mut State) -> Option<TrackId>) -> [MenuItem; 2] {
    [
        MenuItem::new("Show in file manager")
            .key(format!("{prefix}-show-file"))
            .on_select_tx(move |s: &mut State, tx: &mut Tx| {
                if let Some(id) = target(s) {
                    s.show_in_file_manager(id, tx);
                }
            }),
        MenuItem::new("Rename…")
            .key(format!("{prefix}-rename"))
            .on_select_tx(move |s: &mut State, tx: &mut Tx| {
                if let Some(id) = target(s) {
                    s.open_rename_song(id, tx);
                }
            }),
    ]
}

/// Opens the menu of a song outside the lists of songs. For `on_secondary_press`.
pub fn open_song_menu(
    place: SongMenuPlace,
    track: TrackId,
) -> impl Fn(&mut State, PointerPress, &mut Tx) + Clone {
    move |s, press, _tx| {
        s.close_menu();
        s.song_menu = Some(SongMenu {
            place,
            press,
            track,
        });
    }
}

/// Wraps the now-playing title, or the queue, in the menu that [`open_song_menu`] opens.
pub fn wrap_with_song_menu(
    s: &State,
    k: &Kit,
    t: &Tokens,
    key: &'static str,
    trigger: El,
    layer: &mut Vec<El>,
) -> El {
    let in_queue = key == "queue-menu";
    let open = s
        .song_menu
        .filter(|m| matches!(m.place, SongMenuPlace::Queue(_)) == in_queue);
    let mut menu = context_menu(key, trigger, open.map(|m| m.press))
        .label("Song actions")
        .surface_fill(t.menu_bg);
    if let Some(open) = open {
        let prefix = if in_queue { "queue" } else { "np" };
        for item in file_items(prefix, |s| s.song_menu.take().map(|m| m.track)) {
            menu = menu.item(item);
        }
        if let SongMenuPlace::Queue(uid) = open.place {
            menu = menu.separator().item(
                MenuItem::new("Remove from queue")
                    .key("queue-remove")
                    .danger(true)
                    .on_select(move |s: &mut State| {
                        s.close_menu();
                        s.remove_queue_uid(uid);
                    }),
            );
        }
    }
    menu.on_close(|s: &mut State| s.song_menu = None)
        .build(k, layer)
        .w_full()
}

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
        let [show_file, rename] = file_items("ctx", take_track);
        let [set_cover, remove_cover] = cover_dialog::menu_items("ctx", has_cover, take_track);
        let previous = s
            .menu_track
            .and_then(|id| s.previous_cover_of(id))
            .map(|p| p.id);

        menu = menu
            .separator()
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
            .item(show_file)
            .separator()
            .item(rename)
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
