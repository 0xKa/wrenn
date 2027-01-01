//! Graphite (dark) and Neutral (light) paper-sheets design tokens and typography.
//!
//! All colors, shadows, and typography rules follow `docs/design.md`.

use std::sync::OnceLock;

use rune::{Color, El, Shadow, TextStyle, oklch_mapped};
use rune_kit::{DialogMetrics, Kit, PaletteSeed, ScrollBarStyle};
use wrenn_core::{CoverColors, HueChroma};

use crate::settings::AdaptiveColors;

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
/// The title and the artist in the big view, and both in small and in large windows.
pub const FOCUS_TITLE: TextStyle = TextStyle::new(25.0, 700.0).tracking(-0.5).lh(30.0);
pub const FOCUS_ARTIST: TextStyle = TextStyle::new(15.0, 400.0).lh(20.0);
pub const FOCUS_TITLE_SMALL: TextStyle = TextStyle::new(20.0, 700.0).tracking(-0.4).lh(24.0);
pub const FOCUS_ARTIST_SMALL: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);
pub const FOCUS_TITLE_LARGE: TextStyle = TextStyle::new(34.0, 700.0).tracking(-0.7).lh(40.0);
pub const FOCUS_ARTIST_LARGE: TextStyle = TextStyle::new(19.0, 400.0).lh(25.0);
pub const VIEW_TITLE: TextStyle = TextStyle::new(18.0, 700.0).tracking(-0.36).lh(22.0);
pub const TAB: TextStyle = TextStyle::new(14.0, 500.0);
pub const TAB_ACTIVE: TextStyle = TextStyle::new(14.0, 700.0);
pub const TAB_SM: TextStyle = TextStyle::new(13.0, 500.0);
pub const TAB_SM_ACTIVE: TextStyle = TextStyle::new(13.0, 700.0);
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
    /// The accent: the second color of the playing song's cover, or amber (`#F59E0B`).
    pub accent: Color,
    /// The accent in more light, in shade and in deep shade, for the sides of folded paper.
    pub accent_lit: Color,
    pub accent_shade: Color,
    pub accent_deep: Color,
    /// Accent color for small icons/text on paper (`#F59E0B` dark, `#96640E` light for amber).
    pub accent_text: Color,
    /// Glyph color on filled accent controls (primary CTA).
    pub on_accent: Color,
    /// Selected row tint (accent mixed into paper).
    pub selected: Color,
    /// Floating menu surface.
    pub menu_bg: Color,
    /// A strip of paper lifted off the sheet, and its shadow.
    pub lifted: Color,
    pub lifted_shadow: Color,
    /// The view switcher's string where no wave is.
    pub string: Color,
    /// The two sides of the seek bar's pleats after the current position.
    pub pleat: [Color; 2],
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
            accent_lit: Color::srgb(0xFFC457),
            accent_shade: Color::srgb(0xD07C05),
            accent_deep: Color::srgb(0x8F5503),
            accent_text: Color::srgb(0xF59E0B),
            on_accent: Color::srgb(0x131313),
            selected: Color::srgb(0x523F1E),
            menu_bg: Color::srgb(0x2C2C2C),
            lifted: Color::srgb(0x303030),
            lifted_shadow: black.alpha(0.50),
            string: Color::srgb(0x4A4A49),
            pleat: [Color::srgb(0x3E3E3C), Color::srgb(0x555553)],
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
            accent_lit: Color::srgb(0xFFC457),
            accent_shade: Color::srgb(0xD07C05),
            accent_deep: Color::srgb(0x8F5503),
            accent_text: Color::srgb(0x96640E),
            on_accent: Color::srgb(0x131313),
            selected: Color::srgb(0xF9E3BB),
            menu_bg: Color::srgb(0xFBFBF9),
            lifted: Color::srgb(0xFFFFFF),
            lifted_shadow: shadow_tint.alpha(0.20),
            string: Color::srgb(0xCFCFCB),
            pleat: [Color::srgb(0xC6C6C2), Color::srgb(0xE2E2DE)],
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

/// What the window takes from a cover. Anything that is `None` keeps its neutral colors or amber.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tints {
    /// For the desk and the sheets.
    pub paper: Option<HueChroma>,
    pub accent: Option<HueChroma>,
}

impl Tints {
    /// The paper takes the main color, and the accent takes the second one, or the main one if that
    /// is the only one.
    pub fn new(colors: Option<CoverColors>, adaptive: AdaptiveColors) -> Self {
        let Some(CoverColors { main, second }) = colors else {
            return Self::default();
        };
        Self {
            paper: (adaptive == AdaptiveColors::Full).then_some(main),
            accent: (adaptive != AdaptiveColors::Off).then_some(second.unwrap_or(main)),
        }
    }
}

/// The tokens with these tints.
///
/// Every color has a fixed lightness, so text is as readable on any cover as without one.
pub fn tinted(dark: bool, tints: Tints) -> Tokens {
    let mut t = tokens(dark);
    if let Some(paper) = tints.paper {
        t = tint_paper(t, paper);
    }
    if let Some(accent) = tints.accent {
        t = tint_accent(t, accent);
    }
    t
}

