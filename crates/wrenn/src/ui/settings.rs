//! The Settings pages, shown in the library sheet in place of the current view.
//!
//! To add a section, give it a [`SettingsPage`], list it in [`SECTIONS`], and build its page from
//! [`setting`] rows.

use std::borrow::Cow;

use rune::{
    Align, Cursor, El, GrowthSpec, Icon, Key, KeyEvent, ScrollSpec, Tx, col, el, icon, row, text,
};
use rune_kit::{Kit, Placement, Popover, ScrollBar, SegmentedControl, SegmentedMetrics, TextInput};
use wrenn_core::{MAX_PREVIOUS_COVER_DAYS, unix_now};

use super::cover::cover;
use super::now_playing::volume_slider;
use crate::history::Step;
use crate::icons;
use crate::paths::tilde_path;
use crate::settings::{AdaptiveColors, IDLE_WAITS, IdleControls, SettingChange, Theme, parse_days};
use crate::state::{PREVIOUS_COVER_DAY_PRESETS, SettingsPage, State, format_days};
use crate::theme::{self, Tokens};
use crate::version::version_line;

/// The sections, in the order they are listed.
const SECTIONS: &[(SettingsPage, &str, &str, &Icon)] = &[
    (
        SettingsPage::Appearance,
        "settings-nav-appearance",
        "Appearance",
        &icons::CONTRAST,
    ),
    (
        SettingsPage::Playback,
        "settings-nav-playback",
        "Playback",
        &icons::PLAY_OUTLINE,
    ),
    (
        SettingsPage::BigView,
        "settings-nav-big-view",
        "Big view",
        &icons::BIG_VIEW,
    ),
    (
        SettingsPage::Covers,
        "settings-nav-covers",
        "Covers",
        &icons::PICTURE,
    ),
    (
        SettingsPage::About,
        "settings-nav-about",
        "About",
        &icons::INFO,
    ),
];

const NAV_W: f32 = 150.0;
/// The section list with only its icons.
const NAV_ICONS_W: f32 = 48.0;
/// Below this content width, the section list beside it shows only its icons. The four choices of
/// "Keep previous covers" need about this much.
const MIN_CONTENT_W: f32 = 265.0;
const PAD_X: f32 = 22.0;
const PAD_X_TIGHT: f32 = 18.0;
/// Below this content width, wide controls go under their text.
const STACK_BELOW_W: f32 = 470.0;

const RELEASES_URL: &str = "https://github.com/0xKa/wrenn/releases";
const SOURCE_URL: &str = "https://github.com/0xKa/wrenn";
const ISSUES_URL: &str = "https://github.com/0xKa/wrenn/issues";

/// The open Settings page for a sheet of `sheet_w`, with its header and section list. `buttons` go at
/// the end of the header.
#[allow(clippy::too_many_arguments)]
pub fn sheet(
    s: &State,
    page: SettingsPage,
    k: &Kit,
    t: &Tokens,
    small: bool,
    sheet_w: f32,
    buttons: Option<El>,
    layer: &mut Vec<El>,
) -> El {
    let page = match page {
        // Larger windows always show the list, so there is no page with only the list.
        SettingsPage::Index if !small => SettingsPage::Appearance,
        page => page,
    };
    let icons_only = sheet_w - NAV_W - 2.0 * PAD_X < MIN_CONTENT_W;
    let (nav_w, pad_x) = match (small, icons_only) {
        (true, _) => (0.0, PAD_X_TIGHT),
        (false, true) => (NAV_ICONS_W, PAD_X_TIGHT),
        (false, false) => (NAV_W, PAD_X),
    };
    let content_w = sheet_w - nav_w - 2.0 * pad_x;

    let body = match page {
        SettingsPage::Index => index(t),
        SettingsPage::Appearance => {
            let content = appearance(s, k, t, content_w);
            scrolling(s, "settings-appearance", pad_x, content, t)
        }
        SettingsPage::Playback => {
            let content = playback(s, k, t, content_w);
            scrolling(s, "settings-playback", pad_x, content, t)
        }
        SettingsPage::BigView => {
            let content = big_view(s, k, t, content_w);
            scrolling(s, "settings-big-view", pad_x, content, t)
        }
        SettingsPage::Covers => {
            scrolling(s, "settings-covers", pad_x, covers(s, k, t, content_w), t)
        }
        SettingsPage::SavedCovers => saved_covers(s, t, small, stacks(content_w)),
        SettingsPage::About => scrolling(s, "settings-about", pad_x, about(s, t), t),
    };
    delete_all_popover(s, k, t, sheet_w, layer);

    let main = if small {
        body
    } else {
        row()
            .key("settings-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(section_list(page, icons_only, t))
            .child(col().grow(1.0).min_w(0.0).h_full().min_h(0.0).child(body))
    };
    col()
        .key("settings")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header(s, page, t, small, buttons))
        .child(main)
}

