//! Pure play-queue state machine with repeat and non-repeating shuffle.

use crate::model::TrackId;

/// Repeat behavior when stepping past the ends of a [`Queue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Wrap around from the last track to the first (and vice versa).
    All,
    /// Repeat the currently playing track on `next` and `prev`.
    One,
}

/// An ordered play queue over [`TrackId`]s with repeat and shuffle support.
///
/// `items` holds the logical queue order. When shuffle is off, playback follows `items` in order.
/// When shuffle is on, a separate permutation (`order`) randomizes all remaining tracks after the
/// currently playing track without repeating any track until the entire queue has played.
#[derive(Debug, Clone)]
pub struct Queue {
    items: Vec<TrackId>,
    /// Playback permutation: indices into `items`. Always a permutation of `0..items.len()`.
    order: Vec<usize>,
    /// Current position within `order`, if a track is selected.
    order_pos: Option<usize>,
    repeat: Repeat,
    shuffle: bool,
    rng: fastrand::Rng,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    /// Creates an empty queue with a randomly seeded RNG.
    pub fn new() -> Self {
        Self::from_rng(fastrand::Rng::new())
    }

    /// Creates an empty queue with a deterministic RNG seed (useful for tests).
    pub fn with_seed(seed: u64) -> Self {
        Self::from_rng(fastrand::Rng::with_seed(seed))
    }

    fn from_rng(rng: fastrand::Rng) -> Self {
        Self {
            items: Vec::new(),
            order: Vec::new(),
            order_pos: None,
            repeat: Repeat::Off,
            shuffle: false,
            rng,
        }
    }

    /// Returns the number of tracks in the queue.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when the queue has no tracks.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the logical queue items in display order.
    pub fn items(&self) -> &[TrackId] {
        &self.items
    }

    /// Returns the currently playing [`TrackId`], if any.
    pub fn current(&self) -> Option<TrackId> {
        self.current_index().map(|idx| self.items[idx])
    }

    /// Returns the index of the currently playing track inside [`Queue::items`], if any.
    pub fn current_index(&self) -> Option<usize> {
        self.order_pos.map(|pos| self.order[pos])
    }

    /// Returns the current playback position (`0..self.len()`) in playback order, if any.
    pub fn order_pos(&self) -> Option<usize> {
        self.order_pos
    }

    /// Maps playback-order position `pos` (`0..self.len()`) to its index inside [`Queue::items`].
    pub fn order_index(&self, pos: usize) -> Option<usize> {
        self.order.get(pos).copied()
    }

    /// Iterates over all tracks in actual playback order (logical order when unshuffled, active
    /// shuffled order when shuffled).
    pub fn playback_iter(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.order.iter().map(|&idx| self.items[idx])
    }

    /// Returns the current [`Repeat`] mode.
    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// Sets the [`Repeat`] mode.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    /// Returns `true` when shuffle is enabled.
    pub fn is_shuffled(&self) -> bool {
        self.shuffle
    }

