//! The moving parts Wrenn draws itself: the view switcher, the play button and the seek bar.
//!
//! [`Motion::update`] runs in every poll. It notices what changed, and says whether another frame is
//! needed. The views only read where things are now, so nothing runs while nothing moves.

use crate::state::Tab;

/// How long the wave takes to reach the view that was opened, in seconds.
const TRAVEL: f64 = 0.29;
/// When the string is still again.
const SETTLED: f64 = 0.95;
/// The figure waits a moment, so it unfolds as the wave arrives.
const UNFOLD_DELAY: f64 = 0.06;
const UNFOLD: f64 = 0.38;
/// How fast the paper plane folds, as the rate of an exponential.
const PLANE_RATE: f64 = 12.0;
const PLANE_TIME: f64 = 0.5;
/// How long the folded corner takes to turn over further.
const LIFT: f64 = 0.2;
/// How long the pleats take to rise once the song has been measured.
const RISE: f64 = 0.35;

/// An entry of the view switcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Small windows only.
    Queue,
    View(Tab),
}

/// Where the wave under the open view is, and the figure that stands on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switcher {
    /// Where the wave came from. `None` if there was no open view, as in Settings.
    pub from: Option<Place>,
    /// The open view. `None` leaves the string flat.
    pub to: Option<Place>,
    /// How far the wave is from `from` to `to`.
    pub travel: f32,
    /// The height of the wave, where 1 is at rest.
    pub height: f32,
    /// How far the wave has still to run along the string, in radians.
    pub phase: f32,
    /// How far the figure has unfolded from a flat square.
    pub unfold: f32,
    /// The bounce of the figure after the wave arrived, `-1.0..=1.0`.
    pub bounce: f32,
}

impl Switcher {
    pub fn resting(to: Option<Place>) -> Self {
        Self {
            from: to,
            to,
            travel: 1.0,
            height: if to.is_some() { 1.0 } else { 0.0 },
            phase: 0.0,
            unfold: 1.0,
            bounce: 0.0,
        }
    }

    fn at(from: Option<Place>, to: Option<Place>, elapsed: f64) -> Self {
        if elapsed >= SETTLED {
            return Self::resting(to);
        }
        let travel = ease_out(elapsed / TRAVEL) as f32;
        let after = (elapsed - TRAVEL).max(0.0);
        let ring = ((-7.0 * after).exp() * (38.0 * after).cos()) as f32;
        let left = (1.0 - elapsed / SETTLED) as f32;
        let arrived = elapsed >= TRAVEL;
        let height = match (from, to) {
            (_, None) => 1.0 - travel,
            (None, Some(_)) => travel,
            _ if arrived => 1.0 + 0.45 * ring,
            _ => 1.0 + 0.45 * travel,
        };
        Self {
            from,
            to,
            travel: if from.is_none() || to.is_none() {
                1.0
            } else {
                travel
            },
            height,
            phase: left * left * 14.0,
            unfold: ease_out((elapsed - UNFOLD_DELAY) / UNFOLD) as f32,
            bounce: if arrived && from.is_some() { ring } else { 0.0 },
        }
    }
}

#[derive(Debug)]
struct Switch {
    from: Option<Place>,
    to: Option<Place>,
    started: Option<f64>,
}

#[derive(Debug)]
struct Fold {
    from: f32,
    /// Whether it folds towards 1.
    on: bool,
    started: Option<f64>,
}

/// What the window shows, as far as the moving parts care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The layout for small windows, which has one more place.
    pub small: bool,
    pub place: Option<Place>,
    pub playing: bool,
    /// Whether the current song's loudness is known.
    pub measured: bool,
    /// Whether the pointer is on the folded corner of the rail.
    pub corner_hovered: bool,
}

#[derive(Debug, Default)]
pub struct Motion {
    now: f64,
    small: bool,
    switch: Option<Switch>,
    fold: Option<Fold>,
    corner: Option<Fold>,
    rise: Option<(bool, Option<f64>)>,
}

/// What [`Motion::update`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// The view has to be drawn again.
    pub changed: bool,
    /// Another frame is needed after this one.
    pub moving: bool,
}

