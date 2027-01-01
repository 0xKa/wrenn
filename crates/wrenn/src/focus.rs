//! The big view of the playing song: when it is open, full screen, idle or fanned out, and the full
//! size pictures it shows. `ui::focus` draws it.
//!
//! Like everything else that moves, it is stepped by [`State::update_looks`] in every poll.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Duration;

use rune::{Cursor, Pixels, Tx};
use wrenn_core::{CoverId, TrackId};

use crate::settings::IdleControls;
use crate::state::State;

/// How long the cover takes between the sheet and the big view, in seconds.
const OPEN_TIME: f64 = 0.45;
const FAN_TIME: f64 = 0.45;
const SHIFT_TIME: f64 = 0.38;
/// What fades while it is idle comes back faster.
const QUIET_TIME: f64 = 0.8;
const WAKE_TIME: f64 = 0.22;
/// How long a change in the list of options takes.
const OPTION_TIME: f64 = 0.3;
/// How much of the dimmed controls is gone.
const DIMMED: f32 = 0.65;
/// How long closing waits for the window to leave full screen.
const LEAVE_TIMEOUT: f64 = 0.8;

/// How many songs before and after the playing one have a cover in the fan. The last one on each side
/// is only seen while the covers move on.
pub const FAN_REACH: i32 = 3;

/// The longest side a picture is ever read at, in pixels.
const MAX_PICTURE_SIDE: u32 = 2048;

/// A number that glides to where it is sent, from wherever it is.
#[derive(Clone, Copy, Debug, Default)]
struct Glide {
    from: f32,
    to: f32,
    started: Option<f64>,
    time: f64,
    value: f32,
}

impl Glide {
    fn send(&mut self, to: f32, now: f64, time: f64) {
        if self.to != to {
            *self = Self {
                from: self.value,
                to,
                started: Some(now),
                time,
                value: self.value,
            };
        }
    }

    fn land(&mut self) {
        self.started = None;
        self.value = self.to;
    }

    /// Returns whether it is still moving.
    fn step(&mut self, now: f64) -> bool {
        let Some(started) = self.started else {
            return false;
        };
        let x = ((now - started) / self.time).clamp(0.0, 1.0);
        if x >= 1.0 {
            self.land();
            return false;
        }
        // Slow at both ends, and slower at the end.
        let eased = if x < 0.4 {
            (x / 0.4).powi(2) * 0.4
        } else {
            1.0 - ((1.0 - x) / 0.6).powi(3) * 0.6
        };
        self.value = self.from + (self.to - self.from) * eased as f32;
        true
    }
}

/// A full size picture, read at `side` pixels.
struct Picture {
    side: u32,
    /// What was read so far. Still that of a smaller size while a larger one is read.
    pixels: Option<Pixels>,
}

#[derive(Default)]
pub struct Focus {
    /// Whether it is open, or on its way there.
    pub open: bool,
    /// Whether the covers of the songs before and after are spread out.
    pub fanned: bool,
    /// Whether it is idle, because the pointer rests: the buttons in the corner and the pointer are
    /// hidden.
    pub quiet: bool,
    /// Whether the list of options is open. It shows at once what the view looks like while idle.
    pub options_open: bool,
    /// Whether the big view took the window full screen, so closing it has to bring it back.
    full_screen: bool,
    /// Whether the window has been full screen since.
    confirmed: bool,
    /// Whether F11 opened the big view too, so F11 also closes it.
    from_list: bool,
    /// Since when closing waits for the window to leave full screen.
    leaving: Option<f64>,
    /// Whether the pointer moved or a key was pressed since the last poll.
    stirred: bool,
    /// The next step lands everything at once.
    still: bool,
    pointer: [f32; 2],
    quiet_at: Option<f64>,
    /// Whether the pointer was hidden.
    pointer_hidden: bool,
    /// Whether the screen was asked to stay on.
    awake: bool,
    amount: Glide,
    fan: Glide,
    /// How much of the buttons in the corner is gone.
    hush: Glide,
    /// How much of the controls is gone.
    fade: Glide,
    /// How far the cover has grown into their room.
    grow: Glide,
    /// How much of the pile under the cover is gone.
    bare: Glide,
    /// How many places the fanned covers still have to move to the left.
    shift: Glide,
    /// The playing song and its place in the queue, to see where the next one comes from.
    last: Option<(TrackId, usize)>,
    /// Where the now-playing sheet has its pile of covers: x, y, width and height.
    pub home: Cell<Option<[f32; 4]>>,
    /// The window's size when full screen started.
    desk: Cell<Option<(f32, f32)>>,
    /// The size the largest cover is drawn at, in pixels of the screen.
    pub picture_side: Cell<u32>,
    pictures: HashMap<CoverId, Picture>,
}

