//! Library paper sheet with folder tabs along its top edge and view routing inside.

use rune::{Cursor, El, Shadow, col, el, row, text};
use rune_kit::Kit;

use super::{albums, artists, playlists, tracks};
use crate::state::{State, Tab, View};
use crate::theme::{self, Tokens};

const TAB_HEIGHT: f32 = 34.0;

pub fn sheet(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let active_tab = s.view.tab();

    let body = match &s.view {
        View::Songs => tracks::table(s, k, t, layer),
        View::Artists => artists::list(s, t),
        View::Artist(name) => col()
            .key("artist-detail")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(artists::artist_header(s, name, t))
            .child(tracks::table(s, k, t, layer)),
        View::Albums => albums::grid(s, t),
        View::Album(aid) => col()
            .key("album-detail")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(albums::album_header(s, *aid, t))
            .child(tracks::table(s, k, t, layer)),
        View::Playlists => playlists::list(s, t),
        View::Playlist(pid) => playlists::detail(s, *pid, k, t, layer),
    };

    // Square off the sheet's top-left corner when the leftmost tab (Songs) is active so the
    // tab and sheet read as a single continuous piece of paper.
    let sheet_corners = [
        if active_tab == Tab::Songs {
            0.0
        } else {
            theme::SHEET_RADIUS
        },
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
        theme::SHEET_RADIUS,
    ];

    let library_sheet = theme::paper_sheet(
        col()
            .key("library-sheet")
            .pin(Some(0.0), Some(TAB_HEIGHT), Some(0.0), Some(0.0))
            .pt(8.0)
            .clip_corners(sheet_corners)
            .child(body),
        t,
    )
    .corners(sheet_corners);

    // Render the tabs row after the sheet so the active tab extends 2 px downward over the
    // sheet's top edge highlight and joins seamlessly into the paper surface.
    let tabs_row = row()
        .key("library-tabs")
        .pin(Some(0.0), Some(0.0), None, None)
        .gap(6.0)
        .child(folder_tab(
            "tab-songs",
            "Songs",
            Tab::Songs,
            active_tab == Tab::Songs,
            t,
        ))
        .child(folder_tab(
            "tab-artists",
            "Artists",
            Tab::Artists,
            active_tab == Tab::Artists,
            t,
        ))
        .child(folder_tab(
            "tab-albums",
            "Albums",
            Tab::Albums,
            active_tab == Tab::Albums,
            t,
        ))
        .child(folder_tab(
            "tab-playlists",
            "Playlists",
            Tab::Playlists,
            active_tab == Tab::Playlists,
            t,
        ));

    el().key("library-col")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(library_sheet)
        .child(tabs_row)
}

fn folder_tab(key: &'static str, label: &'static str, tab: Tab, active: bool, t: &Tokens) -> El {
    let corners = [4.0, 4.0, 0.0, 0.0];
    let mut tab_el = row()
        .key(key)
        .h(if active { TAB_HEIGHT + 2.0 } else { TAB_HEIGHT })
        .px(18.0)
        .center_y()
        .corners(corners)
        .clip_corners(corners)
        .fill(if active { t.paper } else { t.tab })
        .role("tab")
        .label(label)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| s.set_tab(tab))
        .child(
            text(label)
                .font(if active {
                    theme::TAB_ACTIVE
                } else {
                    theme::TAB
                })
                .color(if active { t.ink } else { t.muted }),
        );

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