fn header(s: &State, page: SettingsPage, t: &Tokens, small: bool, buttons: Option<El>) -> El {
    let title = match page {
        SettingsPage::SavedCovers => "Saved covers",
        _ if !small => "Settings",
        SettingsPage::Index => "Settings",
        page => section_title(page),
    };
    let mut hdr = row()
        .key("settings-header")
        .w_full()
        .px(if small { 12.0 } else { 18.0 })
        .py(if small { 9.0 } else { 14.0 })
        .gap(if small { 10.0 } else { 14.0 })
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(
            el().key("settings-back")
                .size(30.0, 30.0)
                .radius(theme::CONTROL_RADIUS)
                .fill(t.tab)
                .border(1.0, t.line)
                .hover_fill(t.hover)
                .center()
                .role("button")
                .label("Back")
                .help("Back (Alt+Left)")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if !s.go(Step::Back, tx) {
                        s.settings_up(tx);
                    }
                })
                .child(icon(&icons::CHEV_LEFT, 16.0).color(t.ink)),
        )
        .child(text(title).font(theme::VIEW_TITLE).color(t.ink));
    if page == SettingsPage::SavedCovers {
        hdr = hdr.child(
            text(s.saved_covers_label())
                .font(theme::SECONDARY)
                .color(t.muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
        if !s.saved_covers.is_empty() {
            hdr = hdr.child(el().grow(1.0).min_w(0.0)).child(button(
                "covers-delete-all",
                "Delete all…",
                t,
                |s: &mut State, _tx: &mut Tx| s.delete_covers_confirm = true,
            ));
        }
    } else if let Some(buttons) = buttons {
        hdr = hdr.child(el().grow(1.0).min_w(0.0)).child(buttons);
    }
    hdr
}

fn section_title(page: SettingsPage) -> &'static str {
    SECTIONS
        .iter()
        .find(|(p, ..)| *p == page)
        .map_or("Settings", |(_, _, title, _)| title)
}

/// The list at the side of larger windows. With `icons_only`, the names are in tooltips.
fn section_list(page: SettingsPage, icons_only: bool, t: &Tokens) -> El {
    // Saved covers belongs to Covers.
    let current = match page {
        SettingsPage::SavedCovers => SettingsPage::Covers,
        page => page,
    };
    let mut list = col()
        .key("settings-nav")
        .w(if icons_only { NAV_ICONS_W } else { NAV_W })
        .h_full()
        .px(if icons_only { 7.0 } else { 10.0 })
        .py(12.0)
        .gap(2.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.line);
    for &(target, key, title, image) in SECTIONS {
        let active = target == current;
        let mut item = row()
            .key(key)
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(9.0)
            .center_y()
            .radius(theme::CONTROL_RADIUS)
            .role("tab")
            .label(title)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| s.show_settings_page(target))
            .child(icon(image, 16.0).color(if active { t.accent_text } else { t.muted }));
        item = if icons_only {
            item.px(0.0).center().help(title)
        } else {
            item.child(
                text(title)
                    .font(if active {
                        theme::BODY_SEMIBOLD
                    } else {
                        theme::BODY_MEDIUM
                    })
                    .color(if active { t.ink } else { t.muted }),
            )
        };
        item = if active {
            item.fill(t.selected)
        } else {
            item.hover_fill(t.hover)
        };
        list = list.child(item);
    }
    list
}

/// The list as a page of its own, for small windows.
fn index(t: &Tokens) -> El {
    let mut list = col().key("settings-index").w_full().px(8.0).py(4.0);
    for &(target, key, title, image) in SECTIONS {
        list = list.child(
            row()
                .key(key)
                .w_full()
                .h(44.0)
                .px(10.0)
                .gap(12.0)
                .center_y()
                .radius(theme::CONTROL_RADIUS)
                .hover_fill(t.hover)
                .role("button")
                .label(title)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.show_settings_page(target))
                .child(icon(image, 17.0).color(t.muted))
                .child(text(title).font(theme::BODY_MEDIUM).color(t.ink).grow(1.0))
                .child(icon(&icons::CHEV_RIGHT, 14.0).color(t.muted)),
        );
    }
    list
}