impl Motion {
    /// Moves everything to `now`. What is seen for the first time doesn't move, and with `still`
    /// (reduced motion) nothing does.
    pub fn update(&mut self, now: f64, shown: Shown, still: bool) -> Step {
        let was_moving = self.moving();
        self.now = now;

        let start = (!still).then_some(now);
        let place = self.switcher().map_or(shown.place, |s| {
            // A switch in the middle of another starts where the wave is nearest to.
            if s.travel < 0.5 { s.from } else { s.to }
        });
        let switched = match &self.switch {
            Some(switch) => switch.to != shown.place,
            None => true,
        };
        if switched {
            // Another layout has its places elsewhere, so nothing can travel there.
            let same_layout = self.small == shown.small;
            self.switch = Some(Switch {
                from: place,
                to: shown.place,
                started: start.filter(|_| self.switch.is_some() && same_layout),
            });
        }
        self.small = shown.small;

        let fold = self.plane_fold();
        let toggled = self.fold.as_ref().map(|f| f.on) != Some(shown.playing);
        if toggled {
            self.fold = Some(Fold {
                from: fold,
                on: shown.playing,
                started: start.filter(|_| self.fold.is_some()),
            });
        }

        let lift = self.corner_lift();
        let hovered = self.corner.as_ref().map(|c| c.on) != Some(shown.corner_hovered);
        if hovered {
            self.corner = Some(Fold {
                from: lift,
                on: shown.corner_hovered,
                started: start.filter(|_| self.corner.is_some()),
            });
        }

        let measured = self.rise.map(|(measured, _)| measured) != Some(shown.measured);
        if measured {
            let first = self.rise.is_none();
            self.rise = Some((shown.measured, start.filter(|_| shown.measured && !first)));
        }

        if still {
            self.stop();
        }
        let moving = self.moving();
        if !moving {
            self.stop();
        }
        Step {
            changed: was_moving || switched || toggled || hovered || measured,
            moving,
        }
    }

    fn stop(&mut self) {
        if let Some(switch) = &mut self.switch {
            switch.started = None;
        }
        if let Some(fold) = &mut self.fold {
            fold.started = None;
        }
        if let Some(corner) = &mut self.corner {
            corner.started = None;
        }
        if let Some((_, started)) = &mut self.rise {
            *started = None;
        }
    }

    fn elapsed(&self, started: Option<f64>) -> Option<f64> {
        started.map(|t| (self.now - t).max(0.0))
    }

    fn moving(&self) -> bool {
        let running = |started: Option<f64>, time: f64| {
            self.elapsed(started).is_some_and(|elapsed| elapsed < time)
        };
        running(self.switch.as_ref().and_then(|s| s.started), SETTLED)
            || running(self.fold.as_ref().and_then(|f| f.started), PLANE_TIME)
            || running(self.corner.as_ref().and_then(|c| c.started), LIFT)
            || running(self.rise.and_then(|(_, started)| started), RISE)
    }

    /// `None` before the first [`Motion::update`].
    pub fn switcher(&self) -> Option<Switcher> {
        let switch = self.switch.as_ref()?;
        Some(match self.elapsed(switch.started) {
            Some(elapsed) => Switcher::at(switch.from, switch.to, elapsed),
            None => Switcher::resting(switch.to),
        })
    }

    /// The play button: 0 is the paper plane, 1 the two pause bars.
    pub fn plane_fold(&self) -> f32 {
        let Some(fold) = &self.fold else {
            return 0.0;
        };
        let to = if fold.on { 1.0 } else { 0.0 };
        match self.elapsed(fold.started) {
            Some(elapsed) if elapsed < PLANE_TIME => {
                to + (fold.from - to) * (-PLANE_RATE * elapsed).exp() as f32
            }
            _ => to,
        }
    }

    /// How far the folded corner of the rail is turned over, from 0 at rest to 1 under the pointer.
    pub fn corner_lift(&self) -> f32 {
        let Some(corner) = &self.corner else {
            return 0.0;
        };
        let to = if corner.on { 1.0 } else { 0.0 };
        match self.elapsed(corner.started) {
            Some(elapsed) => corner.from + (to - corner.from) * ease_out(elapsed / LIFT) as f32,
            None => to,
        }
    }

    /// Puts the corner down at once, because the other one takes its place.
    pub fn drop_corner(&mut self) {
        self.corner = None;
    }

    /// How far the pleats of the seek bar have risen.
    pub fn pleat_rise(&self) -> f32 {
        match self.rise {
            Some((true, started)) => self
                .elapsed(started)
                .map_or(1.0, |elapsed| ease_out(elapsed / RISE) as f32),
            _ => 0.0,
        }
    }
}

