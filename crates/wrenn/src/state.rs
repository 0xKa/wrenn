//! App state, cached filtering/sorting, play queue integration, background workers, and player
//! command/event wiring.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::{FileDialogOptions, Image, ImageCache, PointerPress, TextEdit, Tx, Waker};
use rune_kit::{SortDir, SortableState, TableState};
use wrenn_audio::{Player, PlayerEvent};
use wrenn_core::{
    Album, AlbumId, Artist, CoverId, Playlist, PlaylistEntry, PlaylistId, Queue, Repeat,
    SearchIndex, Track, TrackId, fold_for_search,
};
use wrenn_platform::{
    ControlEvent, MediaControls, Metadata as MediaMetadata, Playback as MediaPlayback,
};

use crate::demo;
use crate::paths::{dropped_paths_to_folders, short_folder_label};
use crate::persistence::{PersistedPlayback, save_playback_state_to_db};
use crate::worker::{
    BackendConfig, BackendHandles, BgEvent, LibraryCommand, LibrarySnapshot, spawn_backend,
};

/// Maximum number of decoded cover images retained in memory at once.
const COVER_BUDGET: usize = 240;

/// Debounce window before persisting playback state changes to SQLite.
const PERSIST_DEBOUNCE_SECS: f64 = 0.5;

/// Auto-dismiss durations for non-error and error toasts.
const TOAST_INFO_SECS: f64 = 3.5;
const TOAST_ERROR_SECS: f64 = 5.0;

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

/// Commands queued by UI handlers for the audio player backend to drain.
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
    AddFolders(Vec<PathBuf>),
    RemoveFolder(PathBuf),
    RescanRequested,
}

/// Background scan progress displayed on the desk while indexing music folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanStatus {
    pub scanned: usize,
    pub total: usize,
}

/// Ephemeral toast notification displayed in the overlay layer.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastNotice {
    pub message: String,
    pub is_error: bool,
    pub expires_at: Option<f64>,
}

/// Abstraction over [`MediaControls`] so headless tests can assert outgoing MPRIS/media-control
/// updates without touching D-Bus.
pub trait MediaControlsSink: Send {
    fn set_metadata(&mut self, metadata: MediaMetadata) -> Result<(), wrenn_platform::Error>;
    fn set_playback(&mut self, playback: MediaPlayback) -> Result<(), wrenn_platform::Error>;
    fn set_volume(&mut self, volume: f64) -> Result<(), wrenn_platform::Error>;
}

impl MediaControlsSink for MediaControls {
    fn set_metadata(&mut self, metadata: MediaMetadata) -> Result<(), wrenn_platform::Error> {
        MediaControls::set_metadata(self, metadata)
    }

    fn set_playback(&mut self, playback: MediaPlayback) -> Result<(), wrenn_platform::Error> {
        MediaControls::set_playback(self, playback)
    }

    fn set_volume(&mut self, volume: f64) -> Result<(), wrenn_platform::Error> {
        MediaControls::set_volume(self, volume)
    }
}

