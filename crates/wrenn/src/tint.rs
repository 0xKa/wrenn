//! The colors the window has now: those of the playing song's cover, or a fade to them.

use std::cell::RefCell;
use std::rc::Rc;

use wrenn_core::CoverColors;

use crate::motion::Step;
use crate::theme::{Look, Tokens, tinted, tokens};

/// How long the colors of the next cover take, in seconds.
const FADE: f64 = 0.7;

/// Both appearances fade, so switching between light and dark needs nothing extra.
#[derive(Clone, Copy)]
struct Pair {
    dark: Tokens,
    light: Tokens,
}

impl Pair {
    fn new(colors: Option<CoverColors>) -> Self {
        Self {
            dark: tinted(true, colors),
            light: tinted(false, colors),
        }
    }

    fn mix(&self, to: &Self, t: f32) -> Self {
        Self {
            dark: self.dark.mix(&to.dark, t),
            light: self.light.mix(&to.light, t),
        }
    }
}

pub struct Tint {
    /// `None` until the first [`Tint::update`], which doesn't fade.
    colors: Option<Option<CoverColors>>,
    from: Pair,
    to: Pair,
    started: Option<f64>,
    now: f64,
    /// The look of the last frame, kept for as long as it fits.
    look: RefCell<Option<Rc<Look>>>,
}

impl Default for Tint {
    fn default() -> Self {
        let neutral = Pair {
            dark: tokens(true),
            light: tokens(false),
        };
        Self {
            colors: None,
            from: neutral,
            to: neutral,
            started: None,
            now: 0.0,
            look: RefCell::new(None),
        }
    }
}

impl Tint {
    /// Fades to `colors`, or changes to them at once with `still` (reduced motion).
    pub fn update(&mut self, now: f64, colors: Option<CoverColors>, still: bool) -> Step {
        self.now = now;
        let was_fading = self.started.is_some();
        let recolored = self.colors != Some(colors);
        if recolored {
            self.from = self.pair();
            self.to = Pair::new(colors);
            let first = self.colors.replace(colors).is_none();
            self.started = (!first).then_some(now);
        }
        if still || self.progress() >= 1.0 {
            self.started = None;
        }
        let changed = was_fading || recolored;
        if changed {
            self.look.replace(None);
        }
        Step {
            changed,
            moving: self.started.is_some(),
        }
    }

    fn progress(&self) -> f64 {
        self.started
            .map_or(1.0, |t| ((self.now - t) / FADE).clamp(0.0, 1.0))
    }

    fn pair(&self) -> Pair {
        let x = self.progress() as f32;
        if x >= 1.0 {
            return self.to;
        }
        self.from.mix(&self.to, x * x * (3.0 - 2.0 * x))
    }

    pub fn look(&self, dark: bool) -> Rc<Look> {
        let mut look = self.look.borrow_mut();
        if let Some(look) = look.as_ref().filter(|look| look.t.dark == dark) {
            return Rc::clone(look);
        }
        let pair = self.pair();
        let new = Rc::new(Look::new(if dark { pair.dark } else { pair.light }));
        *look = Some(Rc::clone(&new));
        new
    }
}

#[cfg(test)]
mod tests {
    use wrenn_core::HueChroma;

    use super::*;

    const TEAL_AND_RED: Option<CoverColors> = Some(CoverColors {
        main: HueChroma {
            hue: 3.4,
            chroma: 0.07,
        },
        second: Some(HueChroma {
            hue: 0.5,
            chroma: 0.16,
        }),
    });

    #[test]
    fn the_first_colors_are_there_at_once_and_later_ones_fade_in() {
        let mut tint = Tint::default();
        assert!(!tint.update(0.0, None, false).moving);
        let neutral = tint.look(true).t;
        assert_eq!(neutral.desk, tokens(true).desk);

        assert!(tint.update(1.0, TEAL_AND_RED, false).moving);
        assert_eq!(tint.look(true).t.desk, neutral.desk);
        tint.update(1.35, TEAL_AND_RED, false);
        let half = tint.look(true).t;
        // Another song in the middle of the fade goes on from there.
        tint.update(1.35, None, false);
        assert_eq!(tint.look(true).t.accent, half.accent);
        let last = tint.update(3.0, None, false);
        assert!(last.changed && !last.moving);
        assert_eq!(tint.look(true).t.accent, neutral.accent);
        assert_eq!(tint.update(3.1, None, false), Step::default());
    }

    #[test]
    fn reduced_motion_has_no_fade() {
        let mut tint = Tint::default();
        tint.update(0.0, None, true);
        let step = tint.update(1.0, TEAL_AND_RED, true);
        assert!(step.changed && !step.moving);
        let target = tinted(false, TEAL_AND_RED);
        assert_eq!(tint.look(false).t.accent, target.accent);
    }

    #[test]
    fn a_look_is_built_once_while_nothing_changes() {
        let mut tint = Tint::default();
        tint.update(0.0, TEAL_AND_RED, false);
        let look = tint.look(true);
        assert!(Rc::ptr_eq(&look, &tint.look(true)));
        assert!(!tint.look(false).t.dark);
        tint.update(1.0, TEAL_AND_RED, false);
        assert!(!Rc::ptr_eq(&look, &tint.look(true)));
    }
}
