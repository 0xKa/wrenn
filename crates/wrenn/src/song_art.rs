//! What Wrenn finds out about the playing song for the way the window looks: the colors of its cover
//! and how loud it is along the way.
//!
//! Background threads find it out (see [`crate::worker`]). Until they have, the window keeps the last
//! colors and the seek bar is plain.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use rune::{Spring, Tx};
use wrenn_core::{CoverColors, CoverId, TrackId};

use crate::motion::{Place, Shown, Switcher};
use crate::settings::{AdaptiveColors, SettingChange};
use crate::state::State;
use crate::theme::Tints;
use crate::ui::LayoutMode;

#[derive(Default)]
pub struct SongArt {
    /// `None` for covers without a clear color.
    colors: HashMap<CoverId, Option<CoverColors>>,
    reading: HashSet<CoverId>,
    /// The colors of the last song, which stay while those of the next one are read.
    last_colors: Option<CoverColors>,
    /// `None` for songs that can't be measured.
    loudness: HashMap<TrackId, Option<Rc<[u8]>>>,
    measuring: Option<Measuring>,
}

struct Measuring {
    track: TrackId,
    cancelled: bool,
}

impl SongArt {
    pub fn set_colors(&mut self, cover: CoverId, colors: Option<CoverColors>) {
        self.reading.remove(&cover);
        self.colors.insert(cover, colors);
    }

    pub fn set_loudness(&mut self, track: TrackId, parts: Option<Vec<u8>>) {
        let cancelled = self
            .measuring
            .take_if(|m| m.track == track)
            .is_some_and(|m| m.cancelled);
        // A song that was skipped before it was measured gets another chance.
        if parts.is_some() || !cancelled {
            self.loudness.insert(track, parts.map(Rc::from));
        }
    }
}

impl State {
    /// How loud each part of the current song is, once that is known.
    pub fn loudness(&self) -> Option<&Rc<[u8]>> {
        self.art.loudness.get(&self.current_track?)?.as_ref()
    }

    pub fn set_adaptive_colors(&mut self, colors: AdaptiveColors) {
        if self.settings.adaptive_colors != colors {
            self.change_setting(SettingChange::AdaptiveColors(colors));
        }
    }

    /// The entry of the view switcher that is open. None is while Settings is.
    pub fn open_place(&self, small: bool) -> Option<Place> {
        if self.settings_page.is_some() {
            None
        } else if small && self.small_show_queue {
            Some(Place::Queue)
        } else {
            Some(Place::View(self.view.tab()))
        }
    }

    /// Where the view switcher's wave is. At rest in a frame that changed the layout itself, because
    /// [`Self::update_looks`] hasn't seen that yet.
    pub fn switcher(&self, small: bool) -> Switcher {
        let open = self.open_place(small);
        self.motion
            .switcher()
            .filter(|switcher| switcher.to == open)
            .unwrap_or_else(|| Switcher::resting(open))
    }

    /// Moves the colors and everything that is animated to `now`, and has missing details of the
    /// current song looked up. Returns whether the view changed.
    pub fn update_looks(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.request_cover_colors();
        self.request_loudness();

        let still = self.reduced_motion.get();
        let small = self.layout.get() == LayoutMode::Small;
        let shown = Shown {
            small,
            place: self.open_place(small),
            playing: self.playing,
            measured: self.loudness().is_some(),
            corner_hovered: self.corner_hovered,
        };
        let motion = self.motion.update(now, shown, still);
        let tints = Tints::new(self.wanted_colors(), self.settings.adaptive_colors);
        let tint = self.tint.update(now, tints, still);
        if tint.changed {
            // Rune animates colors too. On top of this fade, its parts would be out of step.
            tx.color_motion(Spring::NONE);
        }
        let (focus_changed, focus_moving) = self.update_focus(now, still, tx);
        let (swipe_changed, swipe_moving) = self.update_swipe(now, still, tx);
        self.update_up_next(tx);
        if motion.moving || tint.moving || focus_moving || swipe_moving {
            tx.wake_after(Duration::ZERO);
        }
        motion.changed || tint.changed || focus_changed || swipe_changed
    }

    fn current_cover(&self) -> Option<&CoverId> {
        self.track(self.current_track?)?.cover.as_ref()
    }

    fn wanted_colors(&mut self) -> Option<CoverColors> {
        if self.settings.adaptive_colors == AdaptiveColors::Off {
            return None;
        }
        let colors = match self.current_cover() {
            None => None,
            Some(cover) => match self.art.colors.get(cover) {
                Some(colors) => *colors,
                None => return self.art.last_colors,
            },
        };
        self.art.last_colors = colors;
        colors
    }

    fn request_cover_colors(&mut self) {
        if self.settings.adaptive_colors == AdaptiveColors::Off {
            return;
        }
        let Some(cover) = self.current_cover().cloned() else {
            return;
        };
        if self.art.colors.contains_key(&cover) || self.art.reading.contains(&cover) {
            return;
        }
        if let Some(backend) = &self.backend {
            backend.read_cover_colors(cover.clone());
            self.art.reading.insert(cover);
        }
    }

    /// Looks up or measures the current song, and then the next one so it is ready when it starts.
    fn request_loudness(&mut self) {
        let wanted = [self.current_track, self.queue.peek_next()];
        let Some(backend) = &mut self.backend else {
            return;
        };
        if let Some(measuring) = &mut self.art.measuring {
            if !measuring.cancelled && !wanted.contains(&Some(measuring.track)) {
                measuring.cancelled = true;
                backend.cancel_loudness();
            }
            return;
        }
        let missing = wanted
            .into_iter()
            .flatten()
            .filter(|track| !self.art.loudness.contains_key(track))
            .find_map(|track| Some(&self.tracks[*self.track_index.get(&track)?]));
        if let Some(song) = missing {
            backend.load_loudness(song.id, song.path.clone());
            self.art.measuring = Some(Measuring {
                track: song.id,
                cancelled: false,
            });
        }
    }
}