/// Coarse playback status used to avoid pushing redundant MPRIS updates on `Position` ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaStatusKind {
    Playing,
    Paused,
    Stopped,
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

    // Music folders & background library/scanner status
    pub loading: bool,
    pub music_folders: Vec<PathBuf>,
    pub folders_open: bool,
    pub scan_progress: Option<ScanStatus>,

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

    // Outboxes for audio playback and host intents
    pub pending: Vec<PlayerCommand>,
    pub intents: Vec<AppIntent>,

    // Backend workers, player, and system media controls handles
    pub backend_config: Option<BackendConfig>,
    pub backend: Option<BackendHandles>,
    pub player: Option<Box<dyn Player>>,
    pub player_failed: bool,
    pub media_controls: Option<Box<dyn MediaControlsSink>>,
    last_media_metadata: Option<MediaMetadata>,
    last_media_status: Option<MediaStatusKind>,
    last_media_volume: Option<f64>,
    media_position_dirty: bool,
    media_volume_dirty: bool,
    pending_restore_seek: Option<(PathBuf, u64)>,
    consecutive_errors: usize,
    persist_dirty: bool,
    persist_due_at: Option<f64>,
    last_window_title: String,

    // Chrome, overlays & theme state
    /// Optional theme override for scenes or manual toggles; `None` follows `cx.system_dark()`.
    pub dark_override: Option<bool>,
    /// User's expanded/tucked choice for the narrow-window (680–1080 px) right rail.
    /// Defaults to `false` (tucked 88 px peeking strips).
    pub narrow_rail_expanded: bool,
    /// Active bottom-sheet mode in small windows (< 680 px): `true` shows the `Up next` queue tab,
    /// `false` shows the current library `view`. Preserves `view` when resizing back to wider modes.
    pub small_show_queue: bool,
    pub menu: Option<PointerPress>,
    pub menu_track: Option<TrackId>,
    pub toast: Option<ToastNotice>,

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
    /// Constructs app state backed by real or generated `wrenn-core` library data (no background
    /// workers or real audio).
    pub fn with_library(
        tracks: Vec<Track>,
        albums: Vec<Album>,
        artists: Vec<Artist>,
        playlists: Vec<Playlist>,
        playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    ) -> Self {
        let mut s = Self::base();
        s.set_library(tracks, albums, artists, playlists, playlist_entries);
        s
    }

    fn base() -> Self {
        Self {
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
            loading: false,
            music_folders: Vec::new(),
            folders_open: false,
            scan_progress: None,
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
            pending: Vec::new(),
            intents: Vec::new(),
            backend_config: None,
            backend: None,
            player: None,
            player_failed: false,
            media_controls: None,
            last_media_metadata: None,
            last_media_status: None,
            last_media_volume: None,
            media_position_dirty: false,
            media_volume_dirty: false,
            pending_restore_seek: None,
            consecutive_errors: 0,
            persist_dirty: false,
            persist_due_at: None,
            last_window_title: "Wrenn".to_owned(),
            dark_override: None,
            narrow_rail_expanded: false,
            small_show_queue: true,
            menu: None,
            menu_track: None,
            toast: None,
            cache: None,
            covers: RefCell::new(HashMap::new()),
            cover_order: RefCell::new(Vec::new()),
        }
    }

    /// Lightweight initial state for a real app launch: does zero disk or audio I/O so the first
    /// frame renders immediately, then `AppSpec::setup` spawns the background workers.
    pub fn for_backend(config: BackendConfig) -> Self {
        let mut s = Self::base();
        s.loading = true;
        s.covers_dir = Some(config.paths.covers_dir.clone());
        s.backend_config = Some(config);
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
        Self::base()
    }

    /// Starts the background library/scanner and audio initialization threads if configured.
    /// Called once from `AppSpec::setup` with Rune's event-loop `Waker`.
    pub fn start_backend(&mut self, waker: Waker) {
        if let Some(config) = self.backend_config.take() {
            self.covers_dir = Some(config.paths.covers_dir.clone());
            self.backend = Some(spawn_backend(config, waker));
        }
    }

    /// Attaches a [`Player`] implementation (real `MpvPlayer` or a test fake) and flushes any
    /// commands queued before it became ready.
    pub fn set_player(&mut self, player: Box<dyn Player>) {
        self.player = Some(player);
        self.player_failed = false;
        self.flush_player_commands();
    }

    /// Attaches system media controls (real `wrenn_platform::MediaControls` or a test fake) and
    /// immediately publishes the current metadata, playback status/position, and volume.
    pub fn set_media_controls(&mut self, controls: Box<dyn MediaControlsSink>) {
        self.media_controls = Some(controls);
        self.last_media_metadata = None;
        self.last_media_status = None;
        self.last_media_volume = None;
        self.media_position_dirty = true;
        self.media_volume_dirty = true;
        self.sync_media_controls();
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

    /// Applies the initial library snapshot loaded from SQLite and restores persisted playback
    /// state paused at the saved position.
    pub fn apply_library_loaded(
        &mut self,
        snapshot: LibrarySnapshot,
        persisted: PersistedPlayback,
    ) {
        self.loading = false;
        self.music_folders = snapshot.folders;
        self.set_library(
            snapshot.tracks,
            snapshot.albums,
            snapshot.artists,
            snapshot.playlists,
            snapshot.playlist_entries,
        );
        self.restore_playback(persisted);
    }

    /// Refreshes library data after a background scan or folder change while preserving selection,
    /// queue, and now-playing state by [`TrackId`].
    pub fn refresh_library(&mut self, snapshot: LibrarySnapshot) {
        self.loading = false;
        self.music_folders = snapshot.folders;

        let selected_keys: Vec<String> = self.table.selected().map(str::to_owned).collect();

        self.set_library(
            snapshot.tracks,
            snapshot.albums,
            snapshot.artists,
            snapshot.playlists,
            snapshot.playlist_entries,
        );

        // Fall back gracefully if a drilled-in artist/album/playlist disappeared.
        match &self.view {
            View::Album(aid) if !self.album_index.contains_key(aid) => {
                self.view = View::Albums;
                self.recompute();
            }
            View::Artist(name) if !self.artist_tracks.contains_key(name) => {
                self.view = View::Artists;
                self.recompute();
            }
            View::Playlist(pid) if self.playlist(*pid).is_none() => {
                self.view = View::Playlists;
                self.recompute();
            }
            _ => {}
        }

        // Preserve table selection by TrackId key (`t<id>`) if the selected track still exists.
        if let Some(sel) = selected_keys.first() {
            let still_exists = sel
                .strip_prefix('t')
                .and_then(|num| num.parse::<i64>().ok())
                .map(TrackId)
                .is_some_and(|tid| self.track_index.contains_key(&tid));
            if !still_exists {
                self.table.clear_selection();
            }
        }

        // Prune queue entries whose tracks were deleted while preserving surviving TrackIds.
        let mut removed_current = false;
        let mut queue_changed = false;
        let missing_indices: Vec<usize> = self
            .queue
            .items()
            .iter()
            .enumerate()
            .filter_map(|(i, tid)| (!self.track_index.contains_key(tid)).then_some(i))
            .collect();
        for idx in missing_indices.into_iter().rev() {
            if self.queue.current_index() == Some(idx) {
                removed_current = true;
            }
            if self.queue.remove(idx).is_some() && idx < self.queue_uids.len() {
                self.queue_uids.remove(idx);
                queue_changed = true;
            }
        }

        if removed_current {
            self.load_current(!self.playing);
        } else if let Some(cur_id) = self.current_track {
            if let Some(tr) = self.track(cur_id) {
                if self.duration_ms == 0 {
                    self.duration_ms = tr.duration_ms;
                }
                self.push_set_next();
            } else {
                self.current_track = self.queue.current();
                self.load_current(true);
            }
        }

        if queue_changed {
            self.mark_persist_dirty();
        }
    }

    /// Captures the current playback state for persistence in SQLite.
    pub fn persisted_playback(&self) -> PersistedPlayback {
        PersistedPlayback {
            queue: self.queue.items().to_vec(),
            current_index: self.queue.current_index(),
            position_ms: self.position_ms,
            volume: self.volume,
            muted: self.muted,
            shuffle: self.queue.is_shuffled(),
            repeat: self.queue.repeat(),
        }
    }

    /// Restores persisted queue, position, volume, mute, shuffle, and repeat settings, loading
    /// the saved track paused at its saved position.
    pub fn restore_playback(&mut self, pb: PersistedPlayback) {
        self.volume = pb.volume.min(100);
        self.muted = pb.muted;
        self.pending.push(PlayerCommand::SetVolume(self.volume));
        self.pending.push(PlayerCommand::SetMuted(self.muted));

        self.queue.set_repeat(pb.repeat);
        self.queue.set_shuffle(pb.shuffle);

        // Keep only queue items that still exist in the library, remapping `current_index`.
        let mut surviving = Vec::with_capacity(pb.queue.len());
        let mut mapped_current: Option<usize> = None;
        for (orig_idx, tid) in pb.queue.into_iter().enumerate() {
            if self.track_index.contains_key(&tid) {
                if pb.current_index == Some(orig_idx) {
                    mapped_current = Some(surviving.len());
                }
                surviving.push(tid);
            }
        }

        if surviving.is_empty() {
            self.queue.clear();
            self.queue_uids.clear();
            self.current_track = None;
            self.position_ms = 0;
            self.duration_ms = 0;
            self.playing = false;
            return;
        }

        let len = surviving.len();
        self.queue.replace(surviving, mapped_current);
        self.queue_uids = (0..len).map(|_| self.alloc_queue_uid()).collect();

        self.current_track = self.queue.current();
        self.playing = false;
        self.seek_preview = None;
        self.media_position_dirty = true;

        if let Some(id) = self.current_track
            && let Some((dur, path)) = self.track(id).map(|tr| (tr.duration_ms, tr.path.clone()))
        {
            self.duration_ms = dur;
            let restored_pos = if dur > 0 {
                pb.position_ms.min(dur)
            } else {
                pb.position_ms
            };
            self.position_ms = restored_pos;
            self.pending_restore_seek = (restored_pos > 0).then(|| (path.clone(), restored_pos));
            self.pending.push(PlayerCommand::Load {
                path,
                start_paused: true,
            });
            self.push_set_next();
        }
    }

    /// Resolves effective dark mode (`dark_override` wins over system setting).
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.dark_override.unwrap_or(system_dark)
    }

    /// Computes the window title: `"Wrenn"`, or `"<title> — <artist> · Wrenn"` while playing.
    pub fn window_title(&self) -> String {
        if self.playing
            && let Some(tr) = self.current_track.and_then(|id| self.track(id))
        {
            return format!("{} — {} · Wrenn", tr.title, tr.artist);
        }
        "Wrenn".to_owned()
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

    /// Shows an auto-dismissing toast notification.
    pub fn show_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastNotice {
            message: message.into(),
            is_error,
            expires_at: None,
        });
    }

    /// Toggles the narrow-window push-docked right rail between tucked (88 px) and expanded (264 px).
    pub fn toggle_narrow_rail(&mut self) {
        self.narrow_rail_expanded = !self.narrow_rail_expanded;
    }

    /// Switches to `view`, clears table selection and open context menu, and refreshes cached rows.
    pub fn set_view(&mut self, view: View) {
        self.small_show_queue = false;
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

    fn mark_persist_dirty(&mut self) {
        self.persist_dirty = true;
        self.persist_due_at = None;
    }

    fn push_set_next(&mut self) {
        let next_path = self
            .queue
            .peek_next()
            .and_then(|id| self.track(id))
            .map(|t| t.path.clone());
        self.pending.push(PlayerCommand::SetNext(next_path));
    }

    fn load_current(&mut self, start_paused: bool) {
        self.current_track = self.queue.current();
        self.position_ms = 0;
        self.seek_preview = None;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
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
        self.mark_persist_dirty();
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
        self.consecutive_errors = 0;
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
        self.mark_persist_dirty();
    }

    /// Appends `track_id` to the end of the queue.
    pub fn add_to_queue(&mut self, track_id: TrackId) {
        self.queue.append([track_id]);
        let uid = self.alloc_queue_uid();
        self.queue_uids.push(uid);
        self.push_set_next();
        self.mark_persist_dirty();
    }

    /// Jumps directly to item `index` in `queue.items()` and starts playing it.
    pub fn jump_to_queue_index(&mut self, index: usize) {
        self.consecutive_errors = 0;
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
                self.mark_persist_dirty();
            }
        }
    }

    /// Reorders queue item `from` to `to` via `Queue::move_item`.
    pub fn move_queue_item(&mut self, from: usize, to: usize) {
        if self.queue.move_item(from, to) && from < self.queue_uids.len() {
            let uid = self.queue_uids.remove(from);
            self.queue_uids.insert(to.min(self.queue_uids.len()), uid);
            self.push_set_next();
            self.mark_persist_dirty();
        }
    }

    /// Starts or resumes playback, loading the first available track if currently stopped/idle.
    pub fn play(&mut self) {
        if self.current_track.is_some() {
            if !self.playing {
                self.playing = true;
                self.pending.push(PlayerCommand::Play);
                self.mark_persist_dirty();
            }
            return;
        }
        if self.queue.current().is_some() {
            self.load_current(false);
        } else if !self.queue.is_empty() {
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
    }

    /// Pauses playback when a track is currently playing.
    pub fn pause(&mut self) {
        if self.current_track.is_some() && self.playing {
            self.playing = false;
            self.pending.push(PlayerCommand::Pause);
            self.mark_persist_dirty();
        }
    }

    /// Stops playback and clears the active track while keeping the queue items intact.
    pub fn stop_playback(&mut self) {
        self.current_track = None;
        self.playing = false;
        self.position_ms = 0;
        self.duration_ms = 0;
        self.seek_preview = None;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        self.pending.push(PlayerCommand::Stop);
        self.mark_persist_dirty();
    }

    /// Toggles play/pause, or starts playing the first track if idle.
    pub fn toggle_play(&mut self) {
        if self.current_track.is_none() || !self.playing {
            self.play();
        } else {
            self.pause();
        }
    }

    /// Advances to the next track in the queue.
    pub fn next_track(&mut self) {
        self.consecutive_errors = 0;
        if self.queue.next().is_some() {
            self.load_current(false);
        } else {
            self.playing = false;
            self.position_ms = 0;
            self.pending.push(PlayerCommand::Pause);
            self.mark_persist_dirty();
        }
    }

    /// Restarts the current track if past 3 seconds, otherwise steps to the previous track.
    pub fn prev_track(&mut self) {
        self.consecutive_errors = 0;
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
        let clamped = if self.duration_ms > 0 {
            ms.min(self.duration_ms)
        } else {
            ms
        };
        self.position_ms = clamped;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        self.pending.push(PlayerCommand::Seek(clamped));
        self.mark_persist_dirty();
    }

    /// Seeks relative to the current position by `delta_ms` (positive = forward, negative =
    /// backward), clamping to `0..=duration_ms`.
    pub fn seek_relative_ms(&mut self, delta_ms: i64) {
        if self.current_track.is_none() {
            return;
        }
        let target = if delta_ms >= 0 {
            self.position_ms.saturating_add(delta_ms.unsigned_abs())
        } else {
            self.position_ms.saturating_sub(delta_ms.unsigned_abs())
        };
        self.seek_ms(target);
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
        self.mark_persist_dirty();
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
        self.mark_persist_dirty();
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
        self.mark_persist_dirty();
    }

    /// Toggles mute state.
    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.pending.push(PlayerCommand::SetMuted(self.muted));
        self.mark_persist_dirty();
    }

    // ---- Folders & Intents -----------------------------------------------------------------

    /// Requests the host layer to open a folder picker and add a music directory.
    pub fn request_add_folder(&mut self) {
        self.folders_open = false;
        self.intents.push(AppIntent::AddFolderRequested);
    }

    /// Queues a folder chosen from the picker or drop handler to be saved and scanned.
    pub fn add_music_folders(&mut self, folders: Vec<PathBuf>) {
        if folders.is_empty() {
            return;
        }
        let msg = if folders.len() == 1 {
            format!("Added folder {}", short_folder_label(&folders[0]))
        } else {
            format!("Added {} folders", folders.len())
        };
        self.show_toast(msg, false);
        self.intents.push(AppIntent::AddFolders(folders));
    }

    /// Handles OS files/folders dropped onto the window: adds their directories and scans them.
    pub fn handle_dropped_paths(&mut self, paths: &[PathBuf]) {
        let folders = dropped_paths_to_folders(paths);
        if !folders.is_empty() {
            self.add_music_folders(folders);
        }
    }

    /// Requests removal of a configured music folder and its tracks.
    pub fn request_remove_folder(&mut self, folder: PathBuf) {
        self.intents.push(AppIntent::RemoveFolder(folder));
    }

    /// Requests an incremental rescan of all configured music folders.
    pub fn request_rescan(&mut self) {
        if !self.music_folders.is_empty() && self.scan_progress.is_none() {
            self.intents.push(AppIntent::RescanRequested);
        }
    }

    /// Drains all queued player commands.
    pub fn drain_player_commands(&mut self) -> Vec<PlayerCommand> {
        std::mem::take(&mut self.pending)
    }

    /// Drains all queued host intents.
    pub fn drain_intents(&mut self) -> Vec<AppIntent> {
        std::mem::take(&mut self.intents)
    }

    // ---- PlayerEvent & Background Polling --------------------------------------------------

    /// Applies one [`PlayerEvent`] from the audio backend to UI state. Returns `true` if visible
    /// state changed.
    pub fn apply_player_event(&mut self, ev: PlayerEvent) -> bool {
        match ev {
            PlayerEvent::Loaded { path, duration_ms } => {
                self.consecutive_errors = 0;
                if duration_ms > 0 {
                    self.duration_ms = duration_ms;
                }
                if let Some((restore_path, pos_ms)) = self.pending_restore_seek.take() {
                    if restore_path == path {
                        let clamped = if self.duration_ms > 0 {
                            pos_ms.min(self.duration_ms)
                        } else {
                            pos_ms
                        };
                        self.position_ms = clamped;
                        self.media_position_dirty = true;
                        self.pending.push(PlayerCommand::Seek(clamped));
                    } else {
                        self.pending_restore_seek = Some((restore_path, pos_ms));
                    }
                }
                true
            }
            PlayerEvent::Position(ms) => {
                if self.seek_preview.is_some() {
                    return false;
                }
                let changed = self.position_ms != ms;
                self.position_ms = ms;
                changed
            }
            PlayerEvent::Playing => {
                let changed = !self.playing;
                self.playing = true;
                changed
            }
            PlayerEvent::Paused => {
                let changed = self.playing;
                self.playing = false;
                if changed {
                    self.mark_persist_dirty();
                }
                changed
            }
            PlayerEvent::TrackAdvanced { path } => {
                self.consecutive_errors = 0;
                self.queue.next();
                self.current_track = self.queue.current();
                self.position_ms = 0;
                self.seek_preview = None;
                self.pending_restore_seek = None;
                self.media_position_dirty = true;
                if let Some((tid, dur)) = self
                    .current_track
                    .and_then(|id| self.track(id))
                    .or_else(|| self.track_by_path(&path))
                    .map(|tr| (tr.id, tr.duration_ms))
                {
                    self.current_track = Some(tid);
                    self.duration_ms = dur;
                }
                self.push_set_next();
                self.mark_persist_dirty();
                true
            }
            PlayerEvent::Ended => {
                self.playing = false;
                self.position_ms = 0;
                self.seek_preview = None;
                self.media_position_dirty = true;
                self.mark_persist_dirty();
                true
            }
            PlayerEvent::Error { path, .. } => {
                let title = self.title_for_error(&path);
                self.show_toast(format!("Couldn't play {title}"), true);
                self.consecutive_errors += 1;

                let can_skip = self.queue.repeat() != Repeat::One
                    && self.consecutive_errors < self.queue.len().max(1);
                if can_skip && self.queue.next().is_some() {
                    self.load_current(false);
                } else {
                    self.playing = false;
                    self.position_ms = 0;
                    self.seek_preview = None;
                    self.pending.push(PlayerCommand::Stop);
                    self.mark_persist_dirty();
                }
                true
            }
            PlayerEvent::Volume(vol) => {
                let clamped = vol.min(100);
                let changed = self.volume != clamped;
                self.volume = clamped;
                changed
            }
            PlayerEvent::Muted(muted) => {
                let changed = self.muted != muted;
                self.muted = muted;
                changed
            }
        }
    }

    fn track_by_path(&self, path: &Path) -> Option<&Track> {
        self.tracks.iter().find(|t| t.path == path)
    }

    fn title_for_error(&self, path: &Path) -> String {
        if let Some(tr) = self.track_by_path(path) {
            return tr.title.clone();
        }
        if let Some(tr) = self.current_track.and_then(|id| self.track(id)) {
            return tr.title.clone();
        }
        path.file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("track")
            .to_owned()
    }

    /// Flushes queued [`PlayerCommand`]s into the attached [`Player`] backend.
    ///
    /// If `player` is not initialized yet (and hasn't failed), commands stay buffered in
    /// `self.pending` until `PlayerReady` arrives.
    pub fn flush_player_commands(&mut self) {
        if self.player_failed {
            self.pending.clear();
            return;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let cmds = std::mem::take(&mut self.pending);
        for cmd in cmds {
            match cmd {
                PlayerCommand::Load { path, start_paused } => player.load(&path, start_paused),
                PlayerCommand::SetNext(path) => player.set_next(path.as_deref()),
                PlayerCommand::Play => player.play(),
                PlayerCommand::Pause => player.pause(),
                PlayerCommand::Stop => player.stop(),
                PlayerCommand::Seek(ms) => player.seek(ms),
                PlayerCommand::SetVolume(vol) => player.set_volume(vol),
                PlayerCommand::SetMuted(muted) => player.set_muted(muted),
            }
        }
    }

    /// Applies an incoming system media control event (MPRIS / media keys) like the UI's own
    /// handlers. Returns `true` if visible state changed.
    pub fn apply_media_control(&mut self, ev: ControlEvent, tx: &mut Tx) -> bool {
        match ev {
            ControlEvent::Play => {
                self.play();
                true
            }
            ControlEvent::Pause => {
                self.pause();
                true
            }
            ControlEvent::Toggle => {
                self.toggle_play();
                true
            }
            ControlEvent::Next => {
                self.next_track();
                true
            }
            ControlEvent::Previous => {
                self.prev_track();
                true
            }
            ControlEvent::Stop => {
                self.stop_playback();
                true
            }
            ControlEvent::Seek(delta_ms) => {
                if self.current_track.is_some() {
                    self.seek_relative_ms(delta_ms);
                    true
                } else {
                    false
                }
            }
            ControlEvent::SetPosition(ms) => {
                if self.current_track.is_some() {
                    self.seek_ms(ms);
                    true
                } else {
                    false
                }
            }
            ControlEvent::SetVolume(vol) => {
                let vol_u8 = (vol.clamp(0.0, 1.0) * 100.0).round() as u8;
                self.set_volume(vol_u8);
                // Echo back the clamped volume so MPRIS clients reflect the applied value.
                self.media_volume_dirty = true;
                true
            }
            ControlEvent::Raise => {
                let key = tx.window_key().unwrap_or("main").to_owned();
                tx.focus_window(key);
                false
            }
            ControlEvent::Quit => {
                tx.quit();
                false
            }
        }
    }

    fn current_media_metadata(&self) -> MediaMetadata {
        let Some(tr) = self.current_track.and_then(|id| self.track(id)) else {
            return MediaMetadata::default();
        };
        let cover_path = tr
            .cover
            .as_ref()
            .zip(self.covers_dir.as_ref())
            .map(|(cid, dir)| dir.join(format!("{}.jpg", cid.as_str())));
        let duration_ms = (self.duration_ms > 0)
            .then_some(self.duration_ms)
            .or_else(|| (tr.duration_ms > 0).then_some(tr.duration_ms));
        MediaMetadata {
            title: Some(tr.title.clone()),
            artist: Some(tr.artist.clone()),
            album: Some(tr.album.clone()),
            cover_path,
            duration_ms,
        }
    }

    fn current_media_playback(&self) -> (MediaStatusKind, MediaPlayback) {
        if self.current_track.is_none() {
            (MediaStatusKind::Stopped, MediaPlayback::Stopped)
        } else if self.playing {
            (
                MediaStatusKind::Playing,
                MediaPlayback::Playing {
                    position_ms: self.position_ms,
                },
            )
        } else {
            (
                MediaStatusKind::Paused,
                MediaPlayback::Paused {
                    position_ms: self.position_ms,
                },
            )
        }
    }

    fn effective_media_volume(&self) -> f64 {
        if self.muted {
            0.0
        } else {
            f64::from(self.volume.min(100)) / 100.0
        }
    }

    /// Pushes metadata on track change, playback status on play/pause/stop, position on seek or
    /// play/pause/track change (never on regular `PlayerEvent::Position` ticks), and volume on
    /// volume/mute changes.
    pub fn sync_media_controls(&mut self) {
        if self.media_controls.is_none() {
            return;
        }
        let meta = self.current_media_metadata();
        let (status_kind, playback) = self.current_media_playback();
        let volume = self.effective_media_volume();

        let metadata_changed = self.last_media_metadata.as_ref() != Some(&meta);
        let status_changed = self.last_media_status != Some(status_kind);
        let push_playback = status_changed || metadata_changed || self.media_position_dirty;
        let push_volume = self.last_media_volume != Some(volume) || self.media_volume_dirty;

        let Some(controls) = self.media_controls.as_mut() else {
            return;
        };

        if metadata_changed {
            if let Err(err) = controls.set_metadata(meta.clone()) {
                eprintln!("wrenn: failed to update media metadata: {err}");
            }
            self.last_media_metadata = Some(meta);
        }
        if push_playback {
            if let Err(err) = controls.set_playback(playback) {
                eprintln!("wrenn: failed to update media playback: {err}");
            }
            self.last_media_status = Some(status_kind);
            self.media_position_dirty = false;
        }
        if push_volume {
            if let Err(err) = controls.set_volume(volume) {
                eprintln!("wrenn: failed to update media volume: {err}");
            }
            self.last_media_volume = Some(volume);
            self.media_volume_dirty = false;
        }
    }

    /// Runs on every `AppSpec::poll` turn: drains background events, executes player commands and
    /// host intents, handles debounced persistence and toast expiry, and keeps the window title
    /// and system media controls in sync. Never arms periodic wakeups when paused or idle.
    pub fn poll_background(&mut self, now_s: f64, tx: &mut Tx) -> bool {
        let mut changed = false;

        // 1. Drain background events from `wrenn-library`, `wrenn-audio-init`, and `wrenn-mpv`.
        let mut events = Vec::new();
        if let Some(backend) = &self.backend {
            while let Ok(ev) = backend.bg_rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                BgEvent::LibraryLoaded {
                    snapshot,
                    persisted,
                } => {
                    self.apply_library_loaded(snapshot, persisted);
                    changed = true;
                }
                BgEvent::LibraryError(msg) => {
                    self.loading = false;
                    self.scan_progress = None;
                    self.show_toast(msg, true);
                    changed = true;
                }
                BgEvent::ScanStarted => {
                    self.scan_progress = Some(ScanStatus {
                        scanned: 0,
                        total: 0,
                    });
                    changed = true;
                }
                BgEvent::ScanProgress { scanned, total } => {
                    let next = Some(ScanStatus { scanned, total });
                    if self.scan_progress != next {
                        self.scan_progress = next;
                        changed = true;
                    }
                }
                BgEvent::ScanFinished { snapshot, report } => {
                    self.scan_progress = None;
                    self.refresh_library(snapshot);
                    if let Some(first_skipped) = report.skipped_roots.first() {
                        let msg = if report.skipped_roots.len() == 1 {
                            format!(
                                "Skipped unavailable folder {}",
                                short_folder_label(first_skipped)
                            )
                        } else {
                            format!("Skipped {} unavailable folders", report.skipped_roots.len())
                        };
                        self.show_toast(msg, false);
                    }
                    changed = true;
                }
                BgEvent::FoldersUpdated { snapshot } => {
                    self.refresh_library(snapshot);
                    changed = true;
                }
                BgEvent::PlayerReady(player) => {
                    self.set_player(player);
                }
                BgEvent::PlayerInitFailed(err) => {
                    self.player_failed = true;
                    self.pending.clear();
                    self.show_toast(format!("Audio unavailable: {err}"), true);
                    changed = true;
                }
                BgEvent::Player(pev) => {
                    if self.apply_player_event(pev) {
                        changed = true;
                    }
                }
                BgEvent::MediaControlsReady(controls) => {
                    self.set_media_controls(Box::new(controls));
                }
                BgEvent::MediaControl(ev) => {
                    if self.apply_media_control(ev, tx) {
                        changed = true;
                    }
                }
            }
        }

        // 2. Drain UI intents (folder picker, add/remove folders, rescan).
        let intents = self.drain_intents();
        for intent in intents {
            match intent {
                AppIntent::AddFolderRequested => {
                    let opts = FileDialogOptions {
                        title: "Add music folder".to_owned(),
                        confirm_label: Some("Add folder".to_owned()),
                        ..FileDialogOptions::default()
                    };
                    tx.open_folder(opts, |s: &mut State, result, _tx| match result {
                        Ok(Some(path)) => s.add_music_folders(vec![path]),
                        Ok(None) => {}
                        Err(err) => {
                            s.show_toast(format!("Couldn't open folder picker: {err}"), true);
                        }
                    });
                }
                AppIntent::AddFolders(folders) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::AddFolders(folders));
                    } else {
                        for dir in folders {
                            if !self.music_folders.contains(&dir) {
                                self.music_folders.push(dir);
                                changed = true;
                            }
                        }
                    }
                }
                AppIntent::RemoveFolder(dir) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::RemoveFolder(dir));
                    } else {
                        let before = self.music_folders.len();
                        self.music_folders.retain(|f| f != &dir);
                        if self.music_folders.len() != before {
                            changed = true;
                        }
                    }
                }
                AppIntent::RescanRequested => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::Rescan);
                    }
                }
            }
        }

        // 3. Flush queued playback commands to the audio backend.
        self.flush_player_commands();

        // 4. Debounced playback state persistence (only arms a one-shot timer while dirty).
        if self.persist_dirty && self.backend.is_some() && !self.loading {
            match self.persist_due_at {
                None => {
                    self.persist_due_at = Some(now_s + PERSIST_DEBOUNCE_SECS);
                    tx.wake_after(Duration::from_secs_f64(PERSIST_DEBOUNCE_SECS));
                }
                Some(due) if now_s >= due => {
                    let snapshot = self.persisted_playback();
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::SavePlayback(snapshot));
                    }
                    self.persist_dirty = false;
                    self.persist_due_at = None;
                }
                Some(due) => {
                    tx.wake_after(Duration::from_secs_f64((due - now_s).max(0.01)));
                }
            }
        }

        // 5. Auto-dismiss ephemeral toasts (one-shot timer, never fires while no toast is visible).
        if let Some(toast) = &mut self.toast {
            let dur = if toast.is_error {
                TOAST_ERROR_SECS
            } else {
                TOAST_INFO_SECS
            };
            match toast.expires_at {
                None => {
                    toast.expires_at = Some(now_s + dur);
                    tx.wake_after(Duration::from_secs_f64(dur));
                }
                Some(exp) if now_s >= exp => {
                    self.toast = None;
                    changed = true;
                }
                Some(exp) => {
                    tx.wake_after(Duration::from_secs_f64((exp - now_s).max(0.01)));
                }
            }
        }

        // 6. Keep the OS window title and system media controls updated cheaply (only sends when
        // relevant state changes; never pushes on ordinary playback position ticks).
        let title = self.window_title();
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            tx.set_title(title);
        }
        self.sync_media_controls();

        changed
    }

    /// Persists playback state synchronously and cleanly shuts down background workers on quit.
    pub fn flush_on_quit(&mut self) {
        if let Some(backend) = self.backend.take() {
            if !self.loading {
                let snapshot = self.persisted_playback();
                let _ = save_playback_state_to_db(&backend.db_path, &snapshot);
            }
            let _ = backend.lib_tx.send(LibraryCommand::Shutdown);
        }
        // Dropping `MediaControls` detaches from MPRIS and releases the bus name cleanly.
        self.media_controls = None;
        // Dropping `MpvPlayer` wakes and joins the `wrenn-mpv` thread cleanly.
        self.player = None;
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

/// Formats an integer with comma thousands separators (e.g. `1234` -> `"1,234"`).
pub fn format_count(n: usize) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