impl Focus {
    /// How far the cover is from the sheet to the big view.
    pub fn amount(&self) -> f32 {
        self.amount.value
    }

    /// How far the covers are spread out.
    pub fn fan(&self) -> f32 {
        self.fan.value
    }

    /// How far the buttons in the corner have faded.
    pub fn hush(&self) -> f32 {
        self.hush.value
    }

    /// How far the controls have faded.
    pub fn fade(&self) -> f32 {
        self.fade.value
    }

    /// How far the cover has grown into the room of the controls.
    pub fn grow(&self) -> f32 {
        self.grow.value
    }

    /// How far the covers under the playing one have faded.
    pub fn bare(&self) -> f32 {
        self.bare.value
    }

    #[cfg(test)]
    pub fn hides_pointer(&self) -> bool {
        self.pointer_hidden
    }

    #[cfg(test)]
    pub fn keeps_awake(&self) -> bool {
        self.awake
    }

    pub fn shift(&self) -> f32 {
        self.shift.value
    }

    /// Opens it without the animation, for scenes.
    pub fn show_at_once(&mut self) {
        self.open = true;
        self.still = true;
    }

    /// Notes where the pointer is. Returns whether that is somewhere else, because it is also reported
    /// when the window changes under it.
    pub fn pointer_moved(&mut self, to: [f32; 2]) -> bool {
        let from = std::mem::replace(&mut self.pointer, to);
        let moved = (from[0] - to[0]).hypot(from[1] - to[1]) >= 1.0;
        self.stirred |= moved;
        moved
    }

    /// Whether any of the big view is to be seen.
    pub fn is_visible(&self) -> bool {
        self.open || self.amount.value > 0.0
    }

    /// Whether nothing else is to be seen.
    pub fn covers_window(&self) -> bool {
        self.amount.value >= 1.0
    }

    /// The size to lay the other sheets out at. While the big view is full screen they keep the size
    /// they had, so they come back the way they were.
    pub fn desk_size(&self, window: (f32, f32)) -> (f32, f32) {
        if self.full_screen {
            return self.desk.get().unwrap_or(window);
        }
        self.desk.set(Some(window));
        window
    }

    /// The full size picture of a cover, once it has been read.
    pub fn picture(&self, cover: &CoverId) -> Option<&Pixels> {
        self.pictures.get(cover)?.pixels.as_ref()
    }

    /// Keeps a picture that was read, unless it isn't needed any more.
    pub fn set_picture(
        &mut self,
        cover: &CoverId,
        side: u32,
        read: Option<(u32, u32, Vec<u8>)>,
    ) -> bool {
        match (self.pictures.get_mut(cover), read) {
            (Some(picture), Some((w, h, rgba))) if picture.side == side => {
                picture.pixels = Some(Pixels::from_rgba(w, h, rgba));
                true
            }
            _ => false,
        }
    }
}

impl State {
    /// Opens the big view of the playing song.
    pub fn open_focus(&mut self, tx: &mut Tx) {
        if self.loading || self.tracks.is_empty() {
            return;
        }
        self.close_menu();
        self.folders_open = false;
        self.delete_confirm = None;
        self.delete_covers_confirm = false;
        // Keys must not reach what is hidden now.
        tx.blur();
        self.focus.open = true;
        self.focus.leaving = None;
        self.focus.stirred = true;
    }

    /// Opens the big view from the cover, the way it is set to.
    pub fn open_focus_from_cover(&mut self, tx: &mut Tx) {
        self.open_focus(tx);
        if self.focus.open && self.settings.big_view.open_full_screen {
            self.enter_full_screen(tx);
        }
    }

    /// Closes the big view, and first brings the window back if the big view took it full screen.
    pub fn close_focus(&mut self, tx: &mut Tx) {
        self.close_menu();
        self.focus.options_open = false;
        if self.focus.full_screen && self.focus.confirmed {
            tx.set_full_screen(false);
            self.focus.leaving = Some(f64::INFINITY);
        } else {
            self.end_focus(tx);
        }
    }

    fn end_focus(&mut self, tx: &mut Tx) {
        if self.focus.full_screen {
            tx.set_full_screen(false);
        }
        let focus = &mut self.focus;
        focus.open = false;
        focus.options_open = false;
        focus.full_screen = false;
        focus.confirmed = false;
        focus.from_list = false;
        focus.leaving = None;
    }

