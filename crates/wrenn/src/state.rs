//! App state, cached filtering/sorting, play queue integration, and the player command outbox.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rune::{Image, ImageCache, PointerPress, TextEdit};
use rune_kit::{SortDir, SortableState, TableState};
use wrenn_core::{
    Album, AlbumId, Artist, CoverId, Playlist, PlaylistEntry, PlaylistId, Queue, Repeat,
    SearchIndex, Track, TrackId, fold_for_search,
};

use crate::demo;

/// Maximum number of decoded cover images retained in memory at once.
const COVER_BUDGET: usize = 240;

/// Top-level folder tab in the library sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Songs,
    Artists,
    Albums,
    Playlists,
}

/// Active view inside the library sheet (tabs plus drill-down views).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Songs,
    Artists,
    Artist(String),
    Albums,
    Album(AlbumId),
    Playlists,
    Playlist(PlaylistId),
}

impl View {
    /// Returns the folder tab that owns this view.
    pub fn tab(&self) -> Tab {
        match self {
            View::Songs => Tab::Songs,
            View::Artists | View::Artist(_) => Tab::Artists,
            View::Albums | View::Album(_) => Tab::Albums,
            View::Playlists | View::Playlist(_) => Tab::Playlists,
        }
    }
}

/// Commands queued by UI handlers for the real audio player to drain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    Load { path: PathBuf, start_paused: bool },
    SetNext(Option<PathBuf>),
    Play,
    Pause,
    Stop,
    Seek(u64),
    SetVolume(u8),
    SetMuted(bool),
}

/// Non-playback UI intents queued for the host integration layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppIntent {
    AddFolderRequested,
}

/// Root UI state for Wrenn.
pub struct State {
    // Library data (wrenn-core domain types)
    pub tracks: Vec<Track>,
    pub track_keys: Vec<String>,
    pub track_index: HashMap<TrackId, usize>,
    pub track_album: HashMap<TrackId, AlbumId>,
    pub albums: Vec<Album>,
    pub album_index: HashMap<AlbumId, usize>,
    pub album_tracks: HashMap<AlbumId, Vec<usize>>,
    pub artists: Vec<Artist>,
    pub artist_tracks: HashMap<String, Vec<usize>>,
    pub playlists: Vec<Playlist>,
    pub playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    pub covers_dir: Option<PathBuf>,
    pub search_index: SearchIndex,

    // Navigation, search, sort, selection (cached visible lists)
    pub view: View,
    pub search: TextEdit,
    pub sort: Option<(String, SortDir)>,
    pub table: TableState,
    pub visible_tracks: Vec<usize>,
    pub visible_artists: Vec<usize>,
    pub visible_albums: Vec<usize>,
    pub visible_playlists: Vec<usize>,
    pub visible_playlist_entries: Vec<usize>,

    // Play queue & now-playing state
    pub queue: Queue,
    /// Stable unique keys parallel to `queue.items()` so `SortableList` never sees duplicate keys.
    pub queue_uids: Vec<String>,
    next_queue_uid: u64,
    pub qsort: SortableState,
    pub current_track: Option<TrackId>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    pub volume: u8,
    pub muted: bool,
    pub seek_preview: Option<f32>,
    pub last_tick_s: Option<f64>,

    // Outboxes for audio playback and host intents
    pub pending: Vec<PlayerCommand>,
    pub intents: Vec<AppIntent>,

    // Chrome & theme state
    /// Optional theme override for scenes or manual toggles; `None` follows `cx.system_dark()`.
    pub dark_override: Option<bool>,
    pub menu: Option<PointerPress>,
    pub menu_track: Option<TrackId>,

    // Cover image decoding cache (lazy, bounded FIFO)
    pub cache: Option<ImageCache>,
    covers: RefCell<HashMap<CoverId, Image>>,
    cover_order: RefCell<Vec<CoverId>>,
}

impl Default for State {
    fn default() -> Self {
        Self::demo()
    }
}