fn scrolling(s: &State, key: &'static str, pad_x: f32, content: El, t: &Tokens) -> El {
    let page = col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(pad_x)
        .scroll(ScrollSpec::default())
        .child(content.pb(16.0));
    s.keeps_scroll(page)
        .scroll_bar_styled(theme::scroll_bar(t, 0.0))
}

/// One setting: its name, an explanation, and its control at the right, or below when `stacked`.
fn setting(
    title: &'static str,
    description: El,
    control: Option<El>,
    stacked: bool,
    t: &Tokens,
) -> El {
    let label = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(theme::BODY_SEMIBOLD).color(t.ink))
        .child(description);
    let item = if stacked {
        col().gap(10.0).child(label.w_full())
    } else {
        row().gap(24.0).center_y().child(label.grow(1.0))
    };
    item.w_full()
        .py(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .children(control)
}

fn description(message: impl Into<Cow<'static, str>>, t: &Tokens) -> El {
    text(message.into())
        .font(theme::SECONDARY)
        .color(t.muted)
        .w_full()
        .wrap()
}

fn button(
    key: impl Into<String>,
    label: &'static str,
    t: &Tokens,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .h(30.0)
        .px(12.0)
        .center_y()
        .radius(theme::CONTROL_RADIUS)
        .fill(t.tab)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .role("button")
        .label(label)
        .cursor(Cursor::Pointer)
        .on_press(action)
        .child(text(label).font(theme::BODY_MEDIUM).color(t.ink))
}

/// Whether controls go under their text.
fn stacks(content_w: f32) -> bool {
    content_w < STACK_BELOW_W
}

/// As wide as its labels beside the text, and as wide as the page under it.
fn segments(control: SegmentedControl, k: &Kit, content_w: f32) -> El {
    if !stacks(content_w) {
        return control.fit().build(k);
    }
    // A width in points, because a control that fills its parent cuts its longer labels.
    let control = control.width(Some(content_w));
    if control.labels_fit(k) {
        return control.build(k);
    }
    let mut tight = k.clone();
    tight.metrics.segmented = Some(SegmentedMetrics {
        padding_x: 8.0,
        ..SegmentedMetrics::kit(k)
    });
    control.build(&tight)
}

// ---- Appearance ----------------------------------------------------------------------------

fn appearance(s: &State, k: &Kit, t: &Tokens, content_w: f32) -> El {
    let stacked = stacks(content_w);
    let selected = Theme::ALL.iter().position(|th| *th == s.settings.theme);
    let control = SegmentedControl::new(&Theme::ALL.map(Theme::label), selected)
        .key("settings-theme")
        .segment_key(0, "theme-system")
        .segment_key(1, "theme-light")
        .segment_key(2, "theme-dark")
        .label("Theme")
        .on_pick(|s: &mut State, i, _tx: &mut Tx| s.set_theme(Theme::ALL[i]));
    let selected = AdaptiveColors::ALL
        .iter()
        .position(|colors| *colors == s.settings.adaptive_colors);
    let adaptive_colors =
        SegmentedControl::new(&AdaptiveColors::ALL.map(AdaptiveColors::label), selected)
            .key("settings-adaptive-colors")
            .segment_key(0, "adaptive-colors-off")
            .segment_key(1, "adaptive-colors-accent")
            .segment_key(2, "adaptive-colors-full")
            .label("Adaptive colors")
            .on_pick(|s: &mut State, i, _tx: &mut Tx| {
                s.set_adaptive_colors(AdaptiveColors::ALL[i]);
            });
    col()
        .w_full()
        .child(setting(
            "Theme",
            description("System follows your desktop's light or dark setting.", t),
            Some(segments(control, k, content_w)),
            stacked,
            t,
        ))
        .child(setting(
            "Adaptive colors",
            description("Wrenn takes its colors from the playing song's cover.", t),
            Some(segments(adaptive_colors, k, content_w)),
            stacked,
            t,
        ))
}