    /// Switches the big view between the window and the whole screen. From anywhere else it opens it
    /// on the whole screen, and the next time goes back there.
    pub fn toggle_focus_full_screen(&mut self, tx: &mut Tx) {
        if self.focus.leaving.is_some() {
            return;
        }
        if !self.focus.open {
            self.open_focus(tx);
            if self.focus.open {
                self.focus.from_list = true;
                self.enter_full_screen(tx);
            }
        } else if self.focus.from_list {
            self.close_focus(tx);
        } else if self.focus.full_screen || self.full_screen.get() {
            tx.set_full_screen(false);
            // Otherwise it still is until the desktop says it isn't.
            self.focus.full_screen &= self.focus.confirmed;
        } else {
            self.enter_full_screen(tx);
        }
        self.focus.stirred = true;
    }

    fn enter_full_screen(&mut self, tx: &mut Tx) {
        // Someone may have made the whole window full screen already. Then it stays so.
        if !self.full_screen.get() {
            tx.set_full_screen(true);
            self.focus.full_screen = true;
            self.focus.confirmed = false;
        }
    }

    /// Spreads the covers out, or puts them back on the pile.
    pub fn toggle_fan(&mut self) {
        self.focus.fanned = !self.focus.fanned;
    }

    pub fn toggle_focus_options(&mut self) {
        self.focus.options_open = !self.focus.options_open;
        // The wait starts when the list closes.
        self.focus.stirred = true;
    }

    /// Brings what fades in the big view back, and starts counting again until it does.
    pub fn stir_focus(&mut self) {
        self.focus.stirred = true;
    }

    /// The song `step` places after the playing one in the queue, and its place there.
    pub fn neighbour(&self, step: i32) -> Option<(usize, TrackId)> {
        let current = self.queue.order_pos();
        let place = match current {
            Some(place) => place.checked_add_signed(step as isize)?,
            None => usize::try_from(step - 1).ok()?,
        };
        let item = self.queue.order_index(place)?;
        Some((place, self.queue.items()[item]))
    }

    /// Steps the big view to `now`. Returns whether it changed, and whether it is still moving.
    pub(crate) fn update_focus(&mut self, now: f64, still: bool, tx: &mut Tx) -> (bool, bool) {
        let before = self.focus_look();
        self.follow_full_screen(now, tx);

        let quiet_allowed = self.may_be_quiet();
        let options = self.settings.big_view;
        let wait = f64::from(options.idle_wait);
        let awake = options.keep_awake && self.focus.open && self.playing;
        let focus = &mut self.focus;
        if std::mem::take(&mut focus.stirred) || !quiet_allowed {
            focus.quiet = false;
            focus.quiet_at = quiet_allowed.then_some(now + wait);
        } else if !focus.quiet {
            let at = *focus.quiet_at.get_or_insert(now + wait);
            if now >= at {
                focus.quiet = true;
                focus.quiet_at = None;
            }
        }
        if let Some(at) = focus.quiet_at {
            tx.wake_after(Duration::from_secs_f64((at - now).max(0.0)));
        }

        if focus.pointer_hidden != focus.quiet {
            focus.pointer_hidden = focus.quiet;
            tx.set_cursor(focus.quiet.then_some(Cursor::Hidden));
        }
        if focus.awake != awake {
            focus.awake = awake;
            tx.set_keep_awake(awake);
        }

        if !focus.open {
            focus.fanned = false;
        }
        let amount = |on: bool| if on { 1.0 } else { 0.0 };
        focus.amount.send(amount(focus.open), now, OPEN_TIME);
        focus.fan.send(amount(focus.fanned), now, FAN_TIME);
        let time = match (focus.options_open, focus.quiet) {
            (true, _) => OPTION_TIME,
            (_, true) => QUIET_TIME,
            _ => WAKE_TIME,
        };
        let idle = focus.quiet || focus.options_open;
        let (fade, grow) = match options.idle_controls {
            IdleControls::Dim if idle => (DIMMED, 0.0),
            IdleControls::Hide if idle => (1.0, 1.0),
            _ => (0.0, 0.0),
        };
        focus.hush.send(amount(focus.quiet), now, time);
        focus.fade.send(fade, now, time);
        focus.grow.send(grow, now, time);
        focus
            .bare
            .send(amount(!options.show_pile), now, OPTION_TIME);
        if focus.amount.value == 0.0 {
            // It was changed in Settings, where nothing of this is to be seen.
            focus.bare.land();
        }

        let playing = self.current_track.zip(self.queue.order_pos());
        let last = std::mem::replace(&mut self.focus.last, playing);
        if let (Some((last, from)), Some((track, to))) = (last, playing)
            && last != track
            && self.focus.fan.value > 0.0
        {
            let step = to as i64 - from as i64;
            if step.unsigned_abs() < FAN_REACH as u64 {
                let shift = &mut self.focus.shift;
                shift.value += step as f32;
                shift.to = f32::NAN;
                shift.send(0.0, now, SHIFT_TIME);
            }
        }

        let focus = &mut self.focus;
        let still = still || std::mem::take(&mut focus.still);
        let mut moving = false;
        for glide in [
            &mut focus.amount,
            &mut focus.fan,
            &mut focus.hush,
            &mut focus.fade,
            &mut focus.grow,
            &mut focus.bare,
            &mut focus.shift,
        ] {
            if still {
                glide.land();
            }
            moving |= glide.step(now);
        }
        self.update_pictures(tx);
        (self.focus_look() != before, moving)
    }

