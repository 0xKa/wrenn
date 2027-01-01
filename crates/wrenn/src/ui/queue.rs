//! Queue paper sheets across Desktop, Narrow (tucked & expanded), and Small bottom-sheet tab.

use rune::{Align, Cursor, El, Shadow, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, SortableItem, SortableList, SortableMove};

use super::cover::cover;
use super::menu;
use crate::icons;
use crate::state::{SongMenuPlace, State, format_count};
use crate::theme::{self, Tokens};

/// Desktop queue stack (≥ 1080 px).
pub fn sheet(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let display_count = upcoming_display_count(s);

    let mut header = row()
        .key("queue-header")
        .w_full()
        .px(16.0)
        .pt(12.0)
        .pb(6.0)
        .gap(4.0)
        .center_y()
        .child(text("UP NEXT ·").font(theme::HEADER_LABEL).color(t.muted))
        .child(
            text(display_count.to_string())
                .key("queue-count")
                .font(theme::MONO_SM)
                .color(t.muted),
        )
        .child(
            text(if display_count == 1 { "SONG" } else { "SONGS" })
                .font(theme::HEADER_LABEL)
                .color(t.muted),
        )
        .child(el().grow(1.0).min_w(0.0));

    if !s.queue.is_empty() {
        header = header.child(save_queue_button(t, false));
    }

    let list_body = sortable_queue_body(s, k, t, 46.0, 34.0, 12.0, layer);

    // Underlying slightly rotated paper sheet giving the "top of a small stack" silhouette.
    let back_sheet = theme::paper_sheet(
        el().key("queue-back-sheet")
            .pin(Some(6.0), Some(6.0), Some(0.0), Some(0.0))
            .rotate(1.2_f32.to_radians()),
        t,
    );

    let top_sheet = theme::paper_sheet(
        col()
            .key("queue-sheet")
            .pin(Some(0.0), Some(0.0), Some(6.0), Some(6.0))
            .clip_rounded(theme::SHEET_RADIUS)
            .child(header)
            .child(list_body),
        t,
    );

    el().key("queue-stack")
        .w_full()
        .grow(1.0)
        .min_h(176.0)
        .child(back_sheet)
        .child(top_sheet)
}

/// Narrow-window expanded queue stack (264 px rail, compact header and 3-item Up Next height).
pub fn narrow_expanded(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let display_count = upcoming_display_count(s);

    let mut header = row()
        .key("queue-header")
        .w_full()
        .px(12.0)
        .pt(10.0)
        .pb(4.0)
        .gap(4.0)
        .center_y()
        .child(
            text("UP NEXT ·")
                .font(theme::HEADER_LABEL_SM)
                .color(t.muted),
        )
        .child(
            text(format_count(display_count))
                .key("queue-count")
                .font(theme::MONO_XS)
                .color(t.muted),
        )
        .child(el().grow(1.0).min_w(0.0));

    if !s.queue.is_empty() {
        header = header.child(save_queue_button(t, true));
    }

    let list_body = sortable_queue_body(s, k, t, 42.0, 32.0, 8.0, layer);

    let back_sheet = theme::paper_sheet(
        el().key("queue-back-sheet")
            .pin(Some(5.0), Some(5.0), Some(0.0), Some(0.0))
            .rotate(1.2_f32.to_radians()),
        t,
    );

    let top_sheet = theme::paper_sheet(
        col()
            .key("queue-sheet")
            .pin(Some(0.0), Some(0.0), Some(5.0), Some(5.0))
            .clip_rounded(theme::SHEET_RADIUS)
            .child(header)
            .child(list_body),
        t,
    );

    el().key("queue-stack")
        .w_full()
        .grow(1.0)
        .min_h(168.0)
        .child(back_sheet)
        .child(top_sheet)
}

const PEEK_COVER: f32 = 36.0;
const PEEK_GAP: f32 = 8.0;
/// From one cover in the tucked queue to the next.
pub const PEEK_PITCH: f32 = PEEK_COVER + PEEK_GAP;

