//! Library paper sheet with folder tabs along its top edge and view routing inside.
//! Supports Desktop/Narrow (4 library tabs) and Small (< 680 px, `Up next` + library tabs).

use rune::{Cursor, El, Shadow, col, el, row, text};
use rune_kit::Kit;

use super::{LayoutMode, albums, artists, playlists, queue, settings, tracks};
use crate::state::{SettingsPage, State, Tab, View, format_count};
use crate::theme::{self, Tokens};

const TAB_HEIGHT_DESKTOP: f32 = 34.0;
const TAB_HEIGHT_NARROW: f32 = 32.0;
const TAB_HEIGHT_SMALL: f32 = 28.0;

/// Desktop and Narrow library sheet with `Songs`, `Artists`, `Albums`, and `Playlists` folder tabs.
pub fn sheet(
    s: &State,
    k: &Kit,
    t: &Tokens,
    mode: LayoutMode,
    show_album: bool,
    sheet_w: f32,
    layer: &mut Vec<El>,
) -> El {
    // Settings takes the place of the current view, so no tab is active.
    let active_tab = s.settings_page.is_none().then(|| s.view.tab());
    let narrow = mode == LayoutMode::Narrow;
    let tab_h = if narrow {
        TAB_HEIGHT_NARROW
    } else {
        TAB_HEIGHT_DESKTOP
    };
    let tab_px = if narrow { 15.0 } else { 18.0 };
    let tab_gap = if narrow { 5.0 } else { 6.0 };

    let body = match &s.view {
        _ if let Some(page) = s.settings_page => {
            settings::sheet(s, page, k, t, false, sheet_w, layer)
        }
        View::Songs => tracks::table(s, k, t, show_album, narrow, layer),
        View::Artists => artists::list(s, t),
        View::Artist(name) => col()
            .key("artist-detail")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(artists::artist_header(s, name, t, false))
            .child(tracks::table(s, k, t, show_album, narrow, layer)),
        View::Albums => albums::grid(s, t, sheet_w),
        View::Album(aid) => col()
            .key("album-detail")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(albums::album_header(s, *aid, t, false))
            .child(tracks::table(s, k, t, show_album, narrow, layer)),
        View::Playlists => playlists::list(s, k, t, false),
        View::Playlist(pid) => playlists::detail(s, *pid, k, t, show_album, false, layer),
    };

    // Square off the sheet's top-left corner when the leftmost tab (Songs) is active so the
    // tab and sheet read as a single continuous piece of paper.
    let sheet_corners = [
        if active_tab == Some(Tab::Songs) {
            0.0
        } else {
            theme::SHEET_RADIUS
        },
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
    ];

    let library_sheet = theme::paper_sheet_corners(
        col()
            .key("library-sheet")
            .pin(Some(0.0), Some(tab_h), Some(0.0), Some(0.0))
            .pt(if narrow { 6.0 } else { 8.0 })
            .clip_corners(sheet_corners)
            .child(body),
        t,
        sheet_corners,
    );

    // Render the tabs row after the sheet so the active tab extends 2 px downward over the
    // sheet's top edge highlight and joins seamlessly into the paper surface.
    let tabs_row = row()
        .key("library-tabs")
        .pin(Some(0.0), Some(0.0), None, None)
        .gap(tab_gap)
        .child(folder_tab(
            "tab-songs",
            "Songs",
            tab_h,
            tab_px,
            false,
            active_tab == Some(Tab::Songs),
            t,
            |s: &mut State| s.set_tab(Tab::Songs),
        ))
        .child(folder_tab(
            "tab-artists",
            "Artists",
            tab_h,
            tab_px,
            false,
            active_tab == Some(Tab::Artists),
            t,
            |s: &mut State| s.set_tab(Tab::Artists),
        ))
        .child(folder_tab(
            "tab-albums",
            "Albums",
            tab_h,
            tab_px,
            false,
            active_tab == Some(Tab::Albums),
            t,
            |s: &mut State| s.set_tab(Tab::Albums),
        ))
        .child(folder_tab(
            "tab-playlists",
            "Playlists",
            tab_h,
            tab_px,
            false,
            active_tab == Some(Tab::Playlists),
            t,
            |s: &mut State| s.set_tab(Tab::Playlists),
        ));

    el().key("library-col")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(library_sheet)
        .child(tabs_row)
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

/// Small-window (< 680 px) bottom sheet with `Up next`, `Songs`, `Albums`, and `Playlists` tabs.
pub fn small_sheet(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) -> El {
    let show_queue = s.small_show_queue && s.settings_page.is_none();
    let active_tab = s.settings_page.is_none().then(|| s.view.tab());
    let sheet_w = (win_w - 32.0).max(320.0);
    let tab_px = if win_w < 405.0 { 9.0 } else { 12.0 };
    let queue_count = queue::upcoming_display_count(s);

    let body = if let Some(page) = s.settings_page {
        settings::sheet(s, page, k, t, true, sheet_w, layer)
    } else if show_queue {
        queue::small_list(s, k, t)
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
            View::Albums => albums::grid(s, t, sheet_w),
            View::Album(aid) => col()
                .key("album-detail")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(albums::album_header(s, *aid, t, true))
                .child(tracks::compact_list(s, k, t, layer)),
            View::Playlists => playlists::list(s, k, t, true),
            View::Playlist(pid) => playlists::detail(s, *pid, k, t, false, true, layer),
        }
    };

    let sheet_corners = [
        if show_queue { 0.0 } else { theme::SHEET_RADIUS },
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
    ];

    let bottom_sheet = theme::paper_sheet_corners(
        col()
            .key("library-sheet")
            .pin(Some(0.0), Some(TAB_HEIGHT_SMALL), Some(0.0), Some(0.0))
            .pt(6.0)
            .clip_corners(sheet_corners)
            .child(body),
        t,
        sheet_corners,
    );

    let queue_tab = queue_folder_tab(queue_count, tab_px, show_queue, t);

    let tabs_row = row()
        .key("library-tabs")
        .pin(Some(0.0), Some(0.0), None, None)
        .gap(4.0)
        .child(queue_tab)
        .child(folder_tab(
            "tab-songs",
            "Songs",
            TAB_HEIGHT_SMALL,
            tab_px,
            true,
            !show_queue && active_tab == Some(Tab::Songs),
            t,
            |s: &mut State| s.set_tab(Tab::Songs),
        ))
        .child(folder_tab(
            "tab-albums",
            "Albums",
            TAB_HEIGHT_SMALL,
            tab_px,
            true,
            !show_queue && active_tab == Some(Tab::Albums),
            t,
            |s: &mut State| s.set_tab(Tab::Albums),
        ))
        .child(folder_tab(
            "tab-playlists",
            "Playlists",
            TAB_HEIGHT_SMALL,
            tab_px,
            true,
            !show_queue && active_tab == Some(Tab::Playlists),
            t,
            |s: &mut State| s.set_tab(Tab::Playlists),
        ));

    el().key("library-col")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .child(bottom_sheet)
        .child(tabs_row)
}

