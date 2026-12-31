//! Graphite (dark) and Neutral (light) paper-sheets design tokens and typography.
//!
//! All colors, shadows, and typography rules follow `docs/design.md`.

use std::sync::OnceLock;

use rune::{Color, El, Shadow, TextStyle};
use rune_kit::{DialogMetrics, Kit, PaletteSeed, ScrollBarStyle};

/// Bundled primary UI font (Bricolage Grotesque variable TTF, OFL).
pub const FONT_BRICOLAGE: &[u8] =
    include_bytes!("../../../assets/fonts/BricolageGrotesque[opsz,wdth,wght].ttf");

/// Bundled monospace font for track numbers, durations, and counts (Spline Sans Mono, OFL).
pub const FONT_SPLINE_MONO: &[u8] =
    include_bytes!("../../../assets/fonts/SplineSansMono[wght].ttf");

/// Font files passed to `AppSpec::fonts`.
pub const BUNDLED_FONTS: &[&[u8]] = &[FONT_BRICOLAGE, FONT_SPLINE_MONO];

/// Sans and mono family slots passed to `AppSpec::families`.
pub const FONT_FAMILIES: (&str, &str) = ("Bricolage Grotesque", "Spline Sans Mono");

/// Corner radius for paper sheets (crisp 3 px per `docs/design.md`).
pub const SHEET_RADIUS: f32 = 3.0;
/// Corner radius for interactive rows, buttons, and small pills.
pub const CONTROL_RADIUS: f32 = 6.0;
/// Corner radius for the desk search field.
pub const SEARCH_RADIUS: f32 = 8.0;
/// Standard track row height (compact density).
pub const ROW_HEIGHT: f32 = 32.0;
/// The gap between the rows of a list and the right edge of its sheet, where the scroll bar is.
pub const SCROLL_BAR_GAP: f32 = 8.0;

// Typography scale from `docs/design.md`.
pub const WORDMARK: TextStyle = TextStyle::new(16.0, 700.0).tracking(-0.32);
pub const WORDMARK_SM: TextStyle = TextStyle::new(14.5, 700.0).tracking(-0.29);
pub const NP_TITLE: TextStyle = TextStyle::new(19.0, 700.0).tracking(-0.38).lh(22.8);
pub const NP_TITLE_NARROW: TextStyle = TextStyle::new(16.0, 700.0).tracking(-0.32).lh(19.2);
pub const NP_TITLE_SMALL: TextStyle = TextStyle::new(17.0, 700.0).tracking(-0.34).lh(20.4);
pub const VIEW_TITLE: TextStyle = TextStyle::new(18.0, 700.0).tracking(-0.36).lh(22.0);
pub const TAB: TextStyle = TextStyle::new(13.0, 500.0);
pub const TAB_ACTIVE: TextStyle = TextStyle::new(13.0, 700.0);
pub const TAB_SM: TextStyle = TextStyle::new(12.0, 500.0);
pub const TAB_SM_ACTIVE: TextStyle = TextStyle::new(12.0, 700.0);
pub const BODY: TextStyle = TextStyle::new(13.0, 400.0);
pub const BODY_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0);
pub const BODY_SEMIBOLD: TextStyle = TextStyle::new(13.0, 600.0);
pub const BODY_BOLD: TextStyle = TextStyle::new(13.0, 700.0);
pub const HEADER_LABEL: TextStyle = TextStyle::new(11.0, 600.0).tracking(0.55);
pub const HEADER_LABEL_SM: TextStyle = TextStyle::new(10.5, 600.0).tracking(0.52);
pub const MICRO_HEADER: TextStyle = TextStyle::new(10.0, 600.0).tracking(0.5);
pub const SECONDARY: TextStyle = TextStyle::new(12.0, 400.0);
pub const SECONDARY_SM: TextStyle = TextStyle::new(11.5, 400.0);
pub const MICRO_BOLD: TextStyle = TextStyle::new(11.5, 700.0);
pub const MICRO: TextStyle = TextStyle::new(10.5, 400.0);
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).mono().features("'tnum' 1");
pub const MONO_SM: TextStyle = TextStyle::new(11.5, 400.0).mono().features("'tnum' 1");
pub const MONO_XS: TextStyle = TextStyle::new(10.5, 400.0).mono().features("'tnum' 1");
pub const MONO_TINY: TextStyle = TextStyle::new(10.0, 400.0).mono().features("'tnum' 1");