/// Tucked queue peek strip (88 px wide, flush right) with the covers of up to `most` upcoming songs.
pub fn tucked(s: &State, most: usize, t: &Tokens) -> El {
    let display_count = upcoming_display_count(s);
    let peek_corners = [theme::SHEET_RADIUS, 0.0, 0.0, theme::SHEET_RADIUS];

    let header = row()
        .key("queue-header")
        .gap(3.0)
        .center_y()
        .child(text("NEXT").font(theme::MICRO_HEADER).color(t.muted))
        .child(
            text(format_count(display_count))
                .key("queue-count")
                .font(theme::MONO_TINY)
                .color(t.muted),
        );

    let mut covers = col()
        .key("queue-peek-covers")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(PEEK_GAP)
        .center_y();

    let mut peek_count = 0usize;
    for (idx, tid) in s.queue.upcoming_iter().take(most).enumerate() {
        let aid = s.album_for_track(tid);
        let cid = s.track(tid).and_then(|tr| tr.cover.as_ref());
        covers = covers.child(
            el().key(format!("queue-peek-art-{idx}"))
                .child(cover(s, aid, cid, PEEK_COVER, 3.0, t)),
        );
        peek_count += 1;
    }
    if peek_count == 0 {
        covers = covers.pt(6.0).child(
            text("Empty")
                .key("queue-empty")
                .font(theme::MICRO)
                .color(t.muted)
                .w_full()
                .wrap()
                .align(Align::Center),
        );
    }

    let back_sheet = theme::paper_sheet_corners(
        el().key("queue-back-sheet")
            // Past the edge of the window, which would show where a tall one is turned away from it.
            .pin(Some(4.0), Some(4.0), Some(-20.0), Some(0.0))
            .rotate(1.3_f32.to_radians()),
        t,
        peek_corners,
    );

    let top_sheet = theme::paper_sheet_corners(
        col()
            .key("queue-peek")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(4.0))
            .px(8.0)
            .py(10.0)
            .gap(8.0)
            .center_y()
            .clip_corners(peek_corners)
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Expand queue (Ctrl+E)")
            .help("Expand queue (Ctrl+E)")
            .on_press(|s: &mut State| s.toggle_player())
            .child(header)
            .child(covers),
        t,
        peek_corners,
    );

    el().key("queue-stack")
        .w_full()
        .grow(1.0)
        .min_h(168.0)
        .child(back_sheet)
        .child(top_sheet)
}

/// Queue list embedded directly inside the Small (< 680 px) bottom sheet's `Up next` tab.
pub fn small_list(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let body = sortable_queue_body(s, k, t, 42.0, 30.0, 12.0, layer);
    if s.queue.is_empty() {
        return body;
    }
    let count = upcoming_display_count(s);
    let bar = row()
        .key("queue-small-actions")
        .w_full()
        .px(12.0)
        .pb(4.0)
        .gap(4.0)
        .center_y()
        .child(
            text("UP NEXT ·")
                .font(theme::HEADER_LABEL_SM)
                .color(t.muted),
        )
        .child(
            text(format_count(count))
                .key("queue-count")
                .font(theme::MONO_SM)
                .color(t.muted),
        )
        .child(
            text(if count == 1 { "SONG" } else { "SONGS" })
                .font(theme::HEADER_LABEL_SM)
                .color(t.muted),
        )
        .child(el().grow(1.0).min_w(0.0))
        .child(save_queue_button(t, false));
    col()
        .key("queue-small-wrap")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(bar)
        .child(body)
}

fn save_queue_button(t: &Tokens, icon_only: bool) -> El {
    let mut btn = row()
        .key("queue-save-playlist")
        .h(24.0)
        .px(if icon_only { 5.0 } else { 7.0 })
        .gap(4.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .hover_fill(t.hover)
        .role("button")
        .label("Save queue as playlist")
        .help("Save queue as playlist")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.save_queue_as_playlist())
        .child(icon(&icons::PLAYLIST, 13.0).color(t.muted));
    if !icon_only {
        btn = btn.child(
            text("Save as playlist")
                .font(theme::SECONDARY_SM)
                .color(t.muted),
        );
    }
    btn
}

pub fn upcoming_display_count(s: &State) -> usize {
    if s.queue.is_empty() {
        0
    } else {
        s.queue.upcoming_len()
    }
}

