//! Root paper-sheets responsive layout: Desktop (≥ 1080 px), Narrow (680–1080 px push-docked rail),
//! and Small (< 680 px stacked sheets).

pub mod artists;
pub mod cover;
pub mod cover_dialog;
pub mod desk;
pub mod empty;
pub mod focus;
pub mod folders;
pub mod library;
pub mod menu;
pub mod now_playing;
pub mod paper;
pub mod playlists;
pub mod queue;
mod rename_dialog;
pub mod settings;
pub mod switcher;
pub mod tracks;

use std::path::PathBuf;

use rune::{Cursor, Curve, Cx, Easing, El, PointerButton, Transition, Tx, col, el, row, text};
use rune_kit::{Toast, ToastRegion};

use crate::history::Step;
use crate::state::State;
use crate::{swipe, theme};

/// Breakpoint below which Wrenn switches from Desktop to the Narrow push-docked rail.
pub const NARROW_MAX_W: f32 = 1080.0;
/// Breakpoint below which Wrenn switches from Narrow to the Small vertically stacked sheets.
pub const SMALL_MAX_W: f32 = 680.0;

const RAIL_TUCKED_W: f32 = 88.0;
/// What is above the queue's covers in the tucked rail, and the space below them.
const TUCKED_ABOVE_COVERS: f32 = 340.0;
/// The open rail in a narrow window.
const RAIL_NARROW_W: f32 = 264.0;

/// Responsive layout tier derived strictly from window width on every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    Desktop,
    Narrow,
    Small,
}

impl LayoutMode {
    pub fn from_width(win_w: f32) -> Self {
        if win_w < SMALL_MAX_W {
            Self::Small
        } else if win_w < NARROW_MAX_W {
            Self::Narrow
        } else {
            Self::Desktop
        }
    }
}