/// Semantic color and elevation tokens for one appearance (Graphite dark or Neutral light).
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub dark: bool,
    /// Window background behind the paper sheets.
    pub desk: Color,
    /// Sheet surface and active folder tab.
    pub paper: Color,
    /// Primary text and icons.
    pub ink: Color,
    /// Secondary text, column headers, timestamps, inactive tabs.
    pub muted: Color,
    /// Inactive folder tab and desk search field surface.
    pub tab: Color,
    /// Hairline dividers, table header rule, and seek track background.
    pub line: Color,
    /// Folded corner triangle on the now-playing sheet.
    pub fold: Color,
    /// Neutral row hover highlight.
    pub hover: Color,
    /// Deep amber accent (`#F59E0B`).
    pub accent: Color,
    /// Accent color for small icons/text on paper (`#F59E0B` dark, `#96640E` light).
    pub accent_text: Color,
    /// Glyph color on filled amber controls (play button, primary CTA).
    pub on_accent: Color,
    /// Selected row tint (accent mixed into paper).
    pub selected: Color,
    /// Floating menu surface.
    pub menu_bg: Color,
    /// Destructive action fill (delete confirmation).
    pub danger: Color,
    /// Ink on destructive filled buttons.
    pub on_danger: Color,
    /// Top hairline highlight on dark sheets (transparent in light mode).
    pub edge_top: Color,
    /// Subtle inner outline on dark sheets (transparent in light mode).
    pub edge_inner: Color,
    /// Drop shadow color cast from the folded now-playing sheet polygon.
    pub fold_shadow: Color,
    /// Tight contact shadow under paper sheets.
    pub shadow_contact: Shadow,
    /// Soft ambient shadow under paper sheets.
    pub shadow_ambient: Shadow,
}

/// Returns the design tokens for dark (Graphite) or light (Neutral) mode (cached once per theme).
pub fn tokens(dark: bool) -> Tokens {
    static DARK: OnceLock<Tokens> = OnceLock::new();
    static LIGHT: OnceLock<Tokens> = OnceLock::new();
    if dark {
        *DARK.get_or_init(|| build_tokens(true))
    } else {
        *LIGHT.get_or_init(|| build_tokens(false))
    }
}

fn build_tokens(dark: bool) -> Tokens {
    if dark {
        let ink = Color::srgb(0xEDEDEA);
        let black = Color::srgb(0x000000);
        Tokens {
            dark: true,
            desk: Color::srgb(0x131313),
            paper: Color::srgb(0x242424),
            ink,
            muted: Color::srgb(0x979795),
            tab: Color::srgb(0x1C1C1C),
            line: Color::srgb(0x383838),
            fold: Color::srgb(0x3C3C3C),
            hover: Color::srgb(0x2E2E2E),
            accent: Color::srgb(0xF59E0B),
            accent_text: Color::srgb(0xF59E0B),
            on_accent: Color::srgb(0x131313),
            selected: Color::srgb(0x523F1E),
            menu_bg: Color::srgb(0x2C2C2C),
            danger: Color::srgb(0xDC2626),
            on_danger: Color::srgb(0xFFFFFF),
            edge_top: ink.alpha(0.07),
            edge_inner: ink.alpha(0.035),
            fold_shadow: black.alpha(0.60),
            shadow_contact: Shadow {
                x: 0.0,
                y: 1.0,
                blur: 0.0,
                spread: 0.0,
                color: black.alpha(0.50),
                inset: false,
            },
            shadow_ambient: Shadow {
                x: 0.0,
                y: 12.0,
                blur: 32.0,
                spread: 0.0,
                color: black.alpha(0.55),
                inset: false,
            },
        }
    } else {
        let shadow_tint = Color::srgb(0x131313);
        Tokens {
            dark: false,
            desk: Color::srgb(0xE8E8E5),
            paper: Color::srgb(0xFBFBF9),
            ink: Color::srgb(0x131313),
            muted: Color::srgb(0x80807F),
            tab: Color::srgb(0xF1F1EE),
            line: Color::srgb(0xE6E6E4),
            fold: Color::srgb(0xD3D3D0),
            hover: Color::srgb(0xF1F1EF),
            accent: Color::srgb(0xF59E0B),
            accent_text: Color::srgb(0x96640E),
            on_accent: Color::srgb(0x131313),
            selected: Color::srgb(0xF9E3BB),
            menu_bg: Color::srgb(0xFBFBF9),
            danger: Color::srgb(0xDC2626),
            on_danger: Color::srgb(0xFFFFFF),
            edge_top: Color::TRANSPARENT,
            edge_inner: Color::TRANSPARENT,
            fold_shadow: shadow_tint.alpha(0.18),
            shadow_contact: Shadow {
                x: 0.0,
                y: 1.0,
                blur: 2.0,
                spread: 0.0,
                color: shadow_tint.alpha(0.08),
                inset: false,
            },
            shadow_ambient: Shadow {
                x: 0.0,
                y: 10.0,
                blur: 28.0,
                spread: 0.0,
                color: shadow_tint.alpha(0.10),
                inset: false,
            },
        }
    }
}