    /// Enables or disables shuffle while keeping the currently playing track active.
    ///
    /// Turning shuffle on places the currently playing track at the start of a new randomized
    /// playback cycle so every remaining track plays once before anything repeats. Turning shuffle
    /// off restores the original `items` order from the current track onward.
    pub fn set_shuffle(&mut self, enabled: bool) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        self.rebuild_order(self.current_index());
    }

    /// Toggles shuffle and returns the new shuffle state.
    pub fn toggle_shuffle(&mut self) -> bool {
        let next = !self.shuffle;
        self.set_shuffle(next);
        next
    }

    /// Replaces the entire queue with `list` and starts at `start` (defaults to `0` when
    /// non-empty, clamped to `list.len() - 1`).
    pub fn replace(&mut self, list: Vec<TrackId>, start: Option<usize>) {
        self.items = list;
        if self.items.is_empty() {
            self.order.clear();
            self.order_pos = None;
            return;
        }
        let start_idx = start.unwrap_or(0).min(self.items.len() - 1);
        self.rebuild_order(Some(start_idx));
    }

    /// Clears all items from the queue.
    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.order_pos = None;
    }

    /// Inserts `ids` immediately after the currently playing track (or at the front if nothing is
    /// playing), so they play next even when shuffle is enabled.
    pub fn play_next(&mut self, ids: impl IntoIterator<Item = TrackId>) {
        let new_ids: Vec<TrackId> = ids.into_iter().collect();
        if new_ids.is_empty() {
            return;
        }
        let count = new_ids.len();

        let item_insert = self.current_index().map_or(0, |idx| idx + 1);
        let order_insert = self.order_pos.map_or(0, |pos| pos + 1);

        // Shift existing item indices at or after `item_insert`.
        for idx in &mut self.order {
            if *idx >= item_insert {
                *idx += count;
            }
        }
        self.items.splice(item_insert..item_insert, new_ids);

        let inserted_indices = item_insert..(item_insert + count);
        self.order
            .splice(order_insert..order_insert, inserted_indices);
    }

    /// Appends `ids` to the end of the queue without changing the currently playing track.
    pub fn append(&mut self, ids: impl IntoIterator<Item = TrackId>) {
        let new_ids: Vec<TrackId> = ids.into_iter().collect();
        if new_ids.is_empty() {
            return;
        }
        let start = self.items.len();
        let count = new_ids.len();
        self.items.extend(new_ids);
        self.order.extend(start..(start + count));
    }

    /// Removes the track at `index` in [`Queue::items`], returning its [`TrackId`].
    ///
    /// If the removed track is currently playing, playback advances to the next track in playback
    /// order, or becomes `None` if it was the last track.
    pub fn remove(&mut self, index: usize) -> Option<TrackId> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);

        let pos_in_order = self.order.iter().position(|&i| i == index)?;
        self.order.remove(pos_in_order);
        for idx in &mut self.order {
            if *idx > index {
                *idx -= 1;
            }
        }

        if self.order.is_empty() {
            self.order_pos = None;
        } else if let Some(current_pos) = self.order_pos {
            if pos_in_order < current_pos {
                self.order_pos = Some(current_pos - 1);
            } else if pos_in_order == current_pos {
                if current_pos < self.order.len() {
                    self.order_pos = Some(current_pos);
                } else {
                    self.order_pos = None;
                }
            }
        }

        Some(removed)
    }

    /// Moves the track at `from` to `to` in [`Queue::items`], updating the current index so it
    /// continues pointing at the playing track.
    ///
    /// Returns `false` if either index is out of bounds.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        let len = self.items.len();
        if from >= len || to >= len {
            return false;
        }
        if from == to {
            return true;
        }

        let current_item = self.current_index();
        let track = self.items.remove(from);
        self.items.insert(to, track);

        if self.shuffle {
            for idx in &mut self.order {
                *idx = remap_index(*idx, from, to);
            }
        } else {
            self.order = (0..self.items.len()).collect();
            self.order_pos = current_item.map(|i| remap_index(i, from, to));
        }

        true
    }

    /// Moves the track at playback position `from` to playback position `to`.
    ///
    /// When shuffle is off, this reorders both [`Queue::items`] and playback order (matching
    /// [`Queue::move_item`]). When shuffle is on, this reorders the active shuffled playback order
    /// so dragging a row changes what plays next, while keeping the currently playing track active
    /// and leaving the unshuffled [`Queue::items`] order intact for when shuffle is turned off.
    ///
    /// Returns `false` if either index is out of bounds.
    pub fn move_in_order(&mut self, from: usize, to: usize) -> bool {
        let len = self.order.len();
        if from >= len || to >= len {
            return false;
        }
        if from == to {
            return true;
        }
        if !self.shuffle {
            return self.move_item(from, to);
        }

        let item_idx = self.order.remove(from);
        self.order.insert(to, item_idx);
        self.order_pos = self.order_pos.map(|pos| remap_index(pos, from, to));
        true
    }

    /// Jumps directly to the track at `index` in [`Queue::items`].
    pub fn jump_to(&mut self, index: usize) -> Option<TrackId> {
        if index >= self.items.len() {
            return None;
        }
        let pos = self.order.iter().position(|&i| i == index)?;
        self.order_pos = Some(pos);
        Some(self.items[index])
    }

    /// Jumps directly to the track at playback position `pos` (`0..self.len()`).
    pub fn jump_to_order(&mut self, pos: usize) -> Option<TrackId> {
        if pos >= self.order.len() {
            return None;
        }
        self.order_pos = Some(pos);
        self.current()
    }

    /// Advances to the next track according to the current [`Repeat`] and shuffle settings.
    ///
    /// Returns `None` if the queue is empty or playback reached the end under [`Repeat::Off`].
    #[allow(clippy::should_implement_trait)] // Cursor paired with prev(), not a consuming Iterator.
    pub fn next(&mut self) -> Option<TrackId> {
        if self.items.is_empty() {
            return None;
        }

        let Some(pos) = self.order_pos else {
            self.order_pos = Some(0);
            return self.current();
        };

        match self.repeat {
            Repeat::One => self.current(),
            Repeat::Off => {
                if pos + 1 < self.order.len() {
                    self.order_pos = Some(pos + 1);
                    self.current()
                } else {
                    None
                }
            }
            Repeat::All => {
                if pos + 1 < self.order.len() {
                    self.order_pos = Some(pos + 1);
                } else if self.shuffle {
                    let last_item = self.order[pos];
                    self.reshuffle_full(Some(last_item));
                    self.order_pos = Some(0);
                } else {
                    self.order_pos = Some(0);
                }
                self.current()
            }
        }
    }

    /// Steps to the previous track according to the current [`Repeat`] and shuffle settings.
    ///
    /// Returns `None` if the queue is empty or playback is already at the start under
    /// [`Repeat::Off`].
    pub fn prev(&mut self) -> Option<TrackId> {
        if self.items.is_empty() {
            return None;
        }

        let Some(pos) = self.order_pos else {
            self.order_pos = Some(self.order.len() - 1);
            return self.current();
        };

        match self.repeat {
            Repeat::One => self.current(),
            Repeat::Off => {
                if pos > 0 {
                    self.order_pos = Some(pos - 1);
                    self.current()
                } else {
                    None
                }
            }
            Repeat::All => {
                if pos > 0 {
                    self.order_pos = Some(pos - 1);
                } else {
                    self.order_pos = Some(self.order.len() - 1);
                }
                self.current()
            }
        }
    }

    /// Returns the number of tracks scheduled to play after the current track (O(1), no allocation).
    pub fn upcoming_len(&self) -> usize {
        let start = self.order_pos.map_or(0, |pos| pos + 1);
        self.order.len().saturating_sub(start)
    }

    /// Iterates over tracks scheduled to play after the current track in playback order without
    /// allocating.
    pub fn upcoming_iter(&self) -> impl Iterator<Item = TrackId> + '_ {
        let start = self.order_pos.map_or(0, |pos| pos + 1);
        self.order[start..].iter().map(|&idx| self.items[idx])
    }

    /// Returns the tracks scheduled to play after the current track, in playback order.
    ///
    /// When no track is currently selected, returns all tracks in playback order.
    pub fn upcoming(&self) -> Vec<TrackId> {
        self.upcoming_iter().collect()
    }

    /// Peeks at the track that [`Queue::next`] will advance to without mutating the queue.
    ///
    /// Honors [`Repeat::One`], [`Repeat::All`] wraparound, and shuffled wraparound (using a
    /// cloned RNG so the returned track matches the subsequent [`Queue::next`] call).
    pub fn peek_next(&self) -> Option<TrackId> {
        if self.items.is_empty() {
            return None;
        }
        let Some(pos) = self.order_pos else {
            return self.order.first().map(|&idx| self.items[idx]);
        };
        match self.repeat {
            Repeat::One => self.current(),
            Repeat::Off => self.order.get(pos + 1).map(|&idx| self.items[idx]),
            Repeat::All => {
                if pos + 1 < self.order.len() {
                    Some(self.items[self.order[pos + 1]])
                } else if self.shuffle {
                    let mut preview = self.clone();
                    preview.next()
                } else {
                    Some(self.items[self.order[0]])
                }
            }
        }
    }

    fn rebuild_order(&mut self, current_item: Option<usize>) {
        let len = self.items.len();
        if len == 0 {
            self.order.clear();
            self.order_pos = None;
            return;
        }

        if !self.shuffle {
            self.order = (0..len).collect();
            self.order_pos = current_item;
            return;
        }

        match current_item {
            Some(cur) => {
                let mut rest: Vec<usize> = (0..len).filter(|&i| i != cur).collect();
                self.rng.shuffle(&mut rest);
                self.order.clear();
                self.order.push(cur);
                self.order.extend(rest);
                self.order_pos = Some(0);
            }
            None => {
                self.reshuffle_full(None);
                self.order_pos = None;
            }
        }
    }

    fn reshuffle_full(&mut self, avoid_first: Option<usize>) {
        let len = self.items.len();
        self.order = (0..len).collect();
        self.rng.shuffle(&mut self.order);
        if len > 1
            && let Some(avoid) = avoid_first
            && self.order[0] == avoid
        {
            let swap_with = self.rng.usize(1..len);
            self.order.swap(0, swap_with);
        }
    }
}