/// Fast at first, and gentle at the end.
fn ease_out(x: f64) -> f64 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONGS: Option<Place> = Some(Place::View(Tab::Songs));
    const ARTISTS: Option<Place> = Some(Place::View(Tab::Artists));

    fn shown(place: Option<Place>, playing: bool) -> Shown {
        Shown {
            small: false,
            place,
            playing,
            measured: false,
            corner_hovered: false,
        }
    }

    #[test]
    fn the_corner_lifts_and_falls_back_from_where_it_is() {
        let mut m = Motion::default();
        let mut step = |now: f64, corner_hovered| {
            let shown = Shown {
                corner_hovered,
                ..shown(SONGS, false)
            };
            (m.update(now, shown, false).moving, m.corner_lift())
        };
        assert_eq!(step(0.0, false), (false, 0.0));
        assert_eq!(step(1.0, true), (true, 0.0));
        let (_, half) = step(1.05, true);
        assert!(half > 0.3 && half < 0.9);
        assert_eq!(step(1.05, false), (true, half));
        assert_eq!(step(1.3, false), (false, 0.0));
    }

    #[test]
    fn nothing_moves_on_the_first_frame_or_at_rest() {
        let mut m = Motion::default();
        let first = m.update(1.0, shown(SONGS, true), false);
        assert!(first.changed && !first.moving);
        assert_eq!(m.switcher(), Some(Switcher::resting(SONGS)));
        assert_eq!(m.plane_fold(), 1.0);
        assert_eq!(m.update(2.0, shown(SONGS, true), false), Step::default());
    }

    #[test]
    fn the_wave_travels_to_the_opened_view_and_comes_to_rest() {
        let mut m = Motion::default();
        m.update(0.0, shown(SONGS, false), false);
        assert!(m.update(1.0, shown(ARTISTS, false), false).moving);
        let start = m.switcher().unwrap();
        assert_eq!((start.from, start.to), (SONGS, ARTISTS));
        assert_eq!((start.travel, start.unfold), (0.0, 0.0));
        m.update(1.2, shown(ARTISTS, false), false);
        let mid = m.switcher().unwrap();
        assert!(mid.travel > 0.5 && mid.travel < 1.0 && mid.unfold > 0.0);
        // The last frame draws everything at rest, and then there are no more.
        let last = m.update(2.0, shown(ARTISTS, false), false);
        assert!(last.changed && !last.moving);
        assert_eq!(m.switcher(), Some(Switcher::resting(ARTISTS)));
        assert_eq!(m.update(2.1, shown(ARTISTS, false), false), Step::default());
    }

    #[test]
    fn without_an_open_view_the_string_goes_flat() {
        let mut m = Motion::default();
        m.update(0.0, shown(SONGS, false), false);
        m.update(1.0, shown(None, false), false);
        assert_eq!(m.switcher().unwrap().height, 1.0);
        m.update(3.0, shown(None, false), false);
        assert_eq!(m.switcher().unwrap().height, 0.0);
        m.update(4.0, shown(ARTISTS, false), false);
        let back = m.switcher().unwrap();
        assert_eq!((back.height, back.travel), (0.0, 1.0));
    }

    #[test]
    fn a_changed_layout_moves_nothing() {
        let mut m = Motion::default();
        m.update(0.0, shown(SONGS, false), false);
        let small = Shown {
            small: true,
            ..shown(Some(Place::Queue), false)
        };
        assert!(!m.update(1.0, small, false).moving);
        assert_eq!(m.switcher(), Some(Switcher::resting(Some(Place::Queue))));
    }

    #[test]
    fn reduced_motion_switches_at_once() {
        let mut m = Motion::default();
        m.update(0.0, shown(SONGS, false), true);
        let mut now = shown(ARTISTS, true);
        now.measured = true;
        let step = m.update(1.0, now, true);
        assert!(step.changed && !step.moving);
        assert_eq!(m.switcher(), Some(Switcher::resting(ARTISTS)));
        assert_eq!((m.plane_fold(), m.pleat_rise()), (1.0, 1.0));
    }

    #[test]
    fn the_plane_turns_around_where_it_is() {
        let mut m = Motion::default();
        m.update(0.0, shown(SONGS, false), false);
        m.update(1.0, shown(SONGS, true), false);
        m.update(1.05, shown(SONGS, true), false);
        let half = m.plane_fold();
        assert!(half > 0.3 && half < 0.7);
        m.update(1.05, shown(SONGS, false), false);
        assert_eq!(m.plane_fold(), half);
        m.update(1.6, shown(SONGS, false), false);
        assert_eq!(m.plane_fold(), 0.0);
    }

    #[test]
    fn pleats_rise_once_the_song_is_measured() {
        let mut m = Motion::default();
        let mut now = shown(SONGS, true);
        m.update(0.0, now, false);
        assert_eq!(m.pleat_rise(), 0.0);
        now.measured = true;
        assert!(m.update(1.0, now, false).moving);
        assert_eq!(m.pleat_rise(), 0.0);
        m.update(2.0, now, false);
        assert_eq!(m.pleat_rise(), 1.0);
        // The next song isn't measured yet.
        now.measured = false;
        assert!(!m.update(3.0, now, false).moving);
        assert_eq!(m.pleat_rise(), 0.0);
    }
}