#[allow(clippy::too_many_arguments)]
fn sortable_queue_body(
    s: &State,
    k: &Kit,
    t: &Tokens,
    row_h: f32,
    cover_size: f32,
    pad_l: f32,
    layer: &mut Vec<El>,
) -> El {
    if s.queue.is_empty() {
        return col()
            .key("queue-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(16.0)
            .py(12.0)
            .child(
                text("Nothing queued. Double-click a song or use right-click → Add to queue.")
                    .font(theme::SECONDARY)
                    .color(t.muted)
                    .w_full()
                    .wrap(),
            );
    }

    let tk = *t;
    let sortable = SortableList::new("queue")
        .label("Queue")
        .state(&s.qsort, |s: &mut State| &mut s.qsort)
        .virtual_rows_version(s.queue_version)
        .virtual_rows(
            s.queue.len(),
            row_h,
            |s: &State, i| {
                let item_idx = s.queue.order_index(i).unwrap_or(i);
                format!("q{}", s.queue_uids[item_idx]).into()
            },
            move |s: &State, i| {
                let item_idx = s.queue.order_index(i).unwrap_or(i);
                let tid = s.queue.items()[item_idx];
                let is_current = s.queue.order_pos() == Some(i);
                let queue_uid = s.queue_uids[item_idx];
                let uid = format!("q{queue_uid}");
                let (title, subtitle, dur_label, album_id, cover_id) =
                    match s.track_index.get(&tid).copied() {
                        Some(tidx) => {
                            let tr = &s.tracks[tidx];
                            (
                                tr.title.clone(),
                                tr.artist.clone(),
                                s.track_durations[tidx].as_str(),
                                s.album_for_track(tid),
                                tr.cover.as_ref(),
                            )
                        }
                        None => (
                            "Unknown track".to_owned(),
                            String::new(),
                            "0:00",
                            None,
                            None,
                        ),
                    };

                let remove_btn = el()
                    .key(format!("q-remove-{uid}"))
                    .size(22.0, 22.0)
                    .radius(4.0)
                    .hover_fill(tk.tab)
                    .center()
                    .group_opacity(0.0, 1.0)
                    .role("button")
                    .label("Remove from queue")
                    .help("Remove")
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.remove_queue_index(i))
                    .child(icon(&icons::CLOSE, 12.0).color(tk.muted));

                let mut content = row()
                    .w_full()
                    .h(row_h)
                    .pl(pad_l)
                    .pr(6.0)
                    .gap(9.0)
                    .center_y()
                    .corners(if is_current {
                        [0.0, 4.0, 4.0, 0.0]
                    } else {
                        [4.0; 4]
                    })
                    .hover_group()
                    .fill(if is_current { tk.selected } else { tk.paper })
                    .hover_fill(if is_current { tk.selected } else { tk.hover })
                    .cursor(Cursor::Pointer)
                    .on_secondary_press(menu::open_song_menu(SongMenuPlace::Queue(queue_uid), tid))
                    .child(cover(s, album_id, cover_id, cover_size, 3.0, &tk))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(title.clone())
                                    .font(if is_current {
                                        theme::BODY_BOLD
                                    } else {
                                        theme::BODY_MEDIUM
                                    })
                                    .color(tk.ink)
                                    .truncate()
                                    .w_full()
                                    .help_when_truncated(title.clone()),
                            )
                            .child(
                                text(subtitle)
                                    .font(theme::SECONDARY_SM)
                                    .color(tk.muted)
                                    .truncate()
                                    .w_full(),
                            ),
                    )
                    .child(text(dur_label).font(theme::MONO_SM).color(tk.muted))
                    .child(remove_btn);

                if is_current {
                    content = content.box_shadow(Shadow {
                        x: 3.0,
                        y: 0.0,
                        blur: 0.0,
                        spread: 0.0,
                        color: tk.accent,
                        inset: true,
                    });
                }

                SortableItem::new(uid, title, content)
                    .on_press(move |s: &mut State| s.jump_to_queue_index(i))
            },
        )
        .decorate_scroll_viewport(move |list| {
            list.scroll_bar_styled(theme::scroll_bar(&tk, theme::SCROLL_BAR_GAP))
        })
        .on_move(|s: &mut State, mv: SortableMove| {
            s.move_queue_item(mv.from_index, mv.to_index);
        })
        .build(k)
        .grow(1.0)
        .min_h(0.0);

    let list = col()
        .key("queue-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pl(4.0)
        .pr(theme::SCROLL_BAR_GAP)
        .pb(6.0)
        .child(sortable);
    menu::wrap_with_song_menu(s, k, t, "queue-menu", list, layer)
        .grow(1.0)
        .min_h(0.0)
}