// ---- Playback ------------------------------------------------------------------------------

fn playback(s: &State, k: &Kit, t: &Tokens, content_w: f32) -> El {
    let stacked = stacks(content_w);
    let on = s.settings.song_volumes;
    let control = SegmentedControl::new(&["On", "Off"], Some(usize::from(!on)))
        .key("settings-song-volumes")
        .segment_key(0, "song-volumes-on")
        .segment_key(1, "song-volumes-off")
        .label("Remember volume for each song")
        .on_pick(|s: &mut State, i, _tx: &mut Tx| s.set_song_volumes(i == 0));
    let mut page = col().w_full().child(setting(
        "Remember volume for each song",
        description(
            "When you change the volume, only the song that is playing changes. It plays at that \
             volume every time.",
            t,
        ),
        Some(segments(control, k, content_w)),
        stacked,
        t,
    ));
    if on {
        let volume = s.volumes.base();
        let control = row()
            .gap(8.0)
            .center_y()
            .child(volume_slider(
                "other-songs-volume",
                "Volume for other songs",
                volume,
                t,
                |s, vol, _| s.set_base_volume(vol),
            ))
            .child(
                text(format!("{volume}%"))
                    .key("other-songs-volume-pct")
                    .font(theme::MONO_SM)
                    .color(t.muted)
                    .w(36.0)
                    .align(Align::End),
            );
        page = page.child(setting(
            "Volume for other songs",
            description("For every song you haven't changed.", t),
            Some(if stacked {
                control.w_full()
            } else {
                control.w(190.0)
            }),
            stacked,
            t,
        ));
    }
    page
}

// ---- Big view ------------------------------------------------------------------------------

/// The options of the big view, which its own list has too.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BigViewControl {
    IdleControls,
    IdleWait,
    ShowPile,
    OpenIn,
    KeepAwake,
}

/// The control of one option. `prefix` starts its keys, because both places can be in the window.
pub fn big_view_control(
    s: &State,
    control: BigViewControl,
    prefix: &'static str,
) -> SegmentedControl {
    let now = s.settings.big_view;
    let on_off = |on: bool| (vec!["On".to_owned(), "Off".to_owned()], usize::from(!on));
    let (key, label, (labels, selected)) = match control {
        BigViewControl::IdleControls => (
            "idle-controls",
            "Controls when idle",
            (
                IdleControls::ALL.map(|c| c.label().to_owned()).to_vec(),
                IdleControls::ALL
                    .iter()
                    .position(|c| *c == now.idle_controls)
                    .unwrap_or(0),
            ),
        ),
        BigViewControl::IdleWait => (
            "idle-wait",
            "Wait until idle",
            (
                IDLE_WAITS.map(|wait| format!("{wait}s")).to_vec(),
                IDLE_WAITS
                    .iter()
                    .position(|wait| *wait == now.idle_wait)
                    .unwrap_or(0),
            ),
        ),
        BigViewControl::ShowPile => ("show-pile", "Show covers behind", on_off(now.show_pile)),
        BigViewControl::OpenIn => (
            "open-in",
            "Open in",
            (
                vec!["Window".to_owned(), "Full screen".to_owned()],
                usize::from(now.open_full_screen),
            ),
        ),
        BigViewControl::KeepAwake => ("keep-awake", "Keep screen on", on_off(now.keep_awake)),
    };
    let mut segments = SegmentedControl::new(&labels, Some(selected))
        .key(format!("{prefix}{key}"))
        .label(label);
    for i in 0..labels.len() {
        segments = segments.segment_key(i, format!("{prefix}{key}-{i}"));
    }
    segments.on_pick(move |s: &mut State, i, _tx: &mut Tx| {
        s.change_big_view(match control {
            BigViewControl::IdleControls => SettingChange::IdleControls(IdleControls::ALL[i]),
            BigViewControl::IdleWait => SettingChange::IdleWait(IDLE_WAITS[i]),
            BigViewControl::ShowPile => SettingChange::ShowPile(i == 0),
            BigViewControl::OpenIn => SettingChange::OpenFullScreen(i == 1),
            BigViewControl::KeepAwake => SettingChange::KeepAwake(i == 0),
        });
    })
}

