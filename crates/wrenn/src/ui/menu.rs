//! Right-click context menu shared by track rows and playlist entries.

use rune::El;
use rune_kit::{Kit, MenuItem, context_menu};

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
        s.menu = None;
        s.menu_track.take()
    };

    context_menu("track-menu", trigger, s.menu)
        .label("Track actions")
        // Pitfall: kit context menus paint with `layer_01`, matching the paper sheet; lift explicitly.
        .surface_fill(t.menu_bg)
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
        .item(
            MenuItem::new("Play next")
                .key("ctx-play-next")
                .on_select(move |s: &mut State| {
                    if let Some(id) = take_track(s) {
                        s.play_next(id);
                    }
                }),
        )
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
            MenuItem::new("Go to album")
                .key("ctx-go-album")
                .on_select(move |s: &mut State| {
                    if let Some(id) = take_track(s)
                        && let Some(aid) = s.album_for_track(id)
                    {
                        s.set_view(View::Album(aid));
                    }
                }),
        )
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
        .on_close(|s: &mut State| {
            s.menu = None;
            s.menu_track = None;
        })
        .build(k, layer)
        // Pitfall: context_menu wraps its trigger in a box that must grow to fill the library sheet.
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}
