//! Which volume each song plays at.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The volume on first launch. Below 100, so a quiet song can still be turned up.
pub const DEFAULT_VOLUME: u8 = 75;

/// The volumes songs were given, and the one every other song plays at.
///
/// An adjustment counts at once but is only settled, and then saved, when it stops changing, so
/// dragging the slider writes to the database once.
pub struct Volumes {
    base: u8,
    own: HashMap<PathBuf, u8>,
    adjusting: Option<(PathBuf, u8)>,
    base_changed: bool,
    settles_at: Option<f64>,
}

/// What an adjustment came to.
#[derive(Debug, PartialEq, Eq)]
pub struct Settled {
    /// The song whose own volume changed, and its new one. `None` if it has none anymore.
    pub song: Option<(PathBuf, Option<u8>)>,
    pub base_changed: bool,
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            base: DEFAULT_VOLUME,
            own: HashMap::new(),
            adjusting: None,
            base_changed: false,
            settles_at: None,
        }
    }
}

impl Volumes {
    /// The volume of songs without their own.
    pub fn base(&self) -> u8 {
        self.base
    }

    pub fn set_base(&mut self, volume: u8) {
        self.base = volume;
        self.base_changed = true;
        self.settles_at = None;
    }

    /// Takes over what was stored.
    pub fn load(&mut self, own: HashMap<PathBuf, u8>) {
        self.own = own;
    }

    pub fn restore_base(&mut self, volume: u8) {
        self.base = volume;
    }

    pub fn has_own(&self, song: &Path) -> bool {
        self.own.contains_key(song) || self.adjusting.as_ref().is_some_and(|(p, _)| p == song)
    }

    /// The volume `song` starts at.
    pub fn of(&self, song: &Path) -> u8 {
        match &self.adjusting {
            // Silence is only for now. See `settle`.
            Some((path, volume)) if path == song && *volume > 0 => *volume,
            _ => self.own.get(song).copied().unwrap_or(self.base),
        }
    }

    /// Moves a song's volume along to its new name. Returns what is stored for it.
    pub fn renamed(&mut self, from: &Path, to: &Path) -> Option<u8> {
        if let Some((song, _)) = &mut self.adjusting
            && song == from
        {
            *song = to.to_owned();
        }
        let own = self.own.remove(from);
        match own {
            Some(volume) => self.own.insert(to.to_owned(), volume),
            None => self.own.remove(to),
        };
        own
    }

    pub fn adjust(&mut self, song: &Path, volume: u8) {
        self.adjusting = Some((song.to_owned(), volume));
        self.settles_at = None;
    }

    /// Seconds until the last change has stood for `delay_s`. `None` when nothing is waiting.
    pub fn settles_in(&mut self, now_s: f64, delay_s: f64) -> Option<f64> {
        if self.adjusting.is_none() && !self.base_changed {
            return None;
        }
        let at = *self.settles_at.get_or_insert(now_s + delay_s);
        Some((at - now_s).max(0.0))
    }

