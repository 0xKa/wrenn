//! What the library sheet carries for the whole app: the music folders and settings buttons and the
//! wren on its string, and the search line at the top of its paper.

use rune::{Cursor, El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rune_kit::{Kit, TextInput};

use crate::icons;
use crate::state::{SettingsPage, State, format_count};
use crate::theme::{self, Tokens};

/// The space between the top of the window and the sheets.
pub const TOP: f32 = 14.0;

const BUTTON: f32 = 28.0;
pub const SEARCH_LINE: f32 = 36.0;
/// The inner padding of the kit's text field, and its gap after the leading element.
const FIELD_PAD: f32 = 8.0;
const FIELD_GAP: f32 = 6.0;

/// The music folders and settings buttons.
pub fn buttons(s: &State, t: &Tokens) -> El {
    let button = |key: &'static str, label: &'static str, open: bool, image| {
        el().key(key)
            .size(BUTTON, BUTTON)
            .radius(theme::CONTROL_RADIUS)
            .fill(if open {
                t.tab
            } else {
                rune::Color::TRANSPARENT
            })
            .hover_fill(t.hover)
            .center()
            .role("button")
            .label(label)
            .help(label)
            .cursor(Cursor::Pointer)
            .child(icon(image, 16.0).color(if open { t.accent_text } else { t.muted }))
    };
    row()
        .key("desk-buttons")
        .gap(2.0)
        .child(
            button(
                "folders-btn",
                "Music folders",
                s.folders_open,
                &icons::FOLDER,
            )
            .on_press(|s: &mut State| s.folders_open = !s.folders_open),
        )
        .child(
            button(
                "settings-btn",
                "Settings",
                s.settings_page.is_some(),
                &icons::SETTINGS,
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.toggle_settings(tx)),
        )
}

/// The wren, `size` high, looking to the left. It stands on the lower edge of the element.
fn wren(size: f32, t: &Tokens) -> El {
    let image = if t.dark {
        &icons::WREN_PERCHED
    } else {
        &icons::WREN_PERCHED_LIGHT
    };
    el().key("wren")
        .size(size * 0.75, size)
        .role("button")
        .label("About Wrenn")
        .help("About Wrenn")
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| {
            s.folders_open = false;
            s.show_settings_page(SettingsPage::About);
        })
        .child(icon(image, size).pin(None, None, Some(0.0), Some(0.0)))
}

/// The buttons and the wren at the end of the string. `height` is from the top of the view switcher
/// to the edge of the sheet, and `lift` how far the views' figures stand above it.
pub fn string_end(s: &State, height: f32, lift: f32, t: &Tokens) -> El {
    // The string is 2 points thick.
    let size = height - 2.0;
    row()
        .key("string-end")
        .h(height)
        .pr(4.0)
        .gap(12.0)
        // As high as the names of the views.
        .child(col().h(height - lift - 2.0).center_y().child(buttons(s, t)))
        .child(wren(size, t))
}

/// The space that [`string_end`] takes, and some to keep it clear of the views.
pub const STRING_END_W: f32 = 112.0;

/// The buttons alone, for a library that has nothing to show yet.
pub fn empty_bar(s: &State, outer_x: f32, t: &Tokens) -> El {
    row()
        .key("desk-bar")
        .w_full()
        .pt(TOP)
        .px(outer_x)
        .pb(8.0)
        .child(el().grow(1.0).min_w(0.0))
        .child(buttons(s, t))
}

/// Where the parts of the search line are, in line with the columns of the list below it.
#[derive(Clone, Copy)]
pub struct SearchLine {
    /// The space at both ends of the line under it.
    pub inset: f32,
    pub icon_x: f32,
    pub text_x: f32,
    /// Has the buttons and the wren at the end, where the string has no room for them.
    pub with_buttons: bool,
}

/// The first line of the library sheet: a search field without a box.
pub fn search_line(s: &State, k: &Kit, line: SearchLine, t: &Tokens) -> El {
    let empty = s.search.text.is_empty();
    let active = s.search.focused || !empty;

    let magnifier = row()
        .w(line.text_x - FIELD_PAD - FIELD_GAP)
        .pl(line.icon_x - FIELD_PAD)
        .child(icon(&icons::SEARCH, 16.0).color(if active { t.ink } else { t.muted }));
    let mut trailing = row()
        .gap(10.0)
        .center_y()
        .children(scan_progress(s, line.with_buttons, t));
    if !active && !line.with_buttons {
        trailing = trailing.child(
            row()
                .key("search-hint")
                .h(18.0)
                .px(6.0)
                .center_y()
                .radius(4.0)
                .border(1.0, t.line)
                .child(text("/").font(theme::MONO_XS).color(t.muted)),
        );
    }

    let mut input = TextInput::new(&s.search)
        .plain()
        .placeholder("Search")
        .leading(magnifier)
        .trailing(trailing)
        .text_style(theme::SEARCH)
        .height(SEARCH_LINE - 1.0);
    // Pitfall: kit clear button renders even when empty; attach only when query is non-empty.
    if !empty {
        input = input.clear_button();
    }
    let field = input
        .label("Search")
        .on_edit(|s: &mut State| &mut s.search)
        .on_change(|s: &mut State, _tx: &mut Tx| {
            if !s.search.text.trim().is_empty() {
                // The results are in the view under the queue.
                s.set_view(s.view.clone());
            }
            s.recompute();
        })
        // Pitfall: the kit's clear button only reports the click and leaves the text alone.
        .on_action(|s: &mut State, _tx: &mut Tx| s.clear_search())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                s.clear_search();
                tx.blur();
                return true;
            }
            false
        })
        .build(k)
        .key("search")
        .w_full();

    let mut content = row()
        .w_full()
        .h(SEARCH_LINE - 1.0)
        .pr(line.inset)
        .center_y()
        .child(row().grow(1.0).min_w(0.0).child(field));
    if line.with_buttons {
        content = content
            .gap(8.0)
            .child(buttons(s, t))
            .child(row().pr(4.0).child(wren(24.0, t)));
    }
    col().key("search-line").w_full().child(content).child(
        row()
            .w_full()
            .px(line.inset)
            .child(
                el().w_full()
                    .h(1.0)
                    .fill(if active { t.accent } else { t.line }),
            ),
    )
}

fn scan_progress(s: &State, compact: bool, t: &Tokens) -> Option<El> {
    let prog = s.scan_progress?;
    let (scanned, total) = (format_count(prog.scanned), format_count(prog.total));
    let counts_font = if compact {
        theme::MONO_TINY
    } else {
        theme::MONO_SM
    };
    let word_font = if compact {
        theme::MICRO
    } else {
        theme::SECONDARY_SM
    };
    let progress = row().key("scan-progress").gap(5.0).center_y();
    let word = |word: &'static str| text(word).font(word_font).color(t.muted);
    Some(match (prog.total > 0, compact) {
        (true, true) => progress
            .help(format!("Scanning {scanned} / {total}"))
            .child(
                text(format!("{scanned}/{total}"))
                    .font(counts_font)
                    .color(t.muted),
            ),
        (true, false) => progress.child(word("Scanning")).child(
            text(format!("{scanned} / {total}"))
                .font(counts_font)
                .color(t.muted),
        ),
        (false, true) => progress.child(word("Scan…")),
        (false, false) => progress.child(word("Scanning…")),
    })
}
