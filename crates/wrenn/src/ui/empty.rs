//! Empty library state: paper wren mark and "Add music folder" primary action.

use rune::{Cursor, El, col, icon, row, text};

use crate::icons;
use crate::state::State;
use crate::theme::{self, Tokens};

pub fn view(t: &Tokens) -> El {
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
            .w(420.0)
            .px(36.0)
            .py(40.0)
            .gap(14.0)
            .center_y()
            .child(icon(&icons::WREN, 72.0))
            .child(
                text("Your music library is empty")
                    .key("empty-title")
                    .font(theme::VIEW_TITLE)
                    .color(t.ink),
            )
            .child(
                text("Choose a folder on disk to index your local tracks, albums, and playlists.")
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