/// Applies Wrenn's paper-sheet surface, radius, dark-mode top edge, and layered drop shadows.
pub fn paper_sheet(el: El, t: &Tokens) -> El {
    paper_sheet_corners(el, t, [SHEET_RADIUS; 4])
}

/// Applies Wrenn's paper-sheet surface with explicit per-corner radii (e.g. flush peeking strips).
pub fn paper_sheet_corners(el: El, t: &Tokens, corners: [f32; 4]) -> El {
    let mut e = el
        .fill(t.paper)
        .corners(corners)
        .box_shadow(t.shadow_contact)
        .box_shadow(t.shadow_ambient);
    if t.dark {
        e = e
            .box_shadow(Shadow {
                x: 0.0,
                y: 1.0,
                blur: 0.0,
                spread: 0.0,
                color: t.edge_top,
                inset: true,
            })
            .box_shadow(Shadow {
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread: 1.0,
                color: t.edge_inner,
                inset: true,
            });
    }
    e
}

/// Returns the cached `rune-kit` `Kit` whose semantic palette matches Wrenn's Graphite/Neutral
/// tokens, avoiding rebuilding the palette and OKLab color ramps on every frame.
pub fn kit(dark: bool) -> &'static Kit {
    static DARK: OnceLock<Kit> = OnceLock::new();
    static LIGHT: OnceLock<Kit> = OnceLock::new();
    if dark {
        DARK.get_or_init(|| build_kit(true))
    } else {
        LIGHT.get_or_init(|| build_kit(false))
    }
}

/// The scroll bar of every list: a faint line while there is more to see, which grows as soon as the
/// pointer is within 14 points of the sheet's edge, which is `gap` points right of the viewport.
pub fn scroll_bar(t: &Tokens, gap: f32) -> ScrollBarStyle {
    ScrollBarStyle::from_kit(kit(t.dark))
        .always_visible()
        .track_offset(0.0, -gap)
        .width(3.0)
        .hover_width(7.0)
        .min_thumb(32.0)
        .thumb(t.ink.alpha(0.22))
        .thumb_hover(t.ink.alpha(0.45))
        .thumb_press(t.ink.alpha(0.6))
}

fn build_kit(dark: bool) -> Kit {
    let t = tokens(dark);
    let mut k = Kit::from_palette(PaletteSeed {
        bg: t.paper,
        fg: t.ink,
        accent: t.accent,
    });
    let c = &mut k.c;
    c.page = t.desk;
    c.bg_base = t.tab;
    c.layer_01 = t.paper;
    c.surface_base = t.paper;
    c.surface_raised = t.paper;
    c.surface_raised_base = t.paper;
    c.surface_float = t.menu_bg;
    c.layer_02 = t.menu_bg;
    c.surface_hover = t.hover;
    c.surface_raised_hover = t.hover;
    c.hover = t.hover;
    c.text_base = t.ink;
    c.text_strong = t.ink;
    c.text_muted = t.muted;
    c.text_weak = t.muted;
    c.text_accent = t.accent_text;
    c.icon_base = t.ink;
    c.icon_muted = t.muted;
    c.icon_accent = t.accent_text;
    c.bg_accent = t.accent;
    c.border_weak = t.line;
    c.border_base = t.line;
    c.border_muted = t.line;
    c.border_focus = t.accent;
    k.radius.sm = SHEET_RADIUS;
    k.radius.md = CONTROL_RADIUS;
    k.ty.ui_compact = BODY;
    k.ty.text_small = BODY;
    k.ty.text_small_medium = BODY_MEDIUM;
    k.ty.small = HEADER_LABEL;
    k.ty.mono = MONO;
    // Pitfall: like context menus, dialogs paint with `layer_01`, which matches the paper sheet.
    k.metrics.dialog = Some(DialogMetrics {
        fill: Some(t.menu_bg),
        border_width: 1.0,
        title: Some(BODY_SEMIBOLD),
        ..DialogMetrics::kit(&k)
    });
    // Pitfall: Kit::popover_escape defaults to false; enable so Escape dismisses popovers.
    k.popover_escape = true;
    // Pitfall: kit form fields (TextInput, TextArea, Select, Combobox) default to a fixed 280 pt
    // width; make them fill their parent instead.
    k.with_fill_fields(true)
}