impl State {
    /// Constructs app state backed by real or generated `wrenn-core` library data.
    pub fn with_library(
        tracks: Vec<Track>,
        albums: Vec<Album>,
        artists: Vec<Artist>,
        playlists: Vec<Playlist>,
        playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    ) -> Self {
        let mut s = Self {
            tracks: Vec::new(),
            track_keys: Vec::new(),
            track_index: HashMap::new(),
            track_album: HashMap::new(),
            albums: Vec::new(),
            album_index: HashMap::new(),
            album_tracks: HashMap::new(),
            artists: Vec::new(),
            artist_tracks: HashMap::new(),
            playlists: Vec::new(),
            playlist_entries: HashMap::new(),
            covers_dir: None,
            search_index: SearchIndex::new(&[]),
            view: View::Songs,
            search: TextEdit::new(""),
            sort: None,
            table: TableState::new().key("tracks"),
            visible_tracks: Vec::new(),
            visible_artists: Vec::new(),
            visible_albums: Vec::new(),
            visible_playlists: Vec::new(),
            visible_playlist_entries: Vec::new(),
            queue: Queue::with_seed(0x0057_5245_4E4E),
            queue_uids: Vec::new(),
            next_queue_uid: 1,
            qsort: SortableState::default(),
            current_track: None,
            position_ms: 0,
            duration_ms: 0,
            playing: false,
            volume: 75,
            muted: false,
            seek_preview: None,
            last_tick_s: None,
            pending: Vec::new(),
            intents: Vec::new(),
            dark_override: None,
            menu: None,
            menu_track: None,
            cache: None,
            covers: RefCell::new(HashMap::new()),
            cover_order: RefCell::new(Vec::new()),
        };
        s.set_library(tracks, albums, artists, playlists, playlist_entries);
        s
    }

    /// Constructs state preloaded with the deterministic 10k-track demo library.
    pub fn demo() -> Self {
        let d = demo::generate();
        Self::with_library(
            d.tracks,
            d.albums,
            d.artists,
            d.playlists,
            d.playlist_entries,
        )
    }

    /// Constructs state with an empty library (triggers the empty-state screen).
    pub fn empty() -> Self {
        Self::with_library(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            HashMap::new(),
        )
    }

    /// Replaces the loaded library data and rebuilds lookup tables and cached visible lists.
    pub fn set_library(
        &mut self,
        tracks: Vec<Track>,
        albums: Vec<Album>,
        artists: Vec<Artist>,
        playlists: Vec<Playlist>,
        playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    ) {
        let search_index = SearchIndex::new(&tracks);
        let track_keys: Vec<String> = tracks.iter().map(|t| format!("t{}", t.id.0)).collect();
        let mut track_index = HashMap::with_capacity(tracks.len());
        for (i, t) in tracks.iter().enumerate() {
            track_index.insert(t.id, i);
        }

        let mut album_index = HashMap::with_capacity(albums.len());
        let mut album_lookup: HashMap<(&str, &str), AlbumId> = HashMap::with_capacity(albums.len());
        for (i, a) in albums.iter().enumerate() {
            album_index.insert(a.id, i);
            album_lookup.insert((a.title.as_str(), a.album_artist.as_str()), a.id);
        }

        let mut track_album = HashMap::with_capacity(tracks.len());
        let mut album_tracks: HashMap<AlbumId, Vec<usize>> = HashMap::with_capacity(albums.len());
        let mut artist_tracks: HashMap<String, Vec<usize>> = HashMap::with_capacity(artists.len());

        for (i, tr) in tracks.iter().enumerate() {
            if let Some(&aid) = album_lookup.get(&(tr.album.as_str(), tr.album_artist.as_str())) {
                track_album.insert(tr.id, aid);
                album_tracks.entry(aid).or_default().push(i);
            }
            artist_tracks.entry(tr.artist.clone()).or_default().push(i);
        }
        for list in album_tracks.values_mut() {
            list.sort_by_key(|&i| {
                let t = &tracks[i];
                (
                    t.disc_no.unwrap_or(1),
                    t.track_no.unwrap_or(u32::MAX),
                    t.id.0,
                )
            });
        }

        self.tracks = tracks;
        self.track_keys = track_keys;
        self.track_index = track_index;
        self.track_album = track_album;
        self.albums = albums;
        self.album_index = album_index;
        self.album_tracks = album_tracks;
        self.artists = artists;
        self.artist_tracks = artist_tracks;
        self.playlists = playlists;
        self.playlist_entries = playlist_entries;
        self.search_index = search_index;
        self.recompute();
    }