fn remap_index(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < to && i > from && i <= to {
        i - 1
    } else if to < from && i >= to && i < from {
        i + 1
    } else {
        i
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn tracks(ids: &[i64]) -> Vec<TrackId> {
        ids.iter().copied().map(TrackId).collect()
    }

    #[test]
    fn empty_queue_edge_cases() {
        let mut q = Queue::with_seed(42);
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        assert_eq!(q.current(), None);
        assert_eq!(q.current_index(), None);
        assert_eq!(q.next(), None);
        assert_eq!(q.prev(), None);
        assert!(q.upcoming().is_empty());
        assert_eq!(q.remove(0), None);
        assert!(!q.move_item(0, 0));
        assert_eq!(q.jump_to(0), None);
        assert!(q.toggle_shuffle());
        assert_eq!(q.next(), None);
        assert!(!q.toggle_shuffle());
    }

    #[test]
    fn replace_play_next_append_and_upcoming() {
        let mut q = Queue::with_seed(1);
        q.replace(tracks(&[1, 2, 3]), Some(1));
        assert_eq!(q.current(), Some(TrackId(2)));
        assert_eq!(q.current_index(), Some(1));
        assert_eq!(q.upcoming(), tracks(&[3]));

        q.play_next(tracks(&[10, 11]));
        assert_eq!(q.items(), tracks(&[1, 2, 10, 11, 3]));
        assert_eq!(q.current(), Some(TrackId(2)));
        assert_eq!(q.current_index(), Some(1));
        assert_eq!(q.upcoming(), tracks(&[10, 11, 3]));

        q.append(tracks(&[20, 21]));
        assert_eq!(q.items(), tracks(&[1, 2, 10, 11, 3, 20, 21]));
        assert_eq!(q.upcoming(), tracks(&[10, 11, 3, 20, 21]));

        assert_eq!(q.next(), Some(TrackId(10)));
        assert_eq!(q.next(), Some(TrackId(11)));
    }

    #[test]
    fn repeat_modes_off_all_and_one() {
        let mut q = Queue::with_seed(7);
        q.replace(tracks(&[1, 2, 3]), Some(0));

        // Repeat::Off stops at boundaries.
        assert_eq!(q.prev(), None);
        assert_eq!(q.current(), Some(TrackId(1)));
        assert_eq!(q.next(), Some(TrackId(2)));
        assert_eq!(q.next(), Some(TrackId(3)));
        assert_eq!(q.next(), None);
        assert_eq!(q.current(), Some(TrackId(3)));

        // Repeat::All wraps at both ends.
        q.set_repeat(Repeat::All);
        assert_eq!(q.next(), Some(TrackId(1)));
        assert_eq!(q.prev(), Some(TrackId(3)));

        // Repeat::One stays on the current track.
        q.set_repeat(Repeat::One);
        assert_eq!(q.next(), Some(TrackId(3)));
        assert_eq!(q.prev(), Some(TrackId(3)));
        assert_eq!(q.current(), Some(TrackId(3)));
    }

    #[test]
    fn removing_items_around_and_at_current() {
        let mut q = Queue::with_seed(9);
        q.replace(tracks(&[1, 2, 3, 4]), Some(2));
        assert_eq!(q.current(), Some(TrackId(3)));

        // Remove before current -> current_index shifts left, same track stays playing.
        assert_eq!(q.remove(0), Some(TrackId(1)));
        assert_eq!(q.current(), Some(TrackId(3)));
        assert_eq!(q.current_index(), Some(1));

        // Remove after current -> current_index unchanged.
        assert_eq!(q.remove(2), Some(TrackId(4)));
        assert_eq!(q.items(), tracks(&[2, 3]));
        assert_eq!(q.current(), Some(TrackId(3)));
        assert_eq!(q.current_index(), Some(1));

        // Remove current when it is the last item -> playback stops (None).
        assert_eq!(q.remove(1), Some(TrackId(3)));
        assert_eq!(q.items(), tracks(&[2]));
        assert_eq!(q.current(), None);
        assert_eq!(q.upcoming(), tracks(&[2]));

        // Remove current in the middle -> advances to next track.
        q.replace(tracks(&[10, 20, 30]), Some(1));
        assert_eq!(q.remove(1), Some(TrackId(20)));
        assert_eq!(q.current(), Some(TrackId(30)));
        assert_eq!(q.current_index(), Some(1));

        // Out-of-bounds remove returns None.
        assert_eq!(q.remove(99), None);
    }

    #[test]
    fn moving_items_follows_playing_track() {
        let mut q = Queue::with_seed(3);
        q.replace(tracks(&[10, 20, 30, 40, 50]), Some(2));
        assert_eq!(q.current(), Some(TrackId(30)));
        assert_eq!(q.current_index(), Some(2));

        // Move item from before current (0) to after current (4).
        assert!(q.move_item(0, 4));
        assert_eq!(q.items(), tracks(&[20, 30, 40, 50, 10]));
        assert_eq!(q.current(), Some(TrackId(30)));
        assert_eq!(q.current_index(), Some(1));

        // Move item from after current (3 -> 50) to before current (0).
        assert!(q.move_item(3, 0));
        assert_eq!(q.items(), tracks(&[50, 20, 30, 40, 10]));
        assert_eq!(q.current(), Some(TrackId(30)));
        assert_eq!(q.current_index(), Some(2));

        // Move current itself (2 -> 4).
        assert!(q.move_item(2, 4));
        assert_eq!(q.items(), tracks(&[50, 20, 40, 10, 30]));
        assert_eq!(q.current(), Some(TrackId(30)));
        assert_eq!(q.current_index(), Some(4));
        assert!(q.upcoming().is_empty());

        // Out-of-bounds move returns false and leaves queue untouched.
        assert!(!q.move_item(0, 5));
        assert!(!q.move_item(5, 0));
        assert_eq!(q.current(), Some(TrackId(30)));
    }

    #[test]
    fn shuffle_keeps_current_visits_every_track_once_and_restores_on_off() {
        let mut q = Queue::with_seed(12345);
        let list = tracks(&[1, 2, 3, 4, 5, 6, 7, 8]);
        q.replace(list.clone(), Some(3));
        assert_eq!(q.current(), Some(TrackId(4)));

        q.set_shuffle(true);
        // Current track stays playing.
        assert_eq!(q.current(), Some(TrackId(4)));
        assert_eq!(q.current_index(), Some(3));

        let upcoming = q.upcoming();
        assert_eq!(upcoming.len(), 7);
        assert!(!upcoming.contains(&TrackId(4)));

        // Stepping through the entire queue visits every track exactly once.
        let mut played = vec![q.current().unwrap()];
        while let Some(id) = q.next() {
            played.push(id);
        }
        assert_eq!(played.len(), list.len());
        let unique: HashSet<TrackId> = played.iter().copied().collect();
        assert_eq!(unique.len(), list.len());

        // Determinism check: a second queue with the same seed produces the same sequence.
        let mut q2 = Queue::with_seed(12345);
        q2.replace(list.clone(), Some(3));
        q2.set_shuffle(true);
        let mut played2 = vec![q2.current().unwrap()];
        while let Some(id) = q2.next() {
            played2.push(id);
        }
        assert_eq!(played, played2);

        // Repeat::All reshuffles on wrap without immediately repeating the last track.
        let last_track = q.current().unwrap();
        q.set_repeat(Repeat::All);
        let next_cycle_first = q.next().unwrap();
        assert_ne!(next_cycle_first, last_track);

        // Turning shuffle off keeps the currently playing track and restores logical order.
        let playing_before_unshuffle = q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(playing_before_unshuffle));
        let idx = q.current_index().unwrap();
        assert_eq!(q.upcoming(), list[idx + 1..]);
    }

    #[test]
    fn play_next_remove_and_move_work_while_shuffled() {
        let mut q = Queue::with_seed(99);
        q.replace(tracks(&[1, 2, 3, 4, 5]), Some(0));
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(TrackId(1)));

        // play_next must actually play next even in shuffle mode.
        q.play_next(tracks(&[100, 101]));
        assert_eq!(q.current(), Some(TrackId(1)));
        assert_eq!(q.upcoming()[0], TrackId(100));
        assert_eq!(q.upcoming()[1], TrackId(101));

        // Moving items keeps current track and valid indices.
        assert!(q.move_item(0, 4));
        assert_eq!(q.current(), Some(TrackId(1)));
        assert_eq!(q.current_index(), Some(4));

        // Removing the current item advances to TrackId(100).
        assert_eq!(q.remove(4), Some(TrackId(1)));
        assert_eq!(q.current(), Some(TrackId(100)));
    }

    #[test]
    fn append_to_empty_queue_then_advance() {
        let mut q = Queue::with_seed(5);
        q.append(tracks(&[10, 20]));
        assert_eq!(q.current(), None);
        assert_eq!(q.upcoming(), tracks(&[10, 20]));
        assert_eq!(q.next(), Some(TrackId(10)));
        assert_eq!(q.upcoming(), tracks(&[20]));
        assert_eq!(q.next(), Some(TrackId(20)));
        assert_eq!(q.next(), None);
    }

    #[test]
    fn peek_next_matches_next_across_repeat_and_shuffle() {
        let mut q = Queue::with_seed(77);
        assert_eq!(q.peek_next(), None);
        q.replace(tracks(&[1, 2, 3]), Some(0));

        // Repeat::Off
        assert_eq!(q.peek_next(), Some(TrackId(2)));
        assert_eq!(q.next(), Some(TrackId(2)));
        assert_eq!(q.peek_next(), Some(TrackId(3)));
        assert_eq!(q.next(), Some(TrackId(3)));
        assert_eq!(q.peek_next(), None);

        // Repeat::One stays on current track.
        q.set_repeat(Repeat::One);
        assert_eq!(q.peek_next(), Some(TrackId(3)));
        assert_eq!(q.next(), Some(TrackId(3)));

        // Repeat::All wraps around.
        q.set_repeat(Repeat::All);
        assert_eq!(q.peek_next(), Some(TrackId(1)));
        assert_eq!(q.next(), Some(TrackId(1)));

        // Repeat::All + shuffle: peek_next predicts the reshuffled wrap track accurately.
        q.set_shuffle(true);
        for _ in 0..10 {
            let predicted = q.peek_next();
            let actual = q.next();
            assert_eq!(predicted, actual);
        }
    }

    #[test]
    fn move_in_order_and_jump_to_order_work_in_shuffle_and_unshuffled_modes() {
        let mut q = Queue::with_seed(42);
        let logical = tracks(&[1, 2, 3, 4, 5, 6]);
        q.replace(logical.clone(), Some(0));

        // Unshuffled: move_in_order matches move_item and updates items + playback order.
        assert!(q.move_in_order(4, 1));
        assert_eq!(q.items(), tracks(&[1, 5, 2, 3, 4, 6]));
        assert_eq!(q.current(), Some(TrackId(1)));
        assert_eq!(q.peek_next(), Some(TrackId(5)));

        // Enable shuffle: playback_iter starts with current track, followed by upcoming().
        q.replace(logical.clone(), Some(0));
        q.set_shuffle(true);
        assert_eq!(q.order_pos(), Some(0));
        let before: Vec<TrackId> = q.playback_iter().collect();
        assert_eq!(before[0], TrackId(1));
        assert_eq!(&before[1..], q.upcoming().as_slice());

        // Drag the last shuffled track (pos 5) right after current (pos 1): must change peek_next!
        let dragged = before[5];
        assert!(q.move_in_order(5, 1));
        assert_eq!(q.current(), Some(TrackId(1)));
        assert_eq!(q.order_pos(), Some(0));
        assert_eq!(q.peek_next(), Some(dragged));
        assert_eq!(q.upcoming()[0], dragged);
        // Logical items stay intact while shuffled.
        assert_eq!(q.items(), logical.as_slice());

        // Advance to pos 2, then drag across current (before -> after and after -> before).
        let second = q.next().unwrap();
        assert_eq!(second, dragged);
        let third = q.next().unwrap();
        assert_eq!(q.order_pos(), Some(2));
        assert_eq!(q.current(), Some(third));

        // Move pos 0 (before current) to pos 4 (after current) -> order_pos shifts left to 1.
        assert!(q.move_in_order(0, 4));
        assert_eq!(q.current(), Some(third));
        assert_eq!(q.order_pos(), Some(1));

        // Move pos 4 (after current) to pos 0 (before current) -> order_pos shifts right to 2.
        assert!(q.move_in_order(4, 0));
        assert_eq!(q.current(), Some(third));
        assert_eq!(q.order_pos(), Some(2));

        // Move current itself (pos 2 -> pos 5) -> stays current at end with empty upcoming().
        assert!(q.move_in_order(2, 5));
        assert_eq!(q.current(), Some(third));
        assert_eq!(q.order_pos(), Some(5));
        assert!(q.upcoming().is_empty());

        // jump_to_order jumps directly to the track at playback position 1.
        let order_now: Vec<TrackId> = q.playback_iter().collect();
        assert_eq!(q.jump_to_order(1), Some(order_now[1]));
        assert_eq!(q.current(), Some(order_now[1]));
        assert_eq!(q.order_pos(), Some(1));

        // Out-of-bounds checks.
        assert!(!q.move_in_order(0, 99));
        assert!(!q.move_in_order(99, 0));
        assert_eq!(q.jump_to_order(99), None);

        // Turning shuffle off still restores logical `items` order cleanly from current track.
        let active = q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(active));
        assert_eq!(q.playback_iter().collect::<Vec<_>>(), logical);
    }
}