fn big_view(s: &State, k: &Kit, t: &Tokens, content_w: f32) -> El {
    let stacked = stacks(content_w);
    let option = |title, words: &'static str, control| {
        setting(
            title,
            description(words, t),
            Some(segments(
                big_view_control(s, control, "settings-"),
                k,
                content_w,
            )),
            stacked,
            t,
        )
    };
    col()
        .w_full()
        .child(
            col()
                .w_full()
                .pt(12.0)
                .child(description("Click the big cover to open it.", t)),
        )
        .child(option(
            "Controls when idle",
            "What the seek bar, the play buttons and the volume do. Hide gives the cover their room.",
            BigViewControl::IdleControls,
        ))
        .child(option(
            "Wait until idle",
            "How long the mouse has to rest. The buttons in the corner always fade then.",
            BigViewControl::IdleWait,
        ))
        .child(option(
            "Show covers behind",
            "The covers of the next songs under the big one.",
            BigViewControl::ShowPile,
        ))
        .child(option(
            "Open in",
            "F11 switches between the two at any time.",
            BigViewControl::OpenIn,
        ))
        .child(option(
            "Keep screen on",
            "The screen doesn't turn off or lock while a song plays in the big view.",
            BigViewControl::KeepAwake,
        ))
}

// ---- Covers --------------------------------------------------------------------------------

fn covers(s: &State, k: &Kit, t: &Tokens, content_w: f32) -> El {
    let stacked = stacks(content_w);
    let presets = PREVIOUS_COVER_DAY_PRESETS;
    let selected = if s.custom_days {
        Some(presets.len())
    } else {
        presets
            .iter()
            .position(|days| *days == s.settings.previous_cover_days)
    };
    let mut labels: Vec<String> = presets.iter().map(|days| format_days(*days)).collect();
    labels.push("Custom".to_owned());
    let control = SegmentedControl::new(&labels, selected)
        .key("settings-days")
        .segment_key(0, "days-7")
        .segment_key(1, "days-30")
        .segment_key(2, "days-90")
        .segment_key(3, "days-custom")
        .label("Keep previous covers")
        .on_pick(|s: &mut State, i, tx: &mut Tx| {
            let preset = PREVIOUS_COVER_DAY_PRESETS.get(i).copied();
            s.pick_previous_cover_days(preset);
            if preset.is_none() {
                tx.focus("custom-days", true);
            }
        });
    let mut keep = col().gap(9.0).child(segments(control, k, content_w));
    if stacked {
        keep = keep.w_full();
    }
    if s.custom_days {
        keep = keep.child(custom_days(s, k, t));
    }

    let show = (!s.saved_covers.is_empty()).then(|| {
        button("show-saved-covers", "Show covers", t, |s: &mut State, _| {
            s.show_settings_page(SettingsPage::SavedCovers);
        })
    });
    col()
        .w_full()
        .child(setting(
            "Keep previous covers",
            description(
                "After you change or remove a song's cover, you can restore the old one for this \
                 long. Then it's deleted.",
                t,
            ),
            Some(keep),
            stacked,
            t,
        ))
        .child(setting(
            "Saved covers",
            description(s.saved_covers_label(), t),
            show,
            false,
            t,
        ))
}

fn custom_days(s: &State, k: &Kit, t: &Tokens) -> El {
    let input = TextInput::new(&s.days_edit)
        .label("Days to keep previous covers")
        .height(30.0)
        .invalid(parse_days(&s.days_edit.text).is_none())
        .on_edit(|s: &mut State| &mut s.days_edit)
        .on_submit(|s: &mut State, tx: &mut Tx| {
            s.commit_custom_days();
            tx.blur();
        })
        .on_blur(|s: &mut State, _tx: &mut Tx| s.commit_custom_days())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key != Key::Escape {
                return false;
            }
            // Leaves the field as it was.
            s.days_edit.clear();
            s.commit_custom_days();
            tx.blur();
            true
        })
        .build(k)
        .key("custom-days")
        .fill(t.tab);
    row()
        .key("custom-days-row")
        .gap(8.0)
        .center_y()
        .child(row().w(68.0).child(input))
        .child(
            text(format!("days (1 to {MAX_PREVIOUS_COVER_DAYS})"))
                .font(theme::SECONDARY)
                .color(t.muted),
        )
}

