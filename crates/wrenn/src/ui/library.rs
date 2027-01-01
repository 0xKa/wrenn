//! Library paper sheet with the view switcher along its top edge and view routing inside.
//! Supports Desktop/Narrow (3 library views) and Small (< 680 px, `Up next` + library views).

use rune::{El, col};
use rune_kit::Kit;

use super::{LayoutMode, artists, playlists, queue, settings, switcher, tracks};
use crate::state::{SettingsPage, State, View};
use crate::theme::{self, Tokens};

/// Desktop and Narrow library sheet with `Songs`, `Artists`, and `Playlists`.
pub fn sheet(
    s: &State,
    k: &Kit,
    t: &Tokens,
    mode: LayoutMode,
    sheet_w: f32,
    layer: &mut Vec<El>,
) -> El {
    let narrow = mode == LayoutMode::Narrow;

    let body = match &s.view {
        _ if let Some(page) = s.settings_page => {
            settings::sheet(s, page, k, t, false, sheet_w, layer)
        }
        View::Songs => tracks::table(s, k, t, narrow, layer),
        View::Artists => artists::list(s, t),
        View::Artist(name) => col()
            .key("artist-detail")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(artists::artist_header(s, name, t, false))
            .child(tracks::table(s, k, t, narrow, layer)),
        View::Playlists => playlists::list(s, k, t, false),
        View::Playlist(pid) => playlists::detail(s, *pid, k, t, false, layer),
    };

    let (size, top) = if narrow {
        (switcher::NARROW, 6.0)
    } else {
        (switcher::DESKTOP, 8.0)
    };
    switcher::sheet(s, false, size, top, body, t).h_full()
}

/// Settings on a sheet of its own, for a library that has nothing to show yet.
pub fn settings_sheet(
    s: &State,
    page: SettingsPage,
    k: &Kit,
    t: &Tokens,
    small: bool,
    sheet_w: f32,
    layer: &mut Vec<El>,
) -> El {
    theme::paper_sheet(
        col()
            .key("library-sheet")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_rounded(theme::SHEET_RADIUS)
            .child(settings::sheet(s, page, k, t, small, sheet_w, layer)),
        t,
    )
}

/// Small-window (< 680 px) bottom sheet with `Up next`, `Songs`, `Artists`, and `Playlists`.
pub fn small_sheet(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) -> El {
    let show_queue = s.small_show_queue && s.settings_page.is_none();
    let sheet_w = (win_w - 32.0).max(320.0);

    let body = if let Some(page) = s.settings_page {
        settings::sheet(s, page, k, t, true, sheet_w, layer)
    } else if show_queue {
        queue::small_list(s, k, t, layer)
    } else {
        match &s.view {
            View::Songs => tracks::compact_list(s, k, t, layer),
            View::Artists => artists::list(s, t),
            View::Artist(name) => col()
                .key("artist-detail")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(artists::artist_header(s, name, t, true))
                .child(tracks::compact_list(s, k, t, layer)),
            View::Playlists => playlists::list(s, k, t, true),
            View::Playlist(pid) => playlists::detail(s, *pid, k, t, true, layer),
        }
    };

    switcher::sheet(s, true, switcher::SMALL, 6.0, body, t).w_full()
}
