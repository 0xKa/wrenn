//! The "Rename song" dialog.

use rune::{Cursor, El, col, row, text};
use rune_kit::{Dialog, Kit, TextInput};

use crate::state::State;
use crate::theme::{self, Tokens};

const DIALOG_W: f32 = 420.0;

/// Mounts the dialog if it's open.
pub fn dialog(s: &State, k: &Kit, t: &Tokens, win_w: f32, layer: &mut Vec<El>) {
    let Some(open) = &s.rename_dialog else {
        return;
    };
    let width = DIALOG_W.min((win_w - 24.0).max(220.0));
    let new_name = s.new_file_name();
    let usable = new_name.is_ok();

    let input = TextInput::new(&s.song_name_edit)
        .label("Name")
        .height(34.0)
        .invalid(!usable)
        .on_edit(|s: &mut State| &mut s.song_name_edit)
        .build(k)
        .key("song-name-input")
        .w_full()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.tab);
    let note = match new_name {
        Ok(name) => text(format!("The file will be called {name}")).color(t.muted),
        Err(why) => text(why).color(k.c.danger.fg).role("alert"),
    };

    let button = |key: &'static str, label: &'static str| {
        row()
            .key(key)
            .h(30.0)
            .px(12.0)
            .center_y()
            .radius(theme::CONTROL_RADIUS)
            .role("button")
            .label(label)
            .focusable(true)
            .cursor(Cursor::Pointer)
    };
    let actions = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            button("song-rename-cancel", "Cancel")
                .fill(t.tab)
                .border(1.0, t.line)
                .hover_fill(t.hover)
                .on_press(State::close_rename_song)
                .child(text("Cancel").font(theme::BODY_MEDIUM).color(t.ink)),
        )
        .child(
            button("song-rename-save", "Rename")
                .fill(t.accent)
                .hover_brightness(1.08)
                .opacity(if usable && !open.saving { 1.0 } else { 0.5 })
                .on_press(State::confirm_rename_song)
                .child(text("Rename").font(theme::BODY_BOLD).color(t.on_accent)),
        );

    Dialog::new("song-rename", "Rename song")
        .open(true)
        .fit()
        .width(width)
        .layer_margin(12.0)
        .body_padded(true)
        .on_close(State::close_rename_song)
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(input)
                .child(
                    note.key("song-rename-note")
                        .font(theme::SECONDARY)
                        .w_full()
                        .wrap(),
                )
                .child(actions),
        )
        .build(k, layer);
}
