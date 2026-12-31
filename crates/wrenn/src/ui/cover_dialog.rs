//! "Set cover", "Restore previous cover" and "Remove cover" dialogs, and the now-playing cover's context menu.

use std::borrow::Cow;

use rune::{
    Cursor, Drag, El, Key, KeyEvent, Phase, PixelsWrap, PointerPress, SurfaceFit, Tx, col, el, row,
    text,
};
use rune_kit::{Dialog, Kit, MenuItem, SegmentedControl, context_menu};
use wrenn_core::{CoverId, SUPPORTED_COVER_EXTENSIONS, Track, is_supported_cover_path};

use super::cover::cover;
use crate::state::{CoverDialog, DropTarget, SetCover, State, format_days};
use crate::theme::{self, Tokens};

const DIALOG_W: f32 = 380.0;
const ART_RADIUS: f32 = 3.0;
/// How far one arrow-key press moves the crop, as a fraction of its full range.
const CROP_KEY_STEP: f32 = 0.05;

/// Mounts the open cover dialog, if any.
pub fn dialog(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) {
    let Some(open) = &s.cover_dialog else {
        return;
    };
    let Some(track) = s.track(open.track_id()) else {
        return;
    };
    let width = DIALOG_W.min((win_w - 24.0).max(220.0));
    let art = ((width - 32.0 - 40.0) * 0.5).clamp(90.0, 130.0);

    let kept_for = format_days(s.settings.previous_cover_days);
    let (title, body, confirm) = match open {
        CoverDialog::Set(set) => (
            "Set cover",
            set_body(s, set, track, art, k, t),
            button("cover-save", "Save cover", State::confirm_cover_dialog)
                .fill(t.accent)
                .hover_brightness(1.08)
                .child(text("Save cover").font(theme::BODY_BOLD).color(t.on_accent)),
        ),
        CoverDialog::Remove { after, .. } => {
            let album = s.album_for_track(track.id);
            (
                "Remove cover",
                col()
                    .w_full()
                    .gap(12.0)
                    .child(before_after(
                        cover(s, album, track.cover.as_ref(), art, ART_RADIUS, t),
                        "After",
                        cover(s, album, after.as_ref(), art, ART_RADIUS, t).key("cover-after"),
                        t,
                    ))
                    .child(track_label(track, t))
                    .child(note(
                        format!(
                            "The cover is removed from the music file. You can restore it for \
                             {kept_for}."
                        ),
                        t,
                    )),
                button("cover-remove", "Remove cover", State::confirm_cover_dialog)
                    .fill(t.danger)
                    .hover_brightness(1.08)
                    .child(text("Remove").font(theme::BODY_BOLD).color(t.on_danger)),
            )
        }
        CoverDialog::Restore { covers, .. } => {
            let album = s.album_for_track(track.id);
            let art_of = |id: Option<&CoverId>| match id {
                Some(id) => cover(s, album, Some(id), art, ART_RADIUS, t),
                None => no_cover(art, t),
            };
            let kept = if covers.current.is_some() {
                format!("The current cover is kept for {kept_for}, so you can switch back.")
            } else {
                format!("You can switch back for {kept_for}.")
            };
            let kept = if covers.changed_elsewhere {
                format!("Another app changed this song's cover after Wrenn did. {kept}")
            } else {
                kept
            };
            (
                "Restore previous cover",
                col()
                    .w_full()
                    .gap(12.0)
                    .child(before_after(
                        art_of(covers.current.as_ref()),
                        "Previous",
                        art_of(covers.previous.as_ref()).key("cover-previous"),
                        t,
                    ))
                    .child(track_label(track, t))
                    .child(note(kept, t)),
                button(
                    "cover-restore",
                    "Restore cover",
                    State::confirm_cover_dialog,
                )
                .fill(t.accent)
                .hover_brightness(1.08)
                .child(text("Restore").font(theme::BODY_BOLD).color(t.on_accent)),
            )
        }
    };

    let cancel = button("cover-cancel", "Cancel", State::close_cover_dialog)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .child(text("Cancel").font(theme::BODY_MEDIUM).color(t.ink));
    let actions = row()
        .w_full()
        .gap(8.0)
        .pt(4.0)
        .justify_end()
        .child(cancel)
        .child(
            // The dialog opens ready to confirm with Enter.
            confirm.autofocus(),
        );

    Dialog::new("cover", title)
        .open(true)
        .fit()
        .width(width)
        .layer_margin(12.0)
        .body_padded(true)
        .body_scrollable(true)
        .on_close(|s: &mut State| s.close_cover_dialog())
        .child(col().w_full().gap(12.0).child(body).child(actions))
        .build(k, layer);
}

