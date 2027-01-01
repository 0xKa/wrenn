//! Library paper sheet with the view switcher along its top edge and view routing inside.
//! Supports Desktop/Narrow (3 library views) and Small (< 680 px, `Up next` + library views).

use rune::{El, col};
use rune_kit::Kit;

use super::desk::{self, SearchLine};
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
    let (size, top) = if narrow {
        (switcher::NARROW, 6.0)
    } else {
        (switcher::DESKTOP, 8.0)
    };
    // In the narrowest windows with the player open, the string only has room for the views.
    let room = sheet_w >= size.views_width() + desk::STRING_END_W;

    let body = match &s.view {
        _ if let Some(page) = s.settings_page => {
            let buttons = (!room).then(|| desk::buttons(s, t));
            settings::sheet(s, page, k, t, false, sheet_w, buttons, layer)
        }
        View::Songs => tracks::table(s, k, t, narrow, layer),
        View::Artists => artists::list(s, t),
        View::Artist(name) => col()
            .key(artist_key(name))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(artists::artist_header(s, name, t, false))
            .child(tracks::table(s, k, t, narrow, layer)),
        View::Playlists => playlists::list(s, k, t, false),
        View::Playlist(pid) => playlists::detail(s, *pid, k, t, false, layer),
    };

    // In line with the columns of `tracks::table`.
    let line = SearchLine {
        inset: if narrow { 6.0 } else { 8.0 },
        icon_x: if narrow { 16.0 } else { 18.0 },
        text_x: if narrow { 64.0 } else { 68.0 },
        with_buttons: !room,
    };
    let body = with_search(s, k, line, body, t);
    let end = room.then(|| desk::string_end(s, size.height, size.lift, t));
    switcher::sheet(s, false, size, top, body, end, None, t).h_full()
}

/// Every artist's page has its own key, so each one starts at the top.
fn artist_key(name: &str) -> String {
    // A slash separates the keys of a path.
    format!("artist-detail-{}", name.replace('/', "-"))
}

/// Puts the search line above a view. Settings has nothing to search.
fn with_search(s: &State, k: &Kit, line: SearchLine, view: El, t: &Tokens) -> El {
    if s.settings_page.is_some() {
        return view;
    }
    col()
        .key("library-views")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(desk::search_line(s, k, line, t))
        .child(view)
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
            .child(settings::sheet(s, page, k, t, small, sheet_w, None, layer)),
        t,
    )
}

/// Small-window (< 680 px) bottom sheet with `Up next`, `Songs`, `Artists`, and `Playlists`.
pub fn small_sheet(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) -> El {
    let show_queue = s.small_show_queue && s.settings_page.is_none();
    let sheet_w = (win_w - 32.0).max(320.0);

    let body = if let Some(page) = s.settings_page {
        let buttons = Some(desk::buttons(s, t));
        settings::sheet(s, page, k, t, true, sheet_w, buttons, layer)
    } else if show_queue {
        queue::small_list(s, k, t, layer)
    } else {
        match &s.view {
            View::Songs => tracks::compact_list(s, k, t, layer),
            View::Artists => artists::list(s, t),
            View::Artist(name) => col()
                .key(artist_key(name))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(artists::artist_header(s, name, t, true))
                .child(tracks::compact_list(s, k, t, layer)),
            View::Playlists => playlists::list(s, k, t, true),
            View::Playlist(pid) => playlists::detail(s, *pid, k, t, true, layer),
        }
    };

    // In line with the rows of `tracks::compact_list`. The four views fill the string.
    let line = SearchLine {
        inset: 8.0,
        icon_x: 18.0,
        text_x: 46.0,
        with_buttons: true,
    };
    let body = with_search(s, k, line, body, t);
    // The songs of the queue are folds of their own.
    let paper = (show_queue && !s.queue.is_empty()).then_some(desk::SEARCH_LINE);
    switcher::sheet(s, true, switcher::SMALL, 6.0, body, None, paper, t).w_full()
}
