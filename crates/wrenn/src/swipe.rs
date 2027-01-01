//! A sideways swipe with two fingers on a touchpad goes back or forward.
//!
//! It arrives as a scroll. A scroll that starts more sideways than up or down is a swipe, and all
//! others are left to the lists. An arrow comes in from the side with the fingers, and the page
//! changes when they are lifted, if they went far enough. Moving them back first cancels it.

use std::time::Duration;

use rune::{El, GesturePhase, Mods, Spring, Transition, Tx, WheelEvent, el, icon};

use crate::history::Step;
use crate::icons;
use crate::state::State;
use crate::theme::Tokens;

/// How far the fingers have to move, in points: about a centimeter on a touchpad. On Wayland, Rune
/// gives 12 points for each step that a touchpad reports.
const DISTANCE: f32 = 1200.0;
/// Anything further counts as this far, so the way back to cancel is always short.
const MOST: f32 = 1.25 * DISTANCE;
/// From here on, moving up or down as well doesn't make it a scroll anymore.
const SURE: f32 = 120.0;
/// Fingers that rest for this many seconds cancel it. The window isn't always told that they left,
/// for example when another one opens.
const REST: f64 = 4.0;
/// How long the arrow takes to leave, in seconds.
const LEAVE: f64 = 0.2;

/// The diameter of the arrow's circle.
const CIRCLE: f32 = 32.0;
/// The ring around it when the fingers went far enough.
const RING: f32 = 56.0;
/// The arrow's center, from the side of the window.
const IN: f32 = 100.0;

#[derive(Debug, Default)]
pub struct Swipe {
    /// The fingers are on the touchpad. Mouse wheels never say so.
    touching: bool,
    dx: f32,
    dy: f32,
    /// Which way it goes, once it is surely a swipe. It can't turn into the other one.
    step: Option<Step>,
    /// When the fingers last moved. `None` until the next poll, which knows the time.
    moved_at: Option<f64>,
    arrow: Option<Arrow>,
}

#[derive(Clone, Copy, Debug)]
struct Arrow {
    step: Step,
    /// How far the fingers went, where 1 is enough.
    pull: f32,
    leaving: Option<Leaving>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Leaving {
    /// `None` until the next poll.
    since: Option<f64>,
    /// How far it has left.
    amount: f32,
}

impl Arrow {
    fn is_enough(&self) -> bool {
        self.pull >= 1.0
    }
}

impl Swipe {
    /// A swipe that is going on, for scenes.
    pub fn at(step: Step, pull: f32) -> Self {
        Self {
            touching: true,
            step: Some(step),
            arrow: Some(Arrow {
                step,
                pull,
                leaving: None,
            }),
            ..Self::default()
        }
    }