/// A dialog button that runs `action` on a click or Space. `on_key` in `main.rs` handles Enter.
fn button(key: &'static str, label: &'static str, action: fn(&mut State)) -> El {
    row()
        .key(key)
        .h(30.0)
        .px(12.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .role("button")
        .label(label)
        // Pitfall: `on_press` alone doesn't make an element focusable, and `autofocus` and Tab
        // silently skip it.
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(action)
}

fn set_body(s: &State, set: &SetCover, track: &Track, art: f32, k: &Kit, t: &Tokens) -> El {
    let album = s.album_for_track(track.id);
    let new = if set.is_square() || set.whole {
        el().key("cover-new")
            .size(art, art)
            .radius(ART_RADIUS)
            .role("img")
            .label("New cover")
            .pixels_fit(&set.pixels, SurfaceFit::Fit)
    } else {
        crop_preview(set, art)
    };
    let mut body = col().w_full().gap(12.0).child(before_after(
        cover(s, album, track.cover.as_ref(), art, ART_RADIUS, t),
        "New",
        new,
        t,
    ));

    let hint = if set.is_square() {
        "The image is saved inside the music file, so other players show it too."
    } else {
        body = body.child(
            SegmentedControl::new(&["Crop", "Show whole image"], Some(usize::from(set.whole)))
                .key("cover-fit")
                .segment_key(0, "cover-fit-crop")
                .segment_key(1, "cover-fit-whole")
                .label("Fit")
                .width(None)
                .on_pick(|s: &mut State, i, _tx: &mut Tx| s.set_cover_whole(i == 1))
                .build(k),
        );
        if set.whole {
            "The whole image is saved in the music file."
        } else {
            "Drag the new cover to move it. Only the part you see is saved in the music file."
        }
    };
    body.child(track_label(track, t)).child(note(hint, t))
}

/// The square crop of a wide or tall image, moved by dragging or with the arrow keys.
fn crop_preview(set: &SetCover, art: f32) -> El {
    let (w, h) = (set.width as f32, set.height as f32);
    let scale = art / w.min(h);
    let (dw, dh) = (w * scale, h * scale);
    let wide = w > h;
    let overflow = (dw.max(dh) - art).max(0.001);
    let offset = -overflow * set.position;
    let rect = if wide {
        [offset, 0.0, dw, dh]
    } else {
        [0.0, offset, dw, dh]
    };
    el().key("cover-new")
        .size(art, art)
        .radius(ART_RADIUS)
        .role("slider")
        .label("New cover, drag to move")
        .focusable(true)
        .cursor(if wide {
            Cursor::ResizeEw
        } else {
            Cursor::ResizeNs
        })
        .pixels_wrap(&set.pixels, rect, PixelsWrap::Extend)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let Some(CoverDialog::Set(set)) = &mut s.cover_dialog else {
                return;
            };
            if d.phase == Phase::Down {
                d.data = set.position;
            }
            let travel = if wide { d.dx } else { d.dy };
            let moved = if d.cancelled() { 0.0 } else { travel };
            set.position = (d.data - moved / overflow).clamp(0.0, 1.0);
        })
        .on_key(move |s: &mut State, ev: &KeyEvent, _tx: &mut Tx| {
            let step = match ev.key {
                Key::Left | Key::Up => -CROP_KEY_STEP,
                Key::Right | Key::Down => CROP_KEY_STEP,
                _ => return false,
            };
            if let Some(CoverDialog::Set(set)) = &mut s.cover_dialog {
                set.position = (set.position + step).clamp(0.0, 1.0);
            }
            true
        })
}

/// Stands in for the cover of a song that has none.
fn no_cover(size: f32, t: &Tokens) -> El {
    el().size(size, size)
        .radius(ART_RADIUS)
        .fill(t.tab)
        .border(1.0, t.line)
        .center()
        .child(text("No cover").font(theme::SECONDARY).color(t.muted))
}

fn before_after(before: El, after_label: &'static str, after: El, t: &Tokens) -> El {
    let caption = |label: &'static str| text(label).font(theme::SECONDARY).color(t.muted);
    row()
        .w_full()
        .justify_center()
        .center_y()
        .gap(12.0)
        .child(col().gap(5.0).child(before).child(caption("Current")))
        .child(
            text("→")
                .font(theme::VIEW_TITLE)
                .color(t.muted)
                .mb(20.0)
                .a11y_hidden(),
        )
        .child(col().gap(5.0).child(after).child(caption(after_label)))
}

