//! Empty library state: paper wren mark and "Add music folder" primary action.

use rune::{Cursor, El, col, icon, row, text};

use crate::icons;
use crate::state::{ScanStatus, State, format_count};
use crate::theme::{self, Tokens};

pub fn view(s: &State, t: &Tokens, win_w: f32) -> El {
    // While the initial SQLite load is still in flight on startup, keep the desk quiet instead of
    // flashing the onboarding empty state for a single frame.
    if s.loading {
        return col().key("loading-state").w_full().grow(1.0).min_h(0.0);
    }

    if let Some(prog) = s.scan_progress {
        return scanning_empty(prog, t, win_w);
    }

    let card_w = 420.0_f32.min((win_w - 32.0).max(280.0));
    let (pad_x, pad_y) = if win_w < 460.0 {
        (24.0, 28.0)
    } else {
        (36.0, 40.0)
    };

    let cta = row()
        .key("add-folder")
        .h(36.0)
        .px(18.0)
        .gap(8.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.accent)
        .hover_brightness(1.08)
        .role("button")
        .label("Add music folder")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.request_add_folder())
        .child(icon(&icons::FOLDER, 16.0).color(t.on_accent))
        .child(
            text("Add music folder")
                .font(theme::BODY_BOLD)
                .color(t.on_accent),
        );

    let card = theme::paper_sheet(
        col()
            .key("empty-sheet")
            .w(card_w)
            .px(pad_x)
            .py(pad_y)
            .gap(14.0)
            .center_y()
            .child(icon(&icons::WREN, 72.0))
            .child(
                text("Your music library is empty")
                    .key("empty-title")
                    .font(theme::VIEW_TITLE)
                    .color(t.ink)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(
                text("Choose a folder on disk to index your local tracks, artists, and playlists.")
                    .font(theme::BODY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(row().pt(6.0).child(cta)),
        t,
    );

    col()
        .key("empty-state")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .child(card)
}

fn scanning_empty(prog: ScanStatus, t: &Tokens, win_w: f32) -> El {
    let subtitle = if prog.total > 0 {
        format!(
            "Indexed {} of {} audio files…",
            format_count(prog.scanned),
            format_count(prog.total)
        )
    } else {
        "Looking for audio files in your music folders…".to_owned()
    };

    let card_w = 420.0_f32.min((win_w - 32.0).max(280.0));
    let (pad_x, pad_y) = if win_w < 460.0 {
        (24.0, 28.0)
    } else {
        (36.0, 40.0)
    };

    let card = theme::paper_sheet(
        col()
            .key("empty-scanning-sheet")
            .w(card_w)
            .px(pad_x)
            .py(pad_y)
            .gap(12.0)
            .center_y()
            .child(icon(&icons::WREN, 72.0))
            .child(
                text("Scanning your music")
                    .font(theme::VIEW_TITLE)
                    .color(t.ink)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(
                text(subtitle)
                    .font(theme::BODY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            ),
        t,
    );

    col()
        .key("empty-state")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .child(card)
}

/// In-sheet empty library prompt rendered inside the Songs tab when the library has no tracks yet
/// but playlists already exist (so the library shell and Playlists tab remain accessible).
pub fn inline_prompt(s: &State, t: &Tokens) -> El {
    let inner = if let Some(prog) = s.scan_progress {
        let subtitle = if prog.total > 0 {
            format!(
                "Indexed {} of {} audio files…",
                format_count(prog.scanned),
                format_count(prog.total)
            )
        } else {
            "Looking for audio files in your music folders…".to_owned()
        };
        col()
            .key("songs-empty-scanning")
            .w_full()
            .max_w(360.0)
            .gap(10.0)
            .center_y()
            .child(icon(&icons::WREN, 56.0))
            .child(
                text("Scanning your music")
                    .font(theme::VIEW_TITLE)
                    .color(t.ink)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(
                text(subtitle)
                    .font(theme::BODY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
    } else {
        let cta = row()
            .key("add-folder")
            .h(34.0)
            .px(16.0)
            .gap(8.0)
            .center_y()
            .radius(theme::CONTROL_RADIUS)
            .fill(t.accent)
            .hover_brightness(1.08)
            .role("button")
            .label("Add music folder")
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State| s.request_add_folder())
            .child(icon(&icons::FOLDER, 15.0).color(t.on_accent))
            .child(
                text("Add music folder")
                    .font(theme::BODY_BOLD)
                    .color(t.on_accent),
            );

        col()
            .key("songs-empty-prompt")
            .w_full()
            .max_w(360.0)
            .gap(12.0)
            .center_y()
            .child(icon(&icons::WREN, 56.0))
            .child(
                text("Your music library is empty")
                    .key("empty-title")
                    .font(theme::VIEW_TITLE)
                    .color(t.ink)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(
                text("Add a music folder to index your local tracks, or browse your playlists in the Playlists tab.")
                    .font(theme::BODY)
                    .color(t.muted)
                    .w_full()
                    .wrap()
                    .align(rune::Align::Center),
            )
            .child(row().pt(4.0).child(cta))
    };

    col()
        .key("tracks-empty-library")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(24.0)
        .center()
        .child(inner)
}
