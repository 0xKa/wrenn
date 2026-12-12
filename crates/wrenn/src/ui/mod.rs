//! Root paper-sheets desktop layout: desk header + library sheet | now-playing + queue stack.

pub mod albums;
pub mod artists;
pub mod cover;
pub mod desk;
pub mod empty;
pub mod folders;
pub mod library;
pub mod menu;
pub mod now_playing;
pub mod playlists;
pub mod queue;
pub mod tracks;

use std::path::PathBuf;

use rune::{Cx, El, Tx, col, row};
use rune_kit::{Toast, ToastRegion};

use crate::state::State;
use crate::theme;

/// Root view function passed to `AppSpec`.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = s.is_dark(cx.system_dark());
    let t = theme::tokens(dark);
    let k = theme::kit(dark);
    let (win_w, win_h) = cx.window_size();
    let mut layer: Vec<El> = Vec::new();

    // Responsive margins & right-column sizing so both 1280×800 and 1080×700 stay balanced.
    let outer_x = if win_w < 1160.0 { 24.0 } else { 36.0 };
    let col_gap = if win_w < 1160.0 { 22.0 } else { 30.0 };
    let right_w = if win_w < 1160.0 { 312.0 } else { 336.0 };
    let avail_h = (win_h - desk::HEIGHT - 24.0).max(460.0);
    let queue_min_h = 192.0;
    let np_chrome_h = 216.0;
    let cover_size = (avail_h - queue_min_h - 18.0 - np_chrome_h)
        .min(right_w - 40.0)
        .clamp(148.0, 296.0);

    let main_area = if s.tracks.is_empty() {
        empty::view(s, &t)
    } else {
        let right_col = col()
            .key("right-col")
            .w(right_w)
            .h_full()
            .min_h(0.0)
            .gap(18.0)
            .child(now_playing::sheet(s, &t, cover_size))
            .child(queue::sheet(s, &k, &t));

        row()
            .key("desk-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(outer_x)
            .pb(24.0)
            .gap(col_gap)
            .child(library::sheet(s, &k, &t, &mut layer))
            .child(right_col)
    };

    folders::popover(s, &k, &t, &mut layer);

    if let Some(notice) = &s.toast {
        let toast = Toast::new("wrenn-toast", notice.message.clone())
            .role(if notice.is_error { "alert" } else { "status" })
            .on_close(|s: &mut State| s.toast = None)
            .build(&k);
        layer.push(
            ToastRegion::new()
                .toast(toast)
                .pin(None, None, Some(outer_x), Some(24.0))
                .build(&k),
        );
    }

    let body = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(t.desk)
        .child(desk::header(s, &k, &t, outer_x))
        .child(main_area);

    // Pitfall: attach `on_drop_files` to the outer element returned by `rune_kit::root`, not the
    // inner `body`, so coordinate-less drops (`at = None`) still reach the handler via `app_root`.
    rune_kit::root(body, layer).on_drop_files(|s: &mut State, paths: &[PathBuf], _tx: &mut Tx| {
        s.handle_dropped_paths(paths);
    })
}