fn track_label(track: &Track, t: &Tokens) -> El {
    col()
        .w_full()
        .gap(1.0)
        .child(
            text(track.title.clone())
                .font(theme::BODY_SEMIBOLD)
                .color(t.ink)
                .truncate()
                .w_full(),
        )
        .child(
            text(format!("{} · {}", track.artist, track.album))
                .font(theme::SECONDARY)
                .color(t.muted)
                .truncate()
                .w_full(),
        )
}

fn note(message: impl Into<Cow<'static, str>>, t: &Tokens) -> El {
    text(message.into())
        .font(theme::SECONDARY)
        .color(t.muted)
        .w_full()
        .wrap()
}

/// "Set cover…" and "Remove cover…", shared by the track menu and the now-playing cover's menu.
/// `target` closes the menu and returns the song it was opened for.
pub fn menu_items(
    prefix: &str,
    has_cover: bool,
    target: fn(&mut State) -> Option<wrenn_core::TrackId>,
) -> [MenuItem; 2] {
    [
        MenuItem::new("Set cover…")
            .key(format!("{prefix}-set-cover"))
            .on_select(move |s: &mut State| {
                if let Some(id) = target(s) {
                    s.request_set_cover(id);
                }
            }),
        MenuItem::new("Remove cover…")
            .key(format!("{prefix}-remove-cover"))
            .danger(true)
            .disabled(!has_cover)
            .on_select(move |s: &mut State| {
                if let Some(id) = target(s) {
                    s.request_remove_cover(id);
                }
            }),
    ]
}

/// Adds the now-playing cover's right-click menu and image drop target to `art`, a `size`-wide
/// square. Without a current song it returns `art` unchanged.
pub fn now_playing_target(
    s: &State,
    k: &Kit,
    t: &Tokens,
    art: El,
    size: f32,
    layer: &mut Vec<El>,
) -> El {
    let Some(track) = s.current_track.and_then(|id| s.track(id)) else {
        return art;
    };
    let id = track.id;
    let dropping = s.drop_target == Some(DropTarget::NowPlaying);
    let mut target = accept_cover_drop(
        el().key("np-cover")
            .size(size, size)
            .child(art)
            .on_secondary_press(move |s: &mut State, p: PointerPress, _tx: &mut Tx| {
                s.close_menu();
                s.cover_menu = Some((p, id));
            }),
        id,
        DropTarget::NowPlaying,
    );
    if dropping {
        let mut overlay = el()
            .key("np-cover-drop")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(2.0)
            .border(2.0, t.accent)
            .fill(rune::Color::srgb(0x131313).alpha(0.62))
            .center();
        // The tucked and small covers are too narrow for the label; the outline says enough.
        if size >= 100.0 {
            overlay = overlay.child(
                text("Drop to set cover")
                    .font(theme::BODY_BOLD)
                    .color(rune::Color::srgb(0xFFFFFF)),
            );
        }
        target = target.child(overlay);
    }

    let mut menu = context_menu("np-cover-menu", target, s.cover_menu.as_ref().map(|m| m.0))
        .label("Cover actions")
        .surface_fill(t.menu_bg);
    if let Some((_, menu_id)) = s.cover_menu {
        let has_cover = s.track(menu_id).is_some_and(|tr| tr.cover.is_some());
        let [set, remove] = menu_items("np", has_cover, |s| s.cover_menu.take().map(|m| m.1));
        menu = menu.item(set).item(remove);
    }
    menu.on_close(|s: &mut State| s.cover_menu = None)
        .build(k, layer)
        .size(size, size)
}

/// Makes `target` take image files dropped from other apps as the cover of track `id`.
pub fn accept_cover_drop(target: El, id: wrenn_core::TrackId, as_target: DropTarget) -> El {
    target
        .on_drop_files(
            move |s: &mut State, paths: &[std::path::PathBuf], _tx: &mut Tx| {
                s.drop_target = None;
                if let Some(path) = paths.first() {
                    s.load_cover_image(id, path.clone());
                }
            },
        )
        .accepts_extensions(SUPPORTED_COVER_EXTENSIONS)
        // A drop that also has songs or folders is a library drop, so leave it to the window.
        .accepts_drag(|_: &State, paths| paths.iter().all(|p| is_supported_cover_path(p)))
        .on_drop_hover(move |s: &mut State, over, _tx: &mut Tx| {
            if over {
                s.drop_target = Some(as_target);
            } else if s.drop_target == Some(as_target) {
                s.drop_target = None;
            }
        })
}

/// Amber outline for a row an image is being dragged over.
pub fn drop_outline(row_el: El, t: &Tokens) -> El {
    row_el.box_shadow(rune::Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: 2.0,
        color: t.accent,
        inset: true,
    })
}