fn queue_folder_tab(count: usize, tab_px: f32, active: bool, t: &Tokens) -> El {
    let corners = [4.0, 4.0, 0.0, 0.0];
    let tab_el = row()
        .key("tab-queue")
        .h(if active {
            TAB_HEIGHT_SMALL + 2.0
        } else {
            TAB_HEIGHT_SMALL
        })
        .px(tab_px)
        .gap(4.0)
        .center_y()
        .corners(corners)
        .clip_corners(corners)
        .fill(if active { t.paper } else { t.tab })
        .role("tab")
        .label("Up next")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| {
            s.close_settings();
            s.small_show_queue = true;
        })
        .child(
            text("Up next ·")
                .font(if active {
                    theme::TAB_SM_ACTIVE
                } else {
                    theme::TAB_SM
                })
                .color(if active { t.ink } else { t.muted }),
        )
        .child(
            text(format_count(count))
                .key("queue-count")
                .font(theme::MONO_SM)
                .color(if active { t.ink } else { t.muted }),
        );

    decorate_tab(tab_el, active, t)
}

#[allow(clippy::too_many_arguments)]
fn folder_tab(
    key: &'static str,
    label: &'static str,
    tab_h: f32,
    tab_px: f32,
    small: bool,
    active: bool,
    t: &Tokens,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let corners = [4.0, 4.0, 0.0, 0.0];
    let font = match (small, active) {
        (true, true) => theme::TAB_SM_ACTIVE,
        (true, false) => theme::TAB_SM,
        (false, true) => theme::TAB_ACTIVE,
        (false, false) => theme::TAB,
    };
    let tab_el = row()
        .key(key)
        .h(if active { tab_h + 2.0 } else { tab_h })
        .px(tab_px)
        .center_y()
        .corners(corners)
        .clip_corners(corners)
        .fill(if active { t.paper } else { t.tab })
        .role("tab")
        .label(label)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(font)
                .color(if active { t.ink } else { t.muted }),
        );

    decorate_tab(tab_el, active, t)
}

fn decorate_tab(mut tab_el: El, active: bool, t: &Tokens) -> El {
    if active {
        // 3 px amber top stripe marking the active folder tab.
        tab_el = tab_el.box_shadow(Shadow {
            x: 0.0,
            y: 3.0,
            blur: 0.0,
            spread: 0.0,
            color: t.accent,
            inset: true,
        });
        if t.dark {
            tab_el = tab_el.border_sides([0.0, 1.0, 0.0, 1.0], t.edge_inner);
        }
    } else {
        tab_el = tab_el.hover_fill(t.hover);
    }
    tab_el
}
