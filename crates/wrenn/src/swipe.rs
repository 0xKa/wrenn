//! A sideways swipe with two fingers on a touchpad goes back or forward.
//!
//! It arrives as a scroll. A scroll that starts more sideways than up or down is a swipe, and all
//! others are left to the lists.

use rune::{GesturePhase, Mods, Tx, WheelEvent};

use crate::history::Step;
use crate::state::State;

/// How far the fingers have to move, in points: about a centimeter on a touchpad. On Wayland, Rune
/// gives 12 points for each step that a touchpad reports.
const DISTANCE: f32 = 1200.0;

/// The scroll that is going on.
#[derive(Debug, Default)]
pub struct Swipe {
    dx: f32,
    dy: f32,
    /// Since the fingers touched down. Mouse wheels never say so.
    started: bool,
    /// It went to another page already. One swipe is one page, however long it is.
    done: bool,
}

/// Hears every scroll before the lists do. Returns whether it is a swipe, which they then don't get.
pub fn on_wheel(s: &mut State, ev: WheelEvent, tx: &mut Tx) -> bool {
    if !ev.precise || ev.touch || ev.momentum || ev.mods != Mods::NONE {
        return false;
    }
    match ev.phase {
        GesturePhase::Began => {
            s.swipe = Swipe {
                started: true,
                ..Swipe::default()
            };
        }
        GesturePhase::Moved => {}
        GesturePhase::Ended => {
            s.swipe = Swipe::default();
            return false;
        }
    }
    let swipe = &mut s.swipe;
    if !swipe.started {
        return false;
    }
    swipe.dx += ev.dx;
    swipe.dy += ev.dy;
    let (x, y) = (swipe.dx.abs(), swipe.dy.abs());
    if !swipe.done && x <= y {
        return false;
    }
    if swipe.done || x < DISTANCE || x < 2.0 * y {
        // Nothing to draw.
        tx.live_only();
        return true;
    }
    swipe.done = true;
    // The page before comes from the left.
    let step = if swipe.dx > 0.0 {
        Step::Back
    } else {
        Step::Forward
    };
    s.navigate(step, tx);
    true
}
