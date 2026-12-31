//! Music folders popover anchored to the desk's folders icon button.

use rune::{Cursor, El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{Kit, Placement, Popover, ScrollBar};

use crate::icons;
use crate::paths::{folder_name, tilde_path};
use crate::state::State;
use crate::theme::{self, Tokens};

/// Mounts the music folders popover into `layer` when `s.folders_open` is true.
pub fn popover(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) {
    let list = if s.music_folders.is_empty() {
        col().key("folders-empty").w_full().py(14.0).px(4.0).child(
            text("No music folders added yet. Choose a folder or drop one onto the window.")
                .font(theme::SECONDARY)
                .color(t.muted)
                .w_full()
                .wrap(),
        )
    } else {
        let mut rows = col().key("folders-rows").w_full().gap(4.0);
        for (i, dir) in s.music_folders.iter().enumerate() {
            let remove_dir = dir.clone();
            let name = folder_name(dir);
            let display_path = tilde_path(dir);
            let full_path = dir.display().to_string();

            let remove_btn = el()
                .key(format!("folder-remove-{i}"))
                .size(26.0, 26.0)
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .center()
                .role("button")
                .label(format!("Remove {name}"))
                .help("Remove folder")
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.request_remove_folder(remove_dir.clone()))
                .child(icon(&icons::CLOSE, 13.0).color(t.muted));

            let item = row()
                .key(format!("folder-row-{i}"))
                .w_full()
                .pl(8.0)
                .pr(theme::SCROLL_BAR_ROOM)
                .py(7.0)
                .gap(10.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .child(icon(&icons::FOLDER, 16.0).color(t.muted))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(name)
                                .font(theme::BODY_MEDIUM)
                                .color(t.ink)
                                .truncate()
                                .w_full(),
                        )
                        .child(
                            text(display_path)
                                .font(theme::SECONDARY_SM)
                                .color(t.muted)
                                .truncate()
                                .w_full()
                                .help_when_truncated(full_path),
                        ),
                )
                .child(remove_btn);

            rows = rows.child(item);
        }

        col()
            .key("folders-list")
            .w_full()
            .max_h(240.0)
            .scroll(ScrollSpec::default())
            .child(rows)
            .scroll_bar_styled(theme::scroll_bar(t))
    };

    let add_btn = row()
        .key("folders-add")
        .h(32.0)
        .px(12.0)
        .gap(7.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.accent)
        .hover_brightness(1.08)
        .role("button")
        .label("Add folder")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.request_add_folder())
        .child(icon(&icons::FOLDER, 14.0).color(t.on_accent))
        .child(text("Add folder").font(theme::BODY_BOLD).color(t.on_accent));

    let mut footer = row()
        .key("folders-footer")
        .w_full()
        .pt(10.0)
        .gap(8.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(add_btn)
        .child(el().grow(1.0).min_w(0.0));

    if !s.music_folders.is_empty() {
        let scanning = s.scan_progress.is_some();
        let rescan_label = if scanning { "Scanning…" } else { "Rescan" };
        let mut rescan_btn = row()
            .key("folders-rescan")
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(theme::CONTROL_RADIUS)
            .role("button")
            .label(rescan_label)
            .child(
                text(rescan_label)
                    .font(theme::BODY_MEDIUM)
                    .color(if scanning { t.muted } else { t.ink }),
            );
        if !scanning {
            rescan_btn = rescan_btn
                .hover_fill(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| {
                    s.folders_open = false;
                    s.request_rescan();
                });
        }
        footer = footer.child(rescan_btn);
    }

    let content = col()
        .key("folders-body")
        .w_full()
        .gap(10.0)
        .child(list)
        .child(footer);

    let pop_w = 340.0_f32.min((win_w - 24.0).max(240.0));
    Popover::new("folders-popover")
        .anchor_key("folders-btn")
        .title("Music folders")
        .open(s.folders_open)
        .placement(Placement::BottomEnd)
        .gutter(6.0)
        .width(pop_w)
        .padding(14.0)
        .surface_fill(t.menu_bg)
        .on_close(|s: &mut State| s.folders_open = false)
        .child(content)
        .build_overlay(k, layer);
}
