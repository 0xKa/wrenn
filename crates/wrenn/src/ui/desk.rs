//! Desk header: isometric paper wren mark, wordmark, scan progress, settings and folders
//! controls, and search.

use rune::{Cursor, El, Key, KeyEvent, Tx, el, icon, row, text};
use rune_kit::{Kit, TextInput};

use super::LayoutMode;
use crate::icons;
use crate::state::{State, View, format_count};
use crate::theme::{self, Tokens};

pub const HEIGHT_DESKTOP: f32 = 52.0;
pub const HEIGHT_NARROW: f32 = 48.0;
pub const HEIGHT_SMALL: f32 = 42.0;

pub fn height(mode: LayoutMode) -> f32 {
    match mode {
        LayoutMode::Desktop => HEIGHT_DESKTOP,
        LayoutMode::Narrow => HEIGHT_NARROW,
        LayoutMode::Small => HEIGHT_SMALL,
    }
}

pub fn header(s: &State, k: &Kit, t: &Tokens, mode: LayoutMode, outer_x: f32, win_w: f32) -> El {
    let hdr_h = height(mode);
    let (wren_size, brand_font, brand_gap, brand_min_w) = match mode {
        LayoutMode::Desktop => (26.0, theme::WORDMARK, 10.0, 110.0),
        LayoutMode::Narrow => (24.0, theme::WORDMARK, 9.0, 96.0),
        LayoutMode::Small => (22.0, theme::WORDMARK_SM, 7.0, 74.0),
    };
    let (btn_size, icon_size, search_h, search_w, search_min_w, hdr_gap) = match mode {
        LayoutMode::Desktop => (32.0, 17.0, 32.0, 260.0, 160.0, 10.0),
        LayoutMode::Narrow => (30.0, 16.0, 30.0, 210.0, 130.0, 8.0),
        LayoutMode::Small => (28.0, 15.0, 28.0, 154.0, 96.0, 6.0),
    };

    let brand = row()
        .key("brand")
        .gap(brand_gap)
        .center_y()
        .min_w(brand_min_w)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.set_view(View::Songs))
        .child(icon(&icons::WREN, wren_size))
        .child(text("Wrenn").key("title").font(brand_font).color(t.ink));

    let mut input = TextInput::new(&s.search)
        .placeholder("Search")
        .leading_icon(&icons::SEARCH)
        .height(search_h);
    // Pitfall: kit clear button renders even when empty; attach only when query is non-empty.
    if !s.search.text.is_empty() {
        input = input.clear_button();
    }
    let search_el = input
        .label("Search")
        .on_edit(|s: &mut State| &mut s.search)
        .on_change(|s: &mut State, _tx: &mut Tx| {
            if !s.search.text.trim().is_empty() {
                s.close_settings();
                s.small_show_queue = false;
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
        .w_full()
        .radius(if mode == LayoutMode::Desktop {
            theme::SEARCH_RADIUS
        } else {
            7.0
        })
        .fill(t.tab);

    // Wrap kit TextInput (filled via `Kit::with_fill_fields(true)`) in a shrinkable container
    // so it gives way in narrow layouts.
    let search_box = row()
        .key("search-box")
        .w(search_w)
        .shrink()
        .min_w(search_min_w)
        .child(search_el);

    let icon_btn = |key: &'static str, label: &'static str, open: bool| {
        el().key(key)
            .size(btn_size, btn_size)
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
    };
    let icon_color = |open: bool| if open { t.accent_text } else { t.muted };
    let settings_open = s.settings_page.is_some();
    let settings_btn = icon_btn("settings-btn", "Settings", settings_open)
        .on_press(|s: &mut State| s.toggle_settings())
        .child(icon(&icons::SETTINGS, icon_size).color(icon_color(settings_open)));
    let folders_btn = icon_btn("folders-btn", "Music folders", s.folders_open)
        .on_press(|s: &mut State| s.folders_open = !s.folders_open)
        .child(icon(&icons::FOLDER, icon_size).color(icon_color(s.folders_open)));

    let mut hdr = row()
        .key("desk-header")
        .w_full()
        .h(hdr_h)
        .px(outer_x)
        .gap(hdr_gap)
        .center_y()
        .child(brand)
        .child(el().grow(1.0).min_w(4.0));

    if let Some(prog) = s.scan_progress {
        let compact_scan = win_w < 540.0;
        let progress_el = if prog.total > 0 {
            let counts = if compact_scan {
                format!(
                    "{}/{}",
                    format_count(prog.scanned),
                    format_count(prog.total)
                )
            } else {
                format!(
                    "{} / {}",
                    format_count(prog.scanned),
                    format_count(prog.total)
                )
            };
            let full_help = format!(
                "Scanning {} / {}",
                format_count(prog.scanned),
                format_count(prog.total)
            );
            if compact_scan {
                row()
                    .key("scan-progress")
                    .pr(2.0)
                    .center_y()
                    .help(full_help)
                    .child(text(counts).font(theme::MONO_TINY).color(t.muted))
            } else {
                row()
                    .key("scan-progress")
                    .gap(5.0)
                    .pr(4.0)
                    .center_y()
                    .child(text("Scanning").font(theme::SECONDARY_SM).color(t.muted))
                    .child(text(counts).font(theme::MONO_SM).color(t.muted))
            }
        } else {
            row().key("scan-progress").pr(2.0).center_y().child(
                text(if compact_scan {
                    "Scan…"
                } else {
                    "Scanning…"
                })
                .font(if compact_scan {
                    theme::MICRO
                } else {
                    theme::SECONDARY_SM
                })
                .color(t.muted),
            )
        };
        hdr = hdr.child(progress_el);
    }

    hdr.child(settings_btn).child(folders_btn).child(search_box)
}
