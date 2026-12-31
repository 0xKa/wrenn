//! Remembers the window's size, and whether it was maximized, between launches.
//!
//! The position isn't remembered: Wayland doesn't let apps read or choose it.

use std::path::Path;

use rune::WindowGeometry;
use wrenn_core::Library;

/// The window's size the first time Wrenn opens, in logical points.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 800);

/// The smallest window the layout supports, in logical points.
pub const MIN_SIZE: (u32, u32) = (380, 560);

/// A stored side longer than this is damaged data, not a real window.
const MAX_SIDE: u32 = 16_384;

const WINDOW_KEY: &str = "window";

/// How the window opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// The size when it's neither maximized nor full screen. Whole logical points, which is how
    /// Wayland sizes windows, so the window reopens at exactly the size it had.
    pub size: (u32, u32),
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            size: DEFAULT_SIZE,
            maximized: false,
        }
    }
}

impl WindowState {
    /// Reads the state before the window opens. The default if there is none or it's unreadable.
    pub fn peek(db_path: &Path) -> Self {
        Library::peek(db_path, Self::load).unwrap_or_default()
    }

    fn load(lib: &Library) -> Self {
        match lib.get_setting(WINDOW_KEY) {
            Ok(Some(raw)) => Self::decode(&raw).unwrap_or_default(),
            _ => Self::default(),
        }
    }

    pub fn save(self, lib: &mut Library) -> wrenn_core::Result<()> {
        lib.set_setting(WINDOW_KEY, &self.encode())
    }

    fn encode(self) -> String {
        let (w, h) = self.size;
        let maximized = if self.maximized { " maximized" } else { "" };
        format!("{w}x{h}{maximized}")
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut words = raw.split_whitespace();
        let (w, h) = words.next()?.split_once('x')?;
        let side = |raw: &str| {
            raw.parse::<u32>()
                .ok()
                .filter(|side| (1..=MAX_SIDE).contains(side))
        };
        Some(Self {
            size: (side(w)?.max(MIN_SIZE.0), side(h)?.max(MIN_SIZE.1)),
            maximized: words.next() == Some("maximized"),
        })
    }

    /// The state to remember once the window has settled at `now`.
    fn updated(self, now: WindowGeometry) -> Self {
        let (w, h) = now.physical_size;
        if now.full_screen || !now.has_output || w == 0 || h == 0 {
            return self;
        }
        if now.maximized {
            // Its size is the screen's. Keep the one that un-maximizing returns to.
            return Self {
                maximized: true,
                ..self
            };
        }
        if !now.scale_factor.is_finite() || now.scale_factor <= 0.0 {
            return self;
        }
        let points = |pixels: u32| (f64::from(pixels) / now.scale_factor).round() as u32;
        Self {
            size: (points(w), points(h)),
            maximized: false,
        }
    }
}

/// Follows the window while Wrenn runs, and says when there is something to save.
#[derive(Default)]
pub struct WindowMemory {
    saved: WindowState,
    /// The latest report, until it's settled. The size and the maximized state can arrive
    /// separately, so a report that is still changing could pair a maximized window's size with
    /// "not maximized".
    unsettled: Option<WindowGeometry>,
    settles_at: Option<f64>,
}

impl WindowMemory {
    pub fn new(saved: WindowState) -> Self {
        Self {
            saved,
            ..Self::default()
        }
    }

    pub fn observe(&mut self, now: WindowGeometry) {
        self.unsettled = Some(now);
        self.settles_at = None;
    }

    /// Seconds until the latest report has gone `delay_s` without a newer one. `None` when nothing
    /// is waiting.
    pub fn settles_in(&mut self, now_s: f64, delay_s: f64) -> Option<f64> {
        self.unsettled?;
        let at = *self.settles_at.get_or_insert(now_s + delay_s);
        Some((at - now_s).max(0.0))
    }