    /// Resolves effective dark mode (`dark_override` wins over system setting).
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.dark_override.unwrap_or(system_dark)
    }

    /// Returns a track by its `TrackId`.
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.track_index.get(&id).map(|&i| &self.tracks[i])
    }

    /// Returns the `AlbumId` for a track, if resolved.
    pub fn album_for_track(&self, id: TrackId) -> Option<AlbumId> {
        self.track_album.get(&id).copied()
    }

    /// Returns an album by its `AlbumId`.
    pub fn album(&self, id: AlbumId) -> Option<&Album> {
        self.album_index.get(&id).map(|&i| &self.albums[i])
    }

    /// Returns a playlist by its `PlaylistId`.
    pub fn playlist(&self, id: PlaylistId) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// Switches to `view`, clears table selection and open context menu, and refreshes cached rows.
    pub fn set_view(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.table.clear_selection();
            self.menu = None;
            self.menu_track = None;
            self.recompute();
        }
    }

    /// Switches to a top-level folder tab.
    pub fn set_tab(&mut self, tab: Tab) {
        let target = match tab {
            Tab::Songs => View::Songs,
            Tab::Artists => View::Artists,
            Tab::Albums => View::Albums,
            Tab::Playlists => View::Playlists,
        };
        self.set_view(target);
    }

    /// Sets the active table sort and recomputes visible tracks.
    pub fn set_sort(&mut self, col: String, dir: SortDir) {
        self.sort = Some((col, dir));
        self.recompute();
    }

    /// Recomputes cached filtered and sorted row vectors. Call only when inputs change.
    pub fn recompute(&mut self) {
        let raw_q = self.search.text.trim();
        let folded_q = fold_for_search(raw_q);
        let tokens: Vec<&str> = folded_q.split_whitespace().collect();

        // 1. Track list for Songs / Artist / Album views.
        let mut rows: Vec<usize> = match &self.view {
            View::Songs => self.search_index.filter(raw_q),
            View::Artist(name) => {
                let base = self.artist_tracks.get(name).cloned().unwrap_or_default();
                if tokens.is_empty() {
                    base
                } else {
                    let hits: HashSet<usize> =
                        self.search_index.filter(raw_q).into_iter().collect();
                    base.into_iter().filter(|i| hits.contains(i)).collect()
                }
            }
            View::Album(id) => {
                let base = self.album_tracks.get(id).cloned().unwrap_or_default();
                if tokens.is_empty() {
                    base
                } else {
                    let hits: HashSet<usize> =
                        self.search_index.filter(raw_q).into_iter().collect();
                    base.into_iter().filter(|i| hits.contains(i)).collect()
                }
            }
            View::Artists | View::Albums | View::Playlists | View::Playlist(_) => Vec::new(),
        };

        if let Some((col, dir)) = &self.sort {
            let tracks = &self.tracks;
            match col.as_str() {
                "num" => rows.sort_by(|&a, &b| {
                    let ka = (
                        tracks[a].disc_no.unwrap_or(1),
                        tracks[a].track_no.unwrap_or(u32::MAX),
                        a,
                    );
                    let kb = (
                        tracks[b].disc_no.unwrap_or(1),
                        tracks[b].track_no.unwrap_or(u32::MAX),
                        b,
                    );
                    dir.apply(ka.cmp(&kb))
                }),
                "title" => rows.sort_by(|&a, &b| {
                    dir.apply(
                        tracks[a]
                            .title
                            .to_lowercase()
                            .cmp(&tracks[b].title.to_lowercase()),
                    )
                }),
                "artist" => rows.sort_by(|&a, &b| {
                    dir.apply(
                        tracks[a]
                            .artist
                            .to_lowercase()
                            .cmp(&tracks[b].artist.to_lowercase()),
                    )
                }),
                "album" => rows.sort_by(|&a, &b| {
                    dir.apply(
                        tracks[a]
                            .album
                            .to_lowercase()
                            .cmp(&tracks[b].album.to_lowercase()),
                    )
                }),
                "time" => rows
                    .sort_by(|&a, &b| dir.apply(tracks[a].duration_ms.cmp(&tracks[b].duration_ms))),
                _ => {}
            }
        }
        self.visible_tracks = rows;

        // 2. Artists list.
        self.visible_artists = if tokens.is_empty() {
            (0..self.artists.len()).collect()
        } else {
            self.artists
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    let hay = fold_for_search(&a.name);
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .map(|(i, _)| i)
                .collect()
        };

        // 3. Albums grid.
        self.visible_albums = if tokens.is_empty() {
            (0..self.albums.len()).collect()
        } else {
            self.albums
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    let hay = format!(
                        "{}\0{}",
                        fold_for_search(&a.title),
                        fold_for_search(&a.album_artist)
                    );
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .map(|(i, _)| i)
                .collect()
        };

        // 4. Playlists list & active playlist entries.
        self.visible_playlists = if tokens.is_empty() {
            (0..self.playlists.len()).collect()
        } else {
            self.playlists
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    let hay = fold_for_search(&p.name);
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .map(|(i, _)| i)
                .collect()
        };

        self.visible_playlist_entries = if let View::Playlist(pid) = self.view {
            let entries = self
                .playlist_entries
                .get(&pid)
                .map_or(&[][..], Vec::as_slice);
            if tokens.is_empty() {
                (0..entries.len()).collect()
            } else {
                entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| {
                        let hay = format!(
                            "{}\0{}\0{}",
                            fold_for_search(&e.title),
                            fold_for_search(&e.artist),
                            fold_for_search(&e.album)
                        );
                        tokens.iter().all(|tok| hay.contains(tok))
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
        } else {
            Vec::new()
        };
    }

    // ---- Playback & Queue ------------------------------------------------------------------

    fn alloc_queue_uid(&mut self) -> String {
        let uid = self.next_queue_uid;
        self.next_queue_uid += 1;
        format!("q{uid}")
    }

    fn push_set_next(&mut self) {
        let next_path = self
            .queue
            .upcoming()
            .first()
            .and_then(|&id| self.track(id))
            .map(|t| t.path.clone());
        self.pending.push(PlayerCommand::SetNext(next_path));
    }

    fn load_current(&mut self, start_paused: bool) {
        self.current_track = self.queue.current();
        self.position_ms = 0;
        self.last_tick_s = None;
        self.seek_preview = None;
        if let Some(id) = self.current_track
            && let Some((dur, path)) = self.track(id).map(|tr| (tr.duration_ms, tr.path.clone()))
        {
            self.duration_ms = dur;
            self.playing = !start_paused;
            self.pending
                .push(PlayerCommand::Load { path, start_paused });
            self.push_set_next();
        } else {
            self.duration_ms = 0;
            self.playing = false;
            self.pending.push(PlayerCommand::Stop);
        }
    }

    /// Plays `track_id` and replaces the queue with the current visible list starting at that row.
    pub fn play_from_visible(&mut self, track_id: TrackId) {
        let list: Vec<TrackId> = self
            .visible_tracks
            .iter()
            .map(|&i| self.tracks[i].id)
            .collect();
        if list.is_empty() {
            self.replace_queue(vec![track_id], 0);
            return;
        }
        let start = list.iter().position(|&id| id == track_id).unwrap_or(0);
        self.replace_queue(list[start..].to_vec(), 0);
    }

    /// Plays an entry from the active playlist, replacing the queue with playable entries from that row on.
    pub fn play_from_playlist(&mut self, pid: PlaylistId, track_id: TrackId) {
        let list: Vec<TrackId> = self
            .playlist_entries
            .get(&pid)
            .map(|entries| {
                self.visible_playlist_entries
                    .iter()
                    .filter_map(|&i| entries.get(i).and_then(|e| e.track_id))
                    .collect()
            })
            .unwrap_or_default();
        if list.is_empty() {
            return;
        }
        let start = list.iter().position(|&id| id == track_id).unwrap_or(0);
        self.replace_queue(list[start..].to_vec(), 0);
    }

    /// Replaces the entire queue with `ids`, starting playback at `start`.
    pub fn replace_queue(&mut self, ids: Vec<TrackId>, start: usize) {
        let len = ids.len();
        self.queue.replace(ids, Some(start));
        self.queue_uids = (0..len).map(|_| self.alloc_queue_uid()).collect();
        self.load_current(false);
    }

    /// Inserts `track_id` right after the currently playing track (or at the front if empty).
    pub fn play_next(&mut self, track_id: TrackId) {
        let insert_at = self.queue.current_index().map_or(0, |i| i + 1);
        self.queue.play_next([track_id]);
        let uid = self.alloc_queue_uid();
        self.queue_uids
            .insert(insert_at.min(self.queue_uids.len()), uid);
        self.push_set_next();
    }

    /// Appends `track_id` to the end of the queue.
    pub fn add_to_queue(&mut self, track_id: TrackId) {
        self.queue.append([track_id]);
        let uid = self.alloc_queue_uid();
        self.queue_uids.push(uid);
        self.push_set_next();
    }

    /// Jumps directly to item `index` in `queue.items()` and starts playing it.
    pub fn jump_to_queue_index(&mut self, index: usize) {
        if self.queue.jump_to(index).is_some() {
            self.load_current(false);
        }
    }

    /// Removes the queue item at `index` in `queue.items()`.
    pub fn remove_queue_index(&mut self, index: usize) {
        if index >= self.queue.len() {
            return;
        }
        let was_current = self.queue.current_index() == Some(index);
        if self.queue.remove(index).is_some() {
            self.queue_uids.remove(index);
            if was_current {
                self.load_current(!self.playing);
            } else {
                self.push_set_next();
            }
        }
    }

    /// Reorders queue item `from` to `to` via `Queue::move_item`.
    pub fn move_queue_item(&mut self, from: usize, to: usize) {
        if self.queue.move_item(from, to) && from < self.queue_uids.len() {
            let uid = self.queue_uids.remove(from);
            self.queue_uids.insert(to.min(self.queue_uids.len()), uid);
            self.push_set_next();
        }
    }

    /// Toggles play/pause, or starts playing the first track if idle.
    pub fn toggle_play(&mut self) {
        if self.current_track.is_none() {
            if !self.queue.is_empty() {
                if self.queue.jump_to(0).is_some() {
                    self.load_current(false);
                }
            } else if let Some(&first_idx) = self.visible_tracks.first() {
                let id = self.tracks[first_idx].id;
                self.play_from_visible(id);
            } else if let Some(first) = self.tracks.first() {
                let id = first.id;
                self.replace_queue(vec![id], 0);
            }
            return;
        }
        self.playing = !self.playing;
        self.last_tick_s = None;
        self.pending.push(if self.playing {
            PlayerCommand::Play
        } else {
            PlayerCommand::Pause
        });
    }

    /// Advances to the next track in the queue.
    pub fn next_track(&mut self) {
        if self.queue.next().is_some() {
            self.load_current(false);
        } else {
            self.playing = false;
            self.position_ms = 0;
            self.last_tick_s = None;
            self.pending.push(PlayerCommand::Pause);
        }
    }

    /// Restarts the current track if past 3 seconds, otherwise steps to the previous track.
    pub fn prev_track(&mut self) {
        if self.position_ms > 3_000 {
            self.seek_ms(0);
            return;
        }
        if self.queue.prev().is_some() {
            self.load_current(false);
        } else {
            self.seek_ms(0);
        }
    }

    /// Seeks to `ms` clamped to `0..=duration_ms`.
    pub fn seek_ms(&mut self, ms: u64) {
        let clamped = ms.min(self.duration_ms);
        self.position_ms = clamped;
        self.last_tick_s = None;
        self.pending.push(PlayerCommand::Seek(clamped));
    }

    /// Seeks to a normalized fraction `0.0..=1.0` of the current track.
    pub fn seek_frac(&mut self, frac: f32) {
        let ms = (frac.clamp(0.0, 1.0) as f64 * self.duration_ms as f64).round() as u64;
        self.seek_ms(ms);
    }

    /// Toggles shuffle on `Queue`.
    pub fn toggle_shuffle(&mut self) {
        self.queue.toggle_shuffle();
        self.push_set_next();
    }

    /// Cycles repeat mode: Off → All → One → Off.
    pub fn cycle_repeat(&mut self) {
        let next = match self.queue.repeat() {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        self.queue.set_repeat(next);
        self.push_set_next();
    }

    /// Sets volume (`0..=100`) and unmutes when raising volume above zero.
    pub fn set_volume(&mut self, vol: u8) {
        let clamped = vol.min(100);
        self.volume = clamped;
        if clamped > 0 && self.muted {
            self.muted = false;
            self.pending.push(PlayerCommand::SetMuted(false));
        }
        self.pending.push(PlayerCommand::SetVolume(clamped));
    }

    /// Toggles mute state.
    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.pending.push(PlayerCommand::SetMuted(self.muted));
    }

    /// Requests the host layer to open a folder picker and add a music directory.
    pub fn request_add_folder(&mut self) {
        self.intents.push(AppIntent::AddFolderRequested);
    }

    /// Drains all queued player commands (for the audio integration layer).
    pub fn drain_player_commands(&mut self) -> Vec<PlayerCommand> {
        std::mem::take(&mut self.pending)
    }

    /// Drains all queued host intents (e.g. `AddFolderRequested`).
    pub fn drain_intents(&mut self) -> Vec<AppIntent> {
        std::mem::take(&mut self.intents)
    }

    /// Advances simulated playback position when running on demo data without an audio backend.
    /// Returns `true` when the displayed second changed.
    pub fn tick(&mut self, now_s: f64) -> bool {
        if !self.playing || self.current_track.is_none() {
            self.last_tick_s = None;
            return false;
        }
        let before_sec = self.position_ms / 1000;
        if let Some(last) = self.last_tick_s {
            let delta_ms = ((now_s - last).max(0.0) * 1000.0) as u64;
            self.position_ms = self.position_ms.saturating_add(delta_ms);
        }
        self.last_tick_s = Some(now_s);
        let dur = if self.duration_ms == 0 {
            180_000
        } else {
            self.duration_ms
        };
        if self.position_ms >= dur {
            self.next_track();
            return true;
        }
        (self.position_ms / 1000) != before_sec
    }

    // ---- Cover image cache -----------------------------------------------------------------

    /// Lazily loads a cover thumbnail (`covers_dir/<hash>.jpg`) through Rune's `ImageCache`.
    /// Returns `None` when no file is available so the cover component falls back to a gradient.
    pub fn cover_image(&self, cover_id: Option<&CoverId>, size: f32) -> Option<Image> {
        let cover_id = cover_id?;
        let dir = self.covers_dir.as_ref()?;
        let cache = self.cache.as_ref()?;
        if let Some(img) = self.covers.borrow().get(cover_id) {
            return Some(img.clone());
        }
        let path = dir.join(format!("{}.jpg", cover_id.as_str()));
        let img = cache.file(&path, size, 2.0);
        let mut covers = self.covers.borrow_mut();
        let mut order = self.cover_order.borrow_mut();
        covers.insert(cover_id.clone(), img.clone());
        order.push(cover_id.clone());
        if order.len() > COVER_BUDGET {
            let old = order.remove(0);
            covers.remove(&old);
        }
        Some(img)
    }
}