fn tint_paper(t: Tokens, main: HueChroma) -> Tokens {
    // Very bright covers would drown the text in color.
    let chroma = main.chroma.min(MAX_TINT);
    let tint = |lightness: f32, k: f32| color(lightness, chroma * k, main);
    if t.dark {
        Tokens {
            desk: tint(0.20, 0.45),
            tab: tint(0.245, 0.45),
            paper: tint(0.27, 0.34),
            menu_bg: tint(0.30, 0.34),
            hover: tint(0.31, 0.34),
            lifted: tint(0.32, 0.34),
            fold: tint(0.36, 0.34),
            line: tint(0.37, 0.34),
            string: tint(0.41, 0.34),
            pleat: [tint(0.38, 0.34), tint(0.46, 0.34)],
            muted: Color::srgb(0xA9A9A6),
            ..t
        }
    } else {
        Tokens {
            desk: tint(0.90, 0.40),
            tab: tint(0.94, 0.30),
            paper: tint(0.975, 0.13),
            menu_bg: tint(0.985, 0.08),
            hover: tint(0.95, 0.18),
            lifted: tint(0.992, 0.05),
            fold: tint(0.86, 0.30),
            line: tint(0.90, 0.20),
            string: tint(0.85, 0.25),
            pleat: [tint(0.82, 0.25), tint(0.90, 0.20)],
            muted: Color::srgb(0x5F5F5D),
            ..t
        }
    }
}

fn tint_accent(t: Tokens, hue: HueChroma) -> Tokens {
    let chroma = (hue.chroma * 1.45).clamp(0.10, 0.155);
    let accent = |lightness: f32, k: f32| color(lightness, chroma * k, hue);
    if t.dark {
        Tokens {
            accent: accent(0.77, 1.0),
            accent_lit: accent(0.86, 0.75),
            accent_shade: accent(0.62, 1.0),
            accent_deep: accent(0.42, 0.7),
            accent_text: accent(0.79, 1.0),
            selected: accent(0.38, 0.38),
            ..t
        }
    } else {
        Tokens {
            accent: accent(0.66, 1.0),
            accent_lit: accent(0.76, 0.85),
            accent_shade: accent(0.54, 1.0),
            accent_deep: accent(0.36, 0.7),
            accent_text: accent(0.48, 1.0),
            selected: accent(0.91, 0.40),
            ..t
        }
    }
}

/// The most chroma of a cover's main color that is used.
const MAX_TINT: f32 = 0.13;

fn color(lightness: f32, chroma: f32, hue: HueChroma) -> Color {
    oklch_mapped(lightness, chroma, hue.hue.to_degrees())
}

impl Tokens {
    /// `t` of the way from these tokens to `to`, for the same appearance. Shadows and the colors
    /// that never follow the cover are taken from `to`.
    pub fn mix(&self, to: &Tokens, t: f32) -> Tokens {
        let m = |a: Color, b: Color| a.mix(b, t);
        Tokens {
            desk: m(self.desk, to.desk),
            paper: m(self.paper, to.paper),
            muted: m(self.muted, to.muted),
            tab: m(self.tab, to.tab),
            line: m(self.line, to.line),
            fold: m(self.fold, to.fold),
            hover: m(self.hover, to.hover),
            accent: m(self.accent, to.accent),
            accent_lit: m(self.accent_lit, to.accent_lit),
            accent_shade: m(self.accent_shade, to.accent_shade),
            accent_deep: m(self.accent_deep, to.accent_deep),
            accent_text: m(self.accent_text, to.accent_text),
            selected: m(self.selected, to.selected),
            menu_bg: m(self.menu_bg, to.menu_bg),
            lifted: m(self.lifted, to.lifted),
            string: m(self.string, to.string),
            pleat: [m(self.pleat[0], to.pleat[0]), m(self.pleat[1], to.pleat[1])],
            ..*to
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

/// The tokens, and the `rune-kit` `Kit` with the same colors. Building the kit's color ramps takes a
/// while, so [`crate::tint::Tint`] keeps a `Look` for as long as its colors stay.
pub struct Look {
    pub t: Tokens,
    pub k: Kit,
}

impl Look {
    pub fn new(t: Tokens) -> Self {
        Self {
            k: build_kit(&t),
            t,
        }
    }
}

/// The scroll bar of every list: a faint line while there is more to see, which grows as soon as the
/// pointer is within 14 points of the sheet's edge, which is `gap` points right of the viewport.
pub fn scroll_bar(t: &Tokens, gap: f32) -> ScrollBarStyle {
    // Every color of the bar is set below, so the kit it starts from needs no cover colors.
    static BASE: OnceLock<ScrollBarStyle> = OnceLock::new();
    BASE.get_or_init(|| ScrollBarStyle::from_kit(&build_kit(&tokens(true))))
        .always_visible()
        .track_offset(0.0, -gap)
        .width(3.0)
        .hover_width(7.0)
        .min_thumb(32.0)
        .thumb(t.ink.alpha(0.22))
        .thumb_hover(t.ink.alpha(0.45))
        .thumb_press(t.ink.alpha(0.6))
}

fn build_kit(t: &Tokens) -> Kit {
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