    /// Accepts the change being made. `None` if nothing changed in the end.
    pub fn settle(&mut self) -> Option<Settled> {
        self.settles_at = None;
        let mut settled = Settled {
            song: None,
            base_changed: std::mem::take(&mut self.base_changed),
        };
        // A song that is remembered as silent would seem broken, so it keeps the volume it had.
        if let Some((song, volume)) = self.adjusting.take().filter(|(_, volume)| *volume > 0) {
            if self.base == 0 {
                // Left at 0 when there was one volume for all songs. Every other song would stay
                // silent, however often the slider is raised.
                self.base = volume;
                settled.base_changed = true;
            }
            // The volume of the others isn't its own, so it follows theirs again.
            let own = (volume != self.base).then_some(volume);
            let before = match own {
                Some(volume) => self.own.insert(song.clone(), volume),
                None => self.own.remove(&song),
            };
            if before != own {
                settled.song = Some((song, own));
            }
        }
        (settled.song.is_some() || settled.base_changed).then_some(settled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "/music/a.flac";
    const B: &str = "/music/b.flac";

    fn song(path: &str, own: Option<u8>) -> Option<Settled> {
        Some(Settled {
            song: Some((PathBuf::from(path), own)),
            base_changed: false,
        })
    }

    #[test]
    fn only_the_adjusted_song_changes_and_only_the_last_value_is_saved() {
        let (a, b) = (Path::new(A), Path::new(B));
        let mut volumes = Volumes::default();
        assert_eq!(volumes.settle(), None);
        for volume in [60, 0, 90, 12, 40] {
            volumes.adjust(a, volume);
        }
        assert_eq!((volumes.of(a), volumes.of(b)), (40, 75));
        assert_eq!(volumes.settle(), song(A, Some(40)));
        assert_eq!((volumes.of(a), volumes.of(b)), (40, 75));

        // Back where it was, so there's nothing to save.
        volumes.adjust(a, 80);
        volumes.adjust(a, 40);
        assert_eq!(volumes.settle(), None);
    }

    #[test]
    fn a_song_at_the_volume_of_the_others_follows_them() {
        let a = Path::new(A);
        let mut volumes = Volumes::default();
        volumes.adjust(a, 40);
        volumes.settle();
        volumes.set_base(60);
        assert_eq!(volumes.of(a), 40);
        assert_eq!(
            volumes.settle(),
            Some(Settled {
                song: None,
                base_changed: true
            })
        );
        volumes.adjust(a, 60);
        assert_eq!(volumes.settle(), song(A, None));
        assert!(!volumes.has_own(a));
        volumes.set_base(30);
        assert_eq!(volumes.of(a), 30);
    }

    #[test]
    fn silence_is_not_remembered() {
        let a = Path::new(A);
        let mut volumes = Volumes::default();
        volumes.adjust(a, 40);
        volumes.settle();
        volumes.adjust(a, 0);
        assert_eq!(volumes.settle(), None);
        assert_eq!(volumes.of(a), 40);
    }

    #[test]
    fn raising_a_song_when_all_are_silent_raises_all() {
        let mut volumes = Volumes::default();
        volumes.restore_base(0);
        volumes.adjust(Path::new(A), 50);
        assert_eq!(
            volumes.settle(),
            Some(Settled {
                song: None,
                base_changed: true
            })
        );
        assert_eq!(volumes.of(Path::new(B)), 50);
    }

    #[test]
    fn each_change_restarts_the_wait() {
        let mut volumes = Volumes::default();
        assert_eq!(volumes.settles_in(0.0, 0.5), None);
        volumes.adjust(Path::new(A), 40);
        assert_eq!(volumes.settles_in(1.0, 0.5), Some(0.5));
        assert_eq!(volumes.settles_in(1.25, 0.5), Some(0.25));
        volumes.adjust(Path::new(A), 41);
        assert_eq!(volumes.settles_in(1.25, 0.5), Some(0.5));
        assert_eq!(volumes.settles_in(2.0, 0.5), Some(0.0));
        volumes.settle();
        assert_eq!(volumes.settles_in(3.0, 0.5), None);
    }

    #[test]
    fn a_volume_moves_along_when_its_song_is_renamed() {
        let (a, b) = (Path::new(A), Path::new(B));
        let mut volumes = Volumes::default();
        volumes.load([(a.to_owned(), 40), (b.to_owned(), 10)].into());
        // Being changed right now, which counts for the new name too.
        volumes.adjust(a, 30);
        assert_eq!(volumes.renamed(a, b), Some(40));
        assert_eq!((volumes.of(a), volumes.of(b)), (75, 30));
        assert_eq!(volumes.settle(), song(B, Some(30)));

        // The song that had the name before is gone, and so is its volume.
        assert_eq!(volumes.renamed(a, b), None);
        assert_eq!(volumes.of(b), 75);
    }
}