    /// Accepts the latest report, and returns the new state if it has to be saved.
    pub fn settle(&mut self) -> Option<WindowState> {
        self.settles_at = None;
        let state = self.saved.updated(self.unsettled.take()?);
        (state != self.saved).then(|| {
            self.saved = state;
            state
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(size: (u32, u32), scale: f64) -> WindowGeometry {
        WindowGeometry::from_parts(size, scale, true, false, false)
    }

    fn state(size: (u32, u32), maximized: bool) -> WindowState {
        WindowState { size, maximized }
    }

    #[test]
    fn every_size_comes_back_exactly_at_common_scales() {
        for scale in [1.0, 1.05, 1.1, 1.2, 1.25, 1.5, 1.7, 1.75, 2.0, 2.25, 3.0] {
            for side in MIN_SIZE.0..=4000 {
                // How Rune turns a Wayland window's size into pixels.
                let pixels = (f64::from(side) * scale).round() as u32;
                let seen = WindowState::default().updated(normal((pixels, pixels), scale));
                assert_eq!(seen.size, (side, side), "at scale {scale}");
            }
        }
    }

    #[test]
    fn state_survives_a_round_trip() {
        let mut lib = Library::open_in_memory().unwrap();
        assert_eq!(WindowState::load(&lib), WindowState::default());
        for saved in [state((1001, 733), false), state((1001, 733), true)] {
            saved.save(&mut lib).unwrap();
            assert_eq!(WindowState::load(&lib), saved);
        }
    }

    #[test]
    fn bad_values_mean_the_default_and_small_ones_the_minimum() {
        for bad in [
            "",
            "x",
            "1280",
            "0x800",
            "-5x800",
            "1280x99999",
            "NaNxNaN",
            "99999999999x800",
        ] {
            assert_eq!(WindowState::decode(bad), None, "{bad:?}");
        }
        assert_eq!(
            WindowState::decode("100x900"),
            Some(state((MIN_SIZE.0, 900), false))
        );
        // Written by a newer version, say.
        assert_eq!(
            WindowState::decode("900x700 tiled"),
            Some(state((900, 700), false))
        );
    }

    #[test]
    fn maximized_and_full_screen_keep_the_normal_size() {
        let before = state((900, 700), false);
        let screen = |maximized, full_screen| {
            WindowGeometry::from_parts((2560, 1440), 1.0, true, maximized, full_screen)
        };
        assert_eq!(before.updated(screen(true, false)), state((900, 700), true));
        assert_eq!(before.updated(screen(false, true)), before);
        // Full screen on top of maximized goes back to maximized.
        let maximized = state((900, 700), true);
        assert_eq!(maximized.updated(screen(false, true)), maximized);
        assert_eq!(
            maximized.updated(normal((900, 700), 1.0)),
            state((900, 700), false)
        );
    }

    #[test]
    fn a_window_that_is_not_on_a_screen_is_ignored() {
        let before = state((900, 700), true);
        let hidden = WindowGeometry::from_parts((1280, 800), 1.0, false, false, false);
        assert_eq!(before.updated(hidden), before);
        assert_eq!(before.updated(normal((0, 0), 1.0)), before);
    }

    #[test]
    fn only_a_settled_change_is_saved() {
        let mut window = WindowMemory::new(state((900, 700), false));
        assert_eq!(window.settles_in(0.0, 0.5), None);

        // The maximized size arrives before the maximized state.
        window.observe(normal((2560, 1440), 1.0));
        assert_eq!(window.settles_in(1.0, 0.5), Some(0.5));
        window.observe(WindowGeometry::from_parts(
            (2560, 1440),
            1.0,
            true,
            true,
            false,
        ));
        assert_eq!(window.settles_in(1.25, 0.5), Some(0.5));
        assert_eq!(window.settles_in(1.75, 0.5), Some(0.0));
        assert_eq!(window.settle(), Some(state((900, 700), true)));

        assert_eq!(window.settles_in(2.0, 0.5), None);
        assert_eq!(window.settle(), None);
        // Back where it was already saved.
        window.observe(WindowGeometry::from_parts(
            (2560, 1400),
            1.0,
            true,
            true,
            false,
        ));
        assert_eq!(window.settle(), None);
    }
}