    /// Everything about the big view that [`Self::update_focus`] can change.
    fn focus_look(&self) -> (bool, bool, [f32; 7]) {
        let f = &self.focus;
        let moving = [f.amount, f.fan, f.hush, f.fade, f.grow, f.bare, f.shift];
        (f.open, f.quiet, moving.map(|glide| glide.value))
    }

    /// Notices when the window goes full screen or comes back, which the desktop decides.
    fn follow_full_screen(&mut self, now: f64, tx: &mut Tx) {
        let is_full = self.full_screen.get();
        let focus = &mut self.focus;
        if focus.full_screen {
            if is_full {
                focus.confirmed = true;
            } else if focus.confirmed && focus.leaving.is_none() {
                focus.full_screen = false;
                focus.confirmed = false;
                focus.from_list = false;
            }
        }
        let Some(since) = focus.leaving else {
            return;
        };
        let since = since.min(now);
        focus.leaving = Some(since);
        let left = since + LEAVE_TIMEOUT - now;
        if !is_full || left <= 0.0 {
            self.end_focus(tx);
        } else {
            tx.wake_after(Duration::from_secs_f64(left));
        }
    }

    /// Whether it may be idle: only while nothing else is going on.
    fn may_be_quiet(&self) -> bool {
        self.focus.open
            && !self.focus.options_open
            && self.seek_preview.is_none()
            && !self.is_dragging_volume()
            && self.cover_menu.is_none()
            && self.cover_dialog.is_none()
            && self.toast.is_none()
            && self.drop_target.is_none()
    }

    /// Reads the pictures the big view shows, and the next song's so it is there in time. Forgets all
    /// others, because they are large.
    fn update_pictures(&mut self, tx: &mut Tx) {
        if !self.focus.is_visible() {
            self.focus.pictures.clear();
            return;
        }
        let side = self.focus.picture_side.get();
        if side == 0 {
            // It hasn't been drawn yet, so the size isn't known.
            tx.wake_after(Duration::ZERO);
            return;
        }
        let side = side.next_multiple_of(256).clamp(256, MAX_PICTURE_SIDE);
        let mut pictures = std::mem::take(&mut self.focus.pictures);
        let reach = if self.focus.fanned { FAN_REACH - 1 } else { 0 };
        let wanted: Vec<(CoverId, &std::path::Path)> = (-reach..=reach)
            .filter(|step| *step != 0)
            .filter_map(|step| Some(self.neighbour(step)?.1))
            .chain(self.current_track)
            .chain(self.queue.peek_next())
            .filter_map(|id| self.track(id))
            .filter_map(|track| Some((track.cover.clone()?, track.path.as_path())))
            .collect();
        pictures.retain(|cover, _| wanted.iter().any(|(id, _)| id == cover));
        for (cover, path) in wanted {
            let known = pictures.get(&cover);
            if known.is_some_and(|picture| picture.side >= side) {
                continue;
            }
            let pixels = known.and_then(|picture| picture.pixels.clone());
            if let Some(backend) = &self.backend {
                backend.read_picture(cover.clone(), path.to_path_buf(), side);
            }
            pictures.insert(cover, Picture { side, pixels });
        }
        self.focus.pictures = pictures;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_turns_around_where_it_is_and_lands() {
        let mut g = Glide::default();
        g.send(1.0, 0.0, 1.0);
        assert!(g.step(0.5));
        let half = g.value;
        assert!(half > 0.3 && half < 0.9);
        g.send(0.0, 0.5, 1.0);
        assert!(g.step(0.5));
        assert_eq!(g.value, half);
        assert!(!g.step(1.5));
        assert_eq!(g.value, 0.0);
    }
}