/// The covers that can still be restored, one row per song.
fn saved_covers(s: &State, t: &Tokens, small: bool, compact: bool) -> El {
    if s.saved_covers.is_empty() {
        return col()
            .key("saved-covers-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(
                text("No saved covers")
                    .font(theme::BODY_MEDIUM)
                    .color(t.muted),
            );
    }
    let tk = *t;
    let rows = col()
        .key("saved-covers-rows")
        .w_full()
        .px(if small { 10.0 } else { 14.0 })
        .growth(GrowthSpec::default())
        .virtual_rows_version(s.saved_covers_version)
        .virtual_rows(
            s.saved_covers.len(),
            58.0,
            |s: &State, i| Cow::Borrowed(s.saved_cover_keys[i].as_str()),
            move |s: &State, i| saved_cover_row(s, i, compact, &tk),
        );
    let list = col()
        .key("saved-covers")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .py(4.0)
        .scroll(ScrollSpec::default())
        .child(rows);
    s.keeps_scroll(list)
        .scroll_bar_styled(theme::scroll_bar(t, 0.0))
}

fn saved_cover_row(s: &State, i: usize, compact: bool, t: &Tokens) -> El {
    let saved = &s.previous_covers[s.saved_covers[i]];
    let id = saved.id;
    let gone = saved.track.is_none();
    let left = match saved.days_left(unix_now(), s.settings.previous_cover_days) {
        // Also after a shorter time was chosen: the next cleanup is within a day.
        0 => "Deleted soon".to_owned(),
        days => format!("{} left", format_days(days)),
    };
    let about = if gone {
        "No longer in your library".to_owned()
    } else {
        saved.artist.clone()
    };
    let about = if compact {
        format!("{left} · {about}")
    } else {
        about
    };
    let album = saved.track.and_then(|track| s.album_for_track(track));
    let art =
        cover(s, album, saved.cover.as_ref(), 40.0, 3.0, t).key(format!("saved-art-{}", id.0));
    let label = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(saved.title.clone())
                .font(theme::BODY_SEMIBOLD)
                .color(if gone { t.muted } else { t.ink })
                .truncate()
                .w_full()
                .help_when_truncated(saved.title.clone()),
        )
        .child(
            text(about.clone())
                .font(theme::SECONDARY)
                .color(t.muted)
                .truncate()
                .w_full()
                .help_when_truncated(about),
        );

    let mut item = row()
        .w_full()
        .h(58.0)
        .px(8.0)
        .gap(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(if gone { art.opacity(0.5) } else { art })
        .child(label);
    if !compact {
        item = item.child(text(left).font(theme::SECONDARY).color(t.muted));
    }
    if !gone {
        item = item.child(button(
            format!("saved-restore-{}", id.0),
            "Restore…",
            t,
            move |s: &mut State, _tx: &mut Tx| s.request_restore_cover(id),
        ));
    }
    item.child(
        el().key(format!("saved-delete-{}", id.0))
            .size(26.0, 26.0)
            .radius(theme::CONTROL_RADIUS)
            .hover_fill(t.hover)
            .center()
            .role("button")
            .label(format!("Delete the saved cover of {}", saved.title))
            .help("Delete this saved cover")
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| s.delete_previous_cover(id))
            .child(icon(&icons::CLOSE, 13.0).color(t.muted)),
    )
}

fn delete_all_popover(s: &State, k: &Kit, t: &Tokens, sheet_w: f32, layer: &mut Vec<El>) {
    if !s.delete_covers_confirm {
        return;
    }
    let songs = match s.saved_covers.len() {
        1 => "the saved cover".to_owned(),
        n => format!("all {n} saved covers"),
    };
    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    text(format!("Delete {songs}?"))
                        .font(theme::BODY_MEDIUM)
                        .color(t.ink)
                        .w_full()
                        .wrap(),
                )
                .child(description(
                    "They can't be restored afterwards. Your songs keep the covers they have now.",
                    t,
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(button(
                    "covers-delete-cancel",
                    "Cancel",
                    t,
                    |s: &mut State, _tx: &mut Tx| s.delete_covers_confirm = false,
                ))
                .child(
                    row()
                        .key("covers-delete-confirm")
                        .h(30.0)
                        .px(12.0)
                        .center_y()
                        .radius(theme::CONTROL_RADIUS)
                        .fill(t.danger)
                        .hover_brightness(1.08)
                        .role("button")
                        .label("Confirm delete saved covers")
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut State| s.delete_all_saved_covers())
                        .child(text("Delete").font(theme::BODY_BOLD).color(t.on_danger)),
                ),
        );
    Popover::new("covers-delete-popover")
        .anchor_key("covers-delete-all")
        .title("Delete saved covers")
        .open(true)
        .placement(Placement::BottomEnd)
        .gutter(6.0)
        .width(290.0_f32.min((sheet_w - 12.0).max(220.0)))
        .padding(14.0)
        .surface_fill(t.menu_bg)
        .on_close(|s: &mut State| s.delete_covers_confirm = false)
        .child(body)
        .build_overlay(k, layer);
}