    /// Ends it, and lets the arrow leave.
    fn end(&mut self) {
        self.touching = false;
        self.step = None;
        if let Some(arrow) = &mut self.arrow {
            arrow.leaving.get_or_insert_default();
        }
    }
}

/// Hears every scroll before the lists do. Returns whether it is a swipe, which they then don't get.
pub fn on_wheel(s: &mut State, ev: WheelEvent, tx: &mut Tx) -> bool {
    if !ev.precise || ev.touch || ev.momentum {
        return false;
    }
    if ev.phase == GesturePhase::Ended {
        return lift(s, ev.cancelled, tx);
    }
    if ev.phase == GesturePhase::Began {
        s.swipe = Swipe {
            touching: ev.mods == Mods::NONE,
            // The last one may still be leaving.
            arrow: s.swipe.arrow.filter(|arrow| arrow.leaving.is_some()),
            ..Swipe::default()
        };
    }
    let swipe = &mut s.swipe;
    if !swipe.touching {
        return false;
    }
    swipe.dx = (swipe.dx + ev.dx).clamp(-MOST, MOST);
    swipe.dy += ev.dy;
    let step = match swipe.step {
        Some(step) => step,
        None if swipe.dx.abs() <= swipe.dy.abs() => return false,
        None if swipe.dx.abs() < SURE => {
            // Nothing to draw yet.
            tx.live_only();
            return true;
        }
        // The page before comes from the left.
        None if swipe.dx > 0.0 => Step::Back,
        None => Step::Forward,
    };
    swipe.step = Some(step);
    swipe.moved_at = None;
    let pull = match step {
        Step::Back => swipe.dx,
        Step::Forward => -swipe.dx,
    };
    if s.can_navigate(step) {
        s.swipe.arrow = Some(Arrow {
            step,
            pull: (pull / DISTANCE).max(0.0),
            leaving: None,
        });
        tx.request_poll();
    } else {
        tx.live_only();
    }
    true
}

/// The fingers left the touchpad.
fn lift(s: &mut State, cancelled: bool, tx: &mut Tx) -> bool {
    let Some(step) = s.swipe.step else {
        s.swipe.end();
        return false;
    };
    let enough = s
        .swipe
        .arrow
        .is_some_and(|arrow| arrow.leaving.is_none() && arrow.is_enough());
    s.swipe.end();
    if enough && !cancelled {
        s.navigate(step, tx);
    }
    tx.request_poll();
    true
}

impl State {
    /// Moves the arrow that is leaving to `now`. Returns whether it changed, and whether it needs
    /// another frame.
    pub fn update_swipe(&mut self, now: f64, still: bool, tx: &mut Tx) -> (bool, bool) {
        let swipe = &mut self.swipe;
        if swipe.touching && swipe.step.is_some() {
            let left = *swipe.moved_at.get_or_insert(now) + REST - now;
            if left > 0.0 {
                tx.wake_after(Duration::from_secs_f64(left));
            } else {
                swipe.end();
            }
        }
        let Some(leaving) = swipe
            .arrow
            .as_mut()
            .and_then(|arrow| arrow.leaving.as_mut())
        else {
            return (false, false);
        };
        let since = *leaving.since.get_or_insert(now);
        leaving.amount = ((now - since) / LEAVE) as f32;
        if still || leaving.amount >= 1.0 {
            swipe.arrow = None;
            return (true, false);
        }
        (true, true)
    }
}

/// The arrow at the side of a window `height` high.
pub fn arrow(s: &State, height: f32, t: &Tokens) -> Option<El> {
    let arrow = s.swipe.arrow?;
    let enough = arrow.is_enough();
    let pull = arrow.pull.min(1.0);
    let left = arrow.leaving.map_or(0.0, |leaving| leaving.amount);
    // It slides out again, unless it did its work. Then it fades where it is.
    let place = match (s.reduced_motion.get(), enough) {
        (true, _) | (_, true) => 1.0,
        _ => pull * (1.0 - left * left),
    };
    let ring = CIRCLE + (RING - CIRCLE) * pull * if enough { 1.0 + 0.3 * left } else { 1.0 - left };
    let center = (IN + RING / 2.0) * place - RING / 2.0;
    let x = Some(center - RING / 2.0);
    let (x, right, image) = match arrow.step {
        Step::Back => (x, None, &icons::CHEV_LEFT),
        Step::Forward => (None, x, &icons::CHEV_RIGHT),
    };
    let (fill, line, ink) = if enough {
        (t.accent, t.accent, t.on_accent)
    } else {
        (t.lifted, t.line, t.ink)
    };
    let middle = |size: f32| (RING - size) / 2.0;
    let round = |key: &'static str, size: f32| {
        el().key(key)
            .pin(Some(middle(size)), Some(middle(size)), None, None)
            .size(size, size)
            .radius(size / 2.0)
    };
    Some(
        el().key("swipe-arrow")
            .pin(x, Some((height - RING) / 2.0), right, None)
            .size(RING, RING)
            .inert()
            .a11y_hidden()
            // Every step is drawn here, so Rune must not ease or fade anything too.
            .motion(Spring::NONE)
            .instant_entrances()
            .transition(Transition::none())
            .opacity(1.0 - left)
            .opacity_motion(Spring::NONE)
            .child(
                round("swipe-ring", ring)
                    .motion(Spring::NONE)
                    .fill(t.accent.alpha(0.28)),
            )
            .child(
                round("swipe-circle", CIRCLE)
                    .center()
                    .fill(fill)
                    .border(1.0, line)
                    .box_shadow(t.shadow_contact)
                    .child(icon(image, 16.0).color(ink)),
            ),
    )
}