/// Root view function passed to `AppSpec`.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    s.ui_scale.set(cx.env().scale);
    let dark = s.is_dark(cx.system_dark());
    s.reduced_motion.set(cx.is_reduced_motion());
    let look = s.tint.look(dark);
    let (t, k) = (look.t, &look.k);
    let window = cx.window_size();
    s.full_screen.set(cx.is_full_screen());
    // The sheets slide off the desk when the big view opens.
    let (win_w, win_h) = s.focus.desk_size(window);
    let slide = |sheet: El, x: f32, y: f32| focus::slide_off(s, sheet, x * win_w, y * win_h);
    let mode = LayoutMode::from_width(win_w);
    s.layout.set(mode);
    let mut layer: Vec<El> = Vec::new();

    let outer_x = match mode {
        LayoutMode::Desktop => {
            if win_w < 1160.0 {
                24.0
            } else {
                36.0
            }
        }
        LayoutMode::Narrow => 24.0,
        LayoutMode::Small => 16.0,
    };

    let main_area = if s.loading || !s.has_library() {
        let content = match s.settings_page {
            Some(page) => {
                let small = mode == LayoutMode::Small;
                col()
                    .key("desk-body")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(outer_x)
                    .pb(if small { 16.0 } else { 24.0 })
                    .child(library::settings_sheet(
                        s,
                        page,
                        k,
                        &t,
                        small,
                        win_w - outer_x * 2.0,
                        &mut layer,
                    ))
            }
            None => empty::view(s, &t, win_w),
        };
        col()
            .key("empty-desk")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            // Nothing at all for the moment it takes to load, as the buttons move afterwards.
            .children((!s.loading).then(|| desk::empty_bar(s, outer_x, &t)))
            .child(content)
    } else {
        match mode {
            LayoutMode::Desktop | LayoutMode::Narrow => {
                let wide = mode == LayoutMode::Desktop;
                let open = s.player_open();
                let (open_w, open_pad, col_gap, bottom) = if !wide {
                    (RAIL_NARROW_W, 20.0, 18.0, 20.0)
                } else if win_w < 1160.0 {
                    (312.0, outer_x, 22.0, 24.0)
                } else {
                    (336.0, outer_x, 30.0, 24.0)
                };
                // Tucked away, it touches the edge of the window.
                let (right_w, right_pad) = if open {
                    (open_w, open_pad)
                } else {
                    (RAIL_TUCKED_W, 0.0)
                };
                let lib_w = (win_w - outer_x - right_pad - col_gap - right_w).max(280.0);
                let avail_h = win_h - desk::TOP - bottom;

                let player = match (open, wide) {
                    (true, true) => {
                        let queue_min_h = 192.0;
                        let np_chrome_h = 250.0;
                        let cover_size = (avail_h.max(460.0) - queue_min_h - 18.0 - np_chrome_h)
                            .min(right_w - 40.0)
                            .clamp(148.0, 296.0);
                        [
                            now_playing::sheet(s, k, &t, cover_size, &mut layer),
                            queue::sheet(s, k, &t, &mut layer),
                        ]
                    }
                    (true, false) => {
                        let cover_size =
                            (avail_h.max(380.0) - 176.0 - 16.0 - 175.0).clamp(110.0, 168.0);
                        [
                            now_playing::narrow_expanded(s, k, &t, cover_size, &mut layer),
                            queue::sheet(s, k, &t, &mut layer),
                        ]
                    }
                    (false, _) => {
                        let covers = ((avail_h - TUCKED_ABOVE_COVERS) / queue::PEEK_PITCH).max(3.0);
                        [
                            now_playing::tucked(s, k, &t, &mut layer),
                            queue::tucked(s, covers as usize, &t),
                        ]
                    }
                };

                let rail_anim = Curve::tween(0.20, Easing::EASE_OUT);
                let fade_in = Curve::tween(0.14, Easing::EASE_OUT);
                // The songs have their new width at once. So the open player is solid while it slides
                // off them, and turns into the strip at the edge.
                let (fade_out, enter_delay) = if open {
                    (Curve::tween(0.20, Easing::EASE_IN), 0.06)
                } else {
                    (Curve::tween(0.06, Easing::EASE_IN), 0.12)
                };
                let right_col = col()
                    .key("right-col")
                    .w(right_w)
                    .h_full()
                    .min_h(0.0)
                    .frame_motion(rail_anim)
                    .child(
                        col()
                            .key(if open { "rail-expanded" } else { "rail-tucked" })
                            .w_full()
                            .h_full()
                            .min_h(0.0)
                            // The queue hangs on the open player.
                            .gap(if open { 0.0 } else { 16.0 })
                            .transition(Transition::opacity())
                            .transition_motion(fade_in, fade_out)
                            .enter_delay(enter_delay)
                            .children(player),
                    );

                let lib_sheet = library::sheet(s, k, &t, mode, lib_w, &mut layer)
                    .frame_motion(rail_anim)
                    .hold_landing_width();

                row()
                    .key("desk-body")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .pt(desk::TOP)
                    .pl(outer_x)
                    .pr(right_pad)
                    .pb(bottom)
                    .gap(col_gap)
                    .child(slide(lib_sheet, -0.3, 0.0))
                    .child(slide(right_col, 0.2, 0.0))
            }
            LayoutMode::Small => col()
                .key("desk-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(outer_x)
                .pt(desk::TOP)
                .pb(16.0)
                .gap(12.0)
                .child(slide(
                    now_playing::small_sheet(s, k, &t, &mut layer),
                    0.0,
                    -0.3,
                ))
                .child(slide(
                    library::small_sheet(s, k, &t, win_w, &mut layer),
                    0.0,
                    0.3,
                )),
        }
    };

    folders::popover(s, k, &t, win_w, &mut layer);
    playlists::delete_popover(s, k, &t, win_w, &mut layer);
    cover_dialog::dialog(s, k, &t, win_w, &mut layer);
    rename_dialog::dialog(s, k, &t, win_w, &mut layer);

    if let Some(notice) = &s.toast {
        let toast = if notice.undo.is_some() {
            Toast::custom("wrenn-toast", undo_toast(&notice.message, &t))
        } else {
            Toast::new("wrenn-toast", notice.message.clone())
        };
        let toast = toast
            .role(if notice.is_error { "alert" } else { "status" })
            .on_close(|s: &mut State| s.toast = None)
            .build(k);
        layer.push(
            ToastRegion::new()
                .toast(toast)
                .pin(None, None, Some(outer_x), Some(20.0))
                .build(k),
        );
    }

    let mut desk = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(t.desk)
        .child(main_area)
        // It stays there, so the lists keep their places.
        .hidden(s.focus.covers_window());
    if s.focus.is_visible() {
        desk = desk.inert();
    }
    let big = s
        .focus
        .is_visible()
        .then(|| focus::view(s, k, &t, window, cx.env().scale, &mut layer));
    let body = el()
        .w_full()
        .h_full()
        .fill(t.desk)
        .child(desk)
        .children(big)
        .children(swipe::arrow(s, window.1, &t));

    // Pitfall: attach `on_drop_files` to the outer element returned by `rune_kit::root`, not the
    // inner `body`, so coordinate-less drops (`at = None`) still reach the handler via `app_root`.
    rune_kit::root(body, layer)
        .on_drop_files(|s: &mut State, paths: &[PathBuf], _tx: &mut Tx| {
            s.handle_dropped_paths(paths);
        })
        .on_button(|s: &mut State, button, tx: &mut Tx| {
            let step = match button {
                PointerButton::Back => Step::Back,
                PointerButton::Forward => Step::Forward,
                _ => return false,
            };
            s.navigate(step, tx);
            true
        })
        .on_wheel(swipe::on_wheel)
}

/// A message with an "Undo" button beside it. A long message is cut off, so the buttons always fit.
fn undo_toast(message: &str, t: &theme::Tokens) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .child(
            text(message.to_owned())
                .font(theme::BODY_SEMIBOLD)
                .color(t.ink)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .help_when_truncated(message.to_owned()),
        )
        .child(
            row()
                .key("toast-undo")
                .h(26.0)
                .px(8.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .role("button")
                .label("Undo")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.undo_from_toast())
                .child(text("Undo").font(theme::BODY_BOLD).color(t.accent_text)),
        )
}
