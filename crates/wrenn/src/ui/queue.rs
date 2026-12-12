//! Queue paper sheet rendered as the top of a small stack of sheets, with drag reorder.

use std::borrow::Cow;

use rune::{Cursor, El, Shadow, col, el, icon, row, text};
use rune_kit::{Kit, SortableItem, SortableList, SortableMove};
use wrenn_core::format_duration;

use super::cover::cover;
use crate::icons;
use crate::state::State;
use crate::theme::{self, Tokens};

pub fn sheet(s: &State, k: &Kit, t: &Tokens) -> El {
    let tk = *t;
    let total_count = s.queue.len();
    let upcoming_count = s.queue.upcoming().len();
    let display_count = if total_count == 0 { 0 } else { upcoming_count };

    let header = row()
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
        );

    let list_body = if s.queue.is_empty() {
        col()
            .key("queue-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(16.0)
            .py(12.0)
            .child(
                text("Nothing queued. Double-click a song or use right-click → Add to queue.")
                    .font(theme::SECONDARY)
                    .color(t.muted),
            )
    } else {
        let sortable = SortableList::new("queue")
            .label("Queue")
            .state(&s.qsort, |s: &mut State| &mut s.qsort)
            .virtual_rows(
                s.queue.len(),
                46.0,
                |s: &State, i| Cow::Borrowed(s.queue_uids[i].as_str()),
                move |s: &State, i| {
                    let tid = s.queue.items()[i];
                    let is_current = s.queue.current_index() == Some(i);
                    let uid = s.queue_uids[i].clone();
                    let (title, artist, dur, album_id, cover_id) = match s.track(tid) {
                        Some(tr) => (
                            tr.title.clone(),
                            tr.artist.clone(),
                            tr.duration_ms,
                            s.album_for_track(tid),
                            tr.cover.as_ref(),
                        ),
                        None => ("Unknown track".to_owned(), String::new(), 0, None, None),
                    };

                    let remove_btn = el()
                        .key(format!("q-remove-{uid}"))
                        .size(24.0, 24.0)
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
                        .h(46.0)
                        .pl(12.0)
                        .pr(8.0)
                        .gap(10.0)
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
                        .child(cover(s, album_id, cover_id, 34.0, 3.0, &tk))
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
                                    text(artist)
                                        .font(theme::SECONDARY_SM)
                                        .color(tk.muted)
                                        .truncate()
                                        .w_full(),
                                ),
                        )
                        .child(
                            text(format_duration(dur))
                                .font(theme::MONO_SM)
                                .color(tk.muted),
                        )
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
            .on_move(|s: &mut State, mv: SortableMove| {
                s.move_queue_item(mv.from_index, mv.to_index);
            })
            .build(k)
            .grow(1.0)
            .min_h(0.0);

        col()
            .key("queue-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(4.0)
            .pb(6.0)
            .child(sortable)
    };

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
