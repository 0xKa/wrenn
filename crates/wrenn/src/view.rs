//! The root view. Under `rune dev`, edits to function bodies here patch the running app.

use rune::tok::{self, type_};
use rune::{Cx, El, col, text};

use crate::State;

pub fn view(_s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(cx.system_dark());
    col()
        .w_full()
        .h_full()
        .center()
        .fill(t.bg)
        .child(text("Wrenn").key("title").font(type_::TITLE).color(t.text))
}
