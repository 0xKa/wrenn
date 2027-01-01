//! The queue: a strip of paper that hangs on the player's sheet, folded once for every song, and the
//! tucked rail's covers.

use rune::{Align, Cursor, El, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, SortableItem, SortableList, SortableMove};

use super::cover::{cover, queue_print};
use super::{menu, paper};
use crate::icons;
use crate::state::{SongMenuPlace, State, format_count};
use crate::theme::{self, Tokens};
use crate::up_next::ROW;

/// The space beside what is in the queue, at its left and its right.
const LEFT: f32 = 18.0;
const RIGHT: f32 = 22.0;
/// The scroll bar is this far inside the folds, beside the times.
const BAR_INSET: f32 = 11.0;
const TITLE_LINE: f32 = 30.0;

/// The queue under the player in wide and narrow windows.
pub fn sheet(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let hairline = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(1.0)
        .fill(t.line);
    strip(s, k, t, layer, Some(hairline)).min_h(176.0)
}

/// The queue under the search in small windows.
pub fn small_list(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    strip(s, k, t, layer, None).min_h(0.0)
}

fn strip(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>, hairline: Option<El>) -> El {
    let strip = col().key("queue-sheet").w_full().grow(1.0);
    let title = title_line(s, t).children(hairline);
    if s.queue.is_empty() {
        let hint = text("Nothing queued. Double-click a song or use right-click → Add to queue.")
            .font(theme::SECONDARY)
            .color(t.muted)
            .w_full()
            .wrap();
        let sheet = col()
            .key("queue-empty")
            .w_full()
            .fill(t.paper)
            .corners(paper::SHEET_CORNERS)
            .child(title)
            .child(
                col()
                    .w_full()
                    .pl(LEFT)
                    .pr(RIGHT)
                    .pt(2.0)
                    .pb(16.0)
                    .child(hint),
            );
        return strip.child(sheet);
    }
    strip
        .child(paper::fold_start(title, &s.up_next, t))
        .child(songs(s, k, t, layer))
        .child(paper::closed_folds(
            el().key("queue-closed")
                .w_full()
                .h(paper::CLOSED_ROOM)
                .inert(),
            &s.up_next,
            t,
        ))
}

fn title_line(s: &State, t: &Tokens) -> El {
    let count = upcoming_display_count(s);
    row()
        .key("queue-header")
        .w_full()
        .h(TITLE_LINE)
        .pl(LEFT)
        .pr(RIGHT - 5.0)
        .gap(8.0)
        .center_y()
        .child(text("Up next").font(theme::BODY_BOLD).color(t.ink))
        .child(
            text(format_count(count))
                .key("queue-count")
                .font(theme::MONO_SM)
                .color(t.muted),
        )
        .child(el().grow(1.0).min_w(0.0))
        .children((!s.queue.is_empty()).then(|| save_queue_button(t)))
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

fn save_queue_button(t: &Tokens) -> El {
    row()
        .key("queue-save-playlist")
        .h(24.0)
        .px(5.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .hover_fill(t.hover)
        .role("button")
        .label("Save queue as playlist")
        .help("Save queue as playlist")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.save_queue_as_playlist())
        .child(icon(&icons::PLAYLIST, 14.0).color(t.muted))
}

pub fn upcoming_display_count(s: &State) -> usize {
    if s.queue.is_empty() {
        0
    } else {
        s.queue.upcoming_len()
    }
}

/// Every song of the queue, also those that played. It opens at the next one.
fn songs(s: &State, k: &Kit, t: &Tokens, layer: &mut Vec<El>) -> El {
    let tk = *t;
    let follows = s.follows_queue();
    let list = SortableList::new("queue")
        .label("Queue")
        .state(&s.qsort, |s: &mut State| &mut s.qsort)
        .gap(0.0)
        .virtual_rows_version(s.queue_version)
        .virtual_rows(
            s.queue.len(),
            ROW,
            |s: &State, i| {
                let item_idx = s.queue.order_index(i).unwrap_or(i);
                format!("q{}", s.queue_uids[item_idx]).into()
            },
            move |s: &State, i| song(s, i, &tk),
        )
        .decorate_scroll_viewport(move |list| {
            follows(list).scroll_bar_styled(theme::scroll_bar(&tk, -BAR_INSET))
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
        .child(list);
    menu::wrap_with_song_menu(s, k, t, "queue-menu", list, layer)
        .grow(1.0)
        .min_h(0.0)
}

/// The song at `place`, as one fold of the strip. Under the pointer, the fold opens flat and the time
/// makes room for a button that removes the song.
fn song(s: &State, place: usize, t: &Tokens) -> SortableItem {
    let item = s.queue.order_index(place).unwrap_or(place);
    let track = s.queue.items()[item];
    let playing = s.queue.order_pos() == Some(place);
    let uid = s.queue_uids[item];
    let known = s.track_index.get(&track).copied();
    let (title, artist, time) = match known {
        Some(at) => {
            let track = &s.tracks[at];
            (
                track.title.clone(),
                track.artist.clone(),
                s.track_durations[at].as_str(),
            )
        }
        None => ("Unknown track".to_owned(), String::new(), "0:00"),
    };

    let flat = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .inert()
        .group_opacity(0.0, 1.0);
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(title.clone())
                .font(if playing {
                    theme::BODY_BOLD
                } else {
                    theme::BODY_MEDIUM
                })
                .color(t.ink)
                .truncate()
                .w_full()
                .help_when_truncated(title.clone()),
        )
        .child(
            text(artist)
                .font(theme::SECONDARY_SM)
                .color(t.muted)
                .truncate()
                .w_full(),
        );
    let remove = el()
        .key(format!("q-remove-q{uid}"))
        .pin(None, Some(0.0), Some(-4.0), Some(0.0))
        .w(26.0)
        .center()
        .group_opacity(0.0, 1.0)
        .role("button")
        .label("Remove from queue")
        .help("Remove")
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| s.remove_queue_index(place))
        .child(icon(&icons::CLOSE, 12.0).color(t.muted));
    let end = row()
        .h_full()
        .min_w(26.0)
        .center_y()
        .justify_end()
        .child(
            text(time)
                .font(theme::MONO_SM)
                .color(t.muted)
                .group_opacity(1.0, 0.0),
        )
        .child(remove);

    let content = row()
        .w_full()
        .h(ROW)
        .pl(LEFT)
        .pr(RIGHT)
        .gap(10.0)
        .center_y()
        .hover_group()
        .cursor(Cursor::Pointer)
        .on_secondary_press(menu::open_song_menu(SongMenuPlace::Queue(uid), track))
        .child(paper::open_fold(flat, place, playing, t))
        .child(queue_print(s, known.map(|at| &s.tracks[at]), t))
        .child(names)
        .child(end);
    SortableItem::new(
        format!("q{uid}"),
        title,
        paper::fold(content, place, playing, t),
    )
    .on_press(move |s: &mut State| s.jump_to_queue_index(place))
}
