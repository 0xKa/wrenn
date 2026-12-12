//! Desk header: isometric paper wren mark, wordmark, and search field.

use rune::{El, Key, KeyEvent, Tx, icon, row, text};
use rune_kit::{Kit, TextInput};

use crate::icons;
use crate::state::{State, View};
use crate::theme::{self, Tokens};

pub const HEIGHT: f32 = 52.0;

pub fn header(s: &State, k: &Kit, t: &Tokens, outer_x: f32) -> El {
    let brand = row()
        .key("brand")
        .gap(10.0)
        .center_y()
        .min_w(110.0)
        .cursor(rune::Cursor::Pointer)
        .on_press(|s: &mut State| s.set_view(View::Songs))
        .child(icon(&icons::WREN, 26.0))
        .child(
            text("Wrenn")
                .key("title")
                .font(theme::WORDMARK)
                .color(t.ink),
        );

    let mut input = TextInput::new(&s.search)
        .placeholder("Search")
        .leading_icon(&icons::SEARCH)
        .height(32.0);
    // Pitfall: kit clear button renders even when empty; attach only when query is non-empty.
    if !s.search.text.is_empty() {
        input = input.clear_button();
    }
    let search_el = input
        .label("Search")
        .width(None)
        .on_edit(|s: &mut State| &mut s.search)
        .on_change(|s: &mut State, _tx: &mut Tx| s.recompute())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                s.search.clear();
                s.recompute();
                tx.blur();
                return true;
            }
            false
        })
        .build(k)
        .key("search")
        .w_full()
        .radius(theme::SEARCH_RADIUS)
        .fill(t.tab);

    // Pitfall: wrap kit TextInput with width(None) in a shrinkable container so it gives way in narrow layouts.
    let search_box = row()
        .key("search-box")
        .w(260.0)
        .shrink()
        .min_w(160.0)
        .child(search_el);

    row()
        .key("desk-header")
        .w_full()
        .h(HEIGHT)
        .px(outer_x)
        .gap(16.0)
        .center_y()
        .child(brand)
        .child(rune::el().grow(1.0).min_w(12.0))
        .child(search_box)
}