// ---- About ---------------------------------------------------------------------------------

fn about(s: &State, t: &Tokens) -> El {
    let link = |key: &'static str, label: &'static str, url: &'static str| {
        icon_button(key, label, &icons::OPEN, t, move |s, tx| {
            if let Err(err) = tx.open_url(url) {
                s.show_toast(format!("Couldn't open {url}: {err}"), true);
            }
        })
    };
    let mono = |value: String| {
        text(value.clone())
            .font(theme::MONO_SM)
            .color(t.muted)
            .truncate()
            .w_full()
            .help_when_truncated(value)
    };
    let line = version_line();
    let version = line.strip_prefix("wrenn ").unwrap_or(&line).to_owned();

    let mut page = col()
        .w_full()
        .child(
            row()
                .w_full()
                .gap(16.0)
                .pt(14.0)
                .pb(6.0)
                .center_y()
                .child(icon(&icons::WREN, 56.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text("Wrenn").font(theme::VIEW_TITLE).color(t.ink))
                        .child(description(
                            "A lightweight music player for your local files",
                            t,
                        )),
                ),
        )
        .child(about_row(
            &icons::TAG,
            "Version",
            mono(version),
            Some(icon_button(
                "about-copy",
                "Copy the version",
                &icons::COPY,
                t,
                |s: &mut State, tx: &mut Tx| {
                    tx.copy(version_line());
                    s.show_toast("Version copied", false);
                },
            )),
            t,
        ))
        .child(about_row(
            &icons::SPARKLE,
            "What's new",
            description("Changes in each version", t),
            Some(link("about-releases", "Open the releases", RELEASES_URL)),
            t,
        ))
        .child(about_row(
            &icons::CODE,
            "Source code",
            description(SOURCE_URL.trim_start_matches("https://"), t),
            Some(link("about-source", "Open the source code", SOURCE_URL)),
            t,
        ))
        .child(about_row(
            &icons::BUG,
            "Report a problem",
            description("Opens the issue page on GitHub", t),
            Some(link("about-issues", "Open the issue page", ISSUES_URL)),
            t,
        ));
    if let Some(dir) = s.data_dir.clone() {
        page = page.child(about_row(
            &icons::FOLDER,
            "Library folder",
            mono(tilde_path(&dir)),
            Some(icon_button(
                "about-folder",
                "Open the folder",
                &icons::OPEN,
                t,
                move |s: &mut State, tx: &mut Tx| {
                    if let Err(err) = tx.open_path(&dir) {
                        s.show_toast(format!("Couldn't open the folder: {err}"), true);
                    }
                },
            )),
            t,
        ));
    }
    page.child(about_row(
        &icons::HEART,
        "Made with",
        description("Rune, mpv, Bricolage Grotesque and Spline Sans Mono", t),
        None,
        t,
    ))
}

/// One line of About: an icon, a name with a description, and a button at the right.
fn about_row(
    image: &'static Icon,
    title: &'static str,
    description: El,
    action: Option<El>,
    t: &Tokens,
) -> El {
    row()
        .w_full()
        .gap(14.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(icon(image, 18.0).color(t.muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .py(12.0)
                .gap(2.0)
                .child(text(title).font(theme::BODY_SEMIBOLD).color(t.ink))
                .child(description),
        )
        .children(action)
}

fn icon_button(
    key: &'static str,
    label: &'static str,
    image: &'static Icon,
    t: &Tokens,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .size(30.0, 30.0)
        .radius(theme::CONTROL_RADIUS)
        .hover_fill(t.hover)
        .hover_group()
        .center()
        .role("button")
        .label(label)
        .help(label)
        .cursor(Cursor::Pointer)
        .on_press(action)
        .child(icon(image, 17.0).color(t.muted).group_color(t.ink))
}
