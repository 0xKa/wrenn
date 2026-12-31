//! How a track is brought to its level. See "Track levels" in `docs/audio.md`.
//!
//! Two gains multiplied make the level. The *filter* is part of the track's audio, so the track after it
//! isn't affected, but a change is heard late. The *trim* is part of the output, so a change is
//! heard at once, but it also reaches whatever else is waiting to be heard. A new level therefore
//! goes to the trim first. Once it stands, the gain moves over to the filter, slowly enough that
//! hearing one side late makes no audible difference, until the trim is back at 1.

use std::time::{Duration, Instant};

/// How long a level has to stand before the filter takes it over.
const SETTLES_AFTER: Duration = Duration::from_millis(500);

/// How much the filter's level grows or shrinks in a second of playback. That is 2 dB, so 0.3 s of
/// delay is an error of 0.6 dB.
const GLIDE_PER_SECOND: f64 = 1.08;

/// mpv's upper limit for its volume, in percent.
pub const MAX_OUTPUT: f64 = 1000.0;

/// The gains of the current track. They are percentages on mpv's volume curve, which is a power, so
/// they multiply like the gains do.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackLevel {
    /// The level the track should have.
    target: f64,
    /// The filter's level.
    filter: f64,
    /// The filter's level after mpv recreates it, which it does on a seek.
    recreated: f64,
    /// The output's part, where 1 is none.
    trim: f64,
    /// Whether the end of the previous track is still being heard.
    waiting: bool,
    changed_at: Option<Instant>,
    position: Option<f64>,
}

impl TrackLevel {
    /// A track that has `level` built in and starts with a neutral output.
    pub fn new(level: u8) -> Self {
        let level = f64::from(level);
        Self {
            target: level,
            filter: level,
            recreated: level,
            trim: 1.0,
            waiting: false,
            changed_at: None,
            position: None,
        }
    }

    /// The track with `level` built in has started, but the end of this one is still being heard.
    pub fn advance(&mut self, level: u8) {
        // Above 1, the trim would make the new track too loud. Below 1, the end of this one would
        // get too loud without it.
        let trim = self.trim.min(1.0);
        *self = Self {
            trim,
            waiting: true,
            ..Self::new(level)
        };
    }

    /// Nothing of the previous track is left to be heard.
    pub fn heard(&mut self) {
        if self.waiting {
            self.waiting = false;
            self.update_trim();
        }
    }

    pub fn filter(&self) -> f64 {
        self.filter
    }

    pub fn trim(&self) -> f64 {
        self.trim
    }

    pub fn set(&mut self, level: u8, now: Instant) {
        self.target = f64::from(level);
        self.changed_at = Some(now);
        if self.filter == 0.0 && level > 0 {
            // Silence can't be turned up. `needs_recreating` is true now.
            self.filter = self.target;
        }
        self.update_trim();
    }

    /// Moves the filter on after playing up to `position` seconds. Returns whether it changed.
    pub fn play_to(&mut self, position: f64, now: Instant) -> bool {
        let played = position - self.position.replace(position).unwrap_or(position);
        let settled = self
            .changed_at
            .is_none_or(|at| now.duration_since(at) >= SETTLES_AFTER);
        if self.waiting
            || !settled
            || self.target == 0.0
            || self.filter == self.target
            || !(0.0..1.0).contains(&played)
        {
            return false;
        }
        let step = GLIDE_PER_SECOND.powf(played);
        self.filter = if self.filter < self.target {
            (self.filter * step).min(self.target)
        } else {
            (self.filter / step).max(self.target)
        };
        self.update_trim();
        true
    }

    /// Whether the filter has to be recreated at its level now, so that mpv recreating it later
    /// can't make the track louder than 100.
    pub fn needs_recreating(&self) -> bool {
        self.recreated * self.trim > 100.001 || (self.recreated == 0.0 && self.filter > 0.0)
    }

    /// Whether recreating the filter would change its level.
    pub fn is_recreated_differently(&self) -> bool {
        self.recreated != self.filter
    }

    pub fn recreated(&mut self) {
        self.recreated = self.filter;
    }

    fn update_trim(&mut self) {
        let trim = if self.filter == self.target {
            1.0
        } else {
            (self.target / self.filter).min(MAX_OUTPUT / 100.0)
        };
        // Louder has to wait until the previous track is over.
        self.trim = if self.waiting {
            trim.min(self.trim)
        } else {
            trim
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATER: Duration = Duration::from_secs(1);

    fn heard(level: &TrackLevel) -> f64 {
        level.filter() * level.trim()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_change_is_immediate_and_then_moves_to_the_filter() {
        let now = Instant::now();
        let mut level = TrackLevel::new(80);
        level.set(40, now);
        assert_eq!((level.filter(), level.trim()), (80.0, 0.5));
        level.play_to(1.0, now);
        assert!(!level.play_to(1.1, now), "it may still be dragged");

        let mut position = 1.1;
        while level.trim() != 1.0 {
            position += 0.08;
            let before = level.filter();
            assert!(level.play_to(position, now + LATER));
            assert!(close(heard(&level), 40.0));
            // 0.3 s late, it is off by less than what 0.3 s of the glide amounts to.
            assert!(before / level.filter() < 1.01);
        }
        assert_eq!(level.filter(), 40.0);
        assert!((9.0..11.0).contains(&position), "{position}");
        assert!(!level.play_to(position + 0.1, now + LATER));
    }

    #[test]
    fn a_recreated_filter_is_never_louder_than_100() {
        let now = Instant::now();
        let mut level = TrackLevel::new(80);
        level.set(20, now);
        level.play_to(0.0, now);
        for tick in 1..2000 {
            level.play_to(f64::from(tick) * 0.08, now + LATER);
        }
        assert_eq!((level.filter(), level.trim()), (20.0, 1.0));
        assert!(!level.needs_recreating());
        level.set(100, now + LATER);
        assert_eq!(level.trim(), 5.0);
        assert!(level.needs_recreating());
        level.recreated();
        assert!(!level.needs_recreating());
    }

    #[test]
    fn a_new_track_is_never_louder_than_its_level() {
        let now = Instant::now();
        // The old one was just turned down, so its end needs the trim.
        let mut level = TrackLevel::new(80);
        level.set(20, now);
        level.advance(60);
        assert_eq!((level.filter(), level.trim()), (60.0, 0.25));
        level.set(90, now);
        assert_eq!(level.trim(), 0.25, "louder waits");
        level.set(6, now);
        assert!(close(level.trim(), 0.1), "quieter doesn't");
        level.set(60, now);
        level.heard();
        assert_eq!(level.trim(), 1.0);

        // The old one was just turned up.
        level.set(100, now);
        assert!(level.trim() > 1.0);
        level.advance(50);
        assert_eq!((level.filter(), level.trim()), (50.0, 1.0));
    }

    #[test]
    fn silence_can_be_left() {
        let now = Instant::now();
        let mut level = TrackLevel::new(50);
        level.set(0, now);
        assert_eq!(level.trim(), 0.0);
        level.play_to(1.0, now);
        assert!(
            !level.play_to(1.1, now + LATER),
            "only the output is silent"
        );
        level.set(50, now);
        assert_eq!((level.filter(), level.trim()), (50.0, 1.0));

        let mut level = TrackLevel::new(0);
        level.set(30, now);
        assert!(level.needs_recreating());
        assert_eq!(heard(&level), 30.0);
    }
}
