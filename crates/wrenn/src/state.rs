//! App state, cached filtering/sorting, play queue integration, background workers, and player
//! command/event wiring.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use rune::{
    ColorScheme, FileDialogOptions, Image, ImageCache, ImageLimits, Phase, Pixels, PointerPress,
    TextEdit, Tx, Waker, WindowGeometry,
};
use rune_kit::{SortDir, SortableState, TableState};
use wrenn_audio::{Player, PlayerEvent};
use wrenn_cli::TrackJson;
use wrenn_cli::control::{
    ControlReply, LibraryChangedJson, OpenJson, PlaybackStateJson, QueueEntryJson, QueueJson,
    ScanProgressJson, StatusJson,
};
use wrenn_core::{
    Album, AlbumId, Artist, CoverFit, CoverId, CoverRemoval, CoverRestoration, ImportReport,
    NewPlaylistEntry, Playlist, PlaylistEntry, PlaylistId, PreviousCover, PreviousCoverId,
    PreviousCovers, Queue, Repeat, SUPPORTED_COVER_EXTENSIONS, SearchIndex, SongRename, Track,
    TrackId, TrackSortColumn, file_title, fold_for_search, is_supported_audio_path,
    is_supported_cover_path, is_supported_playlist_path, preview_cover_removal,
    preview_cover_restoration, renamed_path, sort_track_indices, unix_now,
};
use wrenn_platform::{
    ControlEvent, MediaControls, Metadata as MediaMetadata, Playback as MediaPlayback,
};

use crate::control::{BoundControlSocket, ControlServer, apply_control_command};
use crate::demo;
use crate::focus::Focus;
use crate::motion::Motion;
use crate::paths::{dropped_paths_to_folders, short_folder_label, tilde_path};
use crate::persistence::PersistedPlayback;
use crate::settings::{SettingChange, Settings, Theme, parse_days};
use crate::song_art::SongArt;
use crate::tint::Tint;
use crate::ui::LayoutMode;
use crate::volume::{DEFAULT_VOLUME, Volumes};
use crate::window::{WindowMemory, WindowState};
use crate::worker::{
    BackendConfig, BackendHandles, BgEvent, LibraryCommand, LibrarySnapshot, LoadedCover,
    PlaylistsSnapshot, PreparedLibrary, SharedCover, Undo, spawn_backend,
};

/// Bounded timeout when joining `wrenn-library` on quit so pending saves/edits finish without
/// ever hanging app exit.
const QUIT_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Most cover images kept at once. The songs list of a 4K window has about 170, with the rows it
/// prepares above and below.
const COVER_BUDGET: usize = 256;

/// Most pixels they may have together: as many as 64 covers of the largest size.
const COVER_PIXEL_BUDGET: usize = 64 * 256 * 256;

/// Decode/upload policy for cover thumbnails: cap at 256 px, skip extra mipmaps (tiles decode
/// directly to display pixel size), and release CPU pixel buffers once uploaded to the GPU.
const COVER_LIMITS: ImageLimits = ImageLimits::new()
    .with_max_side(256)
    .with_mips(false)
    .with_gpu_only(true);

/// Debounce window before persisting playback state changes to SQLite.
const PERSIST_DEBOUNCE_SECS: f64 = 0.5;

/// Auto-dismiss durations for non-error and error toasts.
const TOAST_INFO_SECS: f64 = 3.5;
const TOAST_ERROR_SECS: f64 = 5.0;
/// Longer, so there is time to look at the new cover before deciding to undo it.
const TOAST_UNDO_SECS: f64 = 10.0;

/// The times previous covers can be kept for with one click.
pub const PREVIOUS_COVER_DAY_PRESETS: [u32; 3] = [7, 30, 90];

/// Top-level folder tab in the library sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Songs,
    Artists,
    Playlists,
}

/// Active view inside the library sheet (tabs plus drill-down views).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Songs,
    Artists,
    Artist(String),
    Playlists,
    Playlist(PlaylistId),
}

impl View {
    /// Returns the folder tab that owns this view.
    pub fn tab(&self) -> Tab {
        match self {
            View::Songs => Tab::Songs,
            View::Artists | View::Artist(_) => Tab::Artists,
            View::Playlists | View::Playlist(_) => Tab::Playlists,
        }
    }
}

/// A page of Settings, shown in the library sheet in place of the current view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    /// The list of sections. Only small windows show it as a page of its own; larger ones always
    /// have the list at the side and show Appearance here.
    Index,
    Appearance,
    Playback,
    BigView,
    Covers,
    SavedCovers,
    About,
}

/// Commands queued by UI handlers for the audio player backend to drain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    Load {
        path: PathBuf,
        start_paused: bool,
        generation: u64,
        level: u8,
    },
    /// The next song and its level.
    SetNext(Option<(PathBuf, u8)>),
    SetLevel(PathBuf, u8),
    Renamed(PathBuf, PathBuf),
    Play,
    Pause,
    Stop,
    Seek(u64),
    SetVolume(u8),
    SetMuted(bool),
}

/// Non-playback UI intents queued for the host integration layer.
#[derive(Clone, Debug, PartialEq)]
pub enum AppIntent {
    AddFolderRequested,
    AddFolders(Vec<PathBuf>),
    RemoveFolder(PathBuf),
    RescanRequested,
    ImportPlaylistRequested,
    ImportPlaylist {
        seq: u64,
        path: PathBuf,
    },
    ExportPlaylistRequested(PlaylistId),
    ExportPlaylist {
        id: PlaylistId,
        path: PathBuf,
    },
    CreatePlaylist {
        seq: u64,
        name: String,
        entries: Vec<NewPlaylistEntry>,
        open_after: bool,
        toast: Option<String>,
    },
    RenamePlaylist {
        seq: u64,
        id: PlaylistId,
        name: String,
    },
    DeletePlaylist {
        seq: u64,
        id: PlaylistId,
    },
    AppendPlaylistEntries {
        seq: u64,
        id: PlaylistId,
        entries: Vec<NewPlaylistEntry>,
        toast: Option<String>,
    },
    RemovePlaylistEntry {
        seq: u64,
        id: PlaylistId,
        position: usize,
    },
    MovePlaylistEntry {
        seq: u64,
        id: PlaylistId,
        from: usize,
        to: usize,
    },
    ReloadPlaylists,
    ReloadLibrary,
    /// Opens the system file picker for a song's new cover.
    PickCover(TrackId),
    SetCover {
        track: TrackId,
        source: SharedCover,
        fit: CoverFit,
    },
    RemoveCover(TrackId),
    RestoreCover {
        id: PreviousCoverId,
        overwrite: bool,
    },
    DeletePreviousCover(PreviousCoverId),
    DeleteAllPreviousCovers,
    RenameSong {
        track: TrackId,
        name: String,
    },
    UndoRename(SongRename),
    SaveSetting(SettingChange),
    SaveSongVolume {
        path: PathBuf,
        volume: Option<u8>,
    },
}

/// The open cover dialog.
pub enum CoverDialog {
    Set(SetCover),
    Remove {
        track: TrackId,
        /// The cover shown once the embedded one is gone.
        after: Option<CoverId>,
    },
    Restore {
        track: TrackId,
        id: PreviousCoverId,
        /// What the song shows now and what comes back, read from the file and the saved record.
        covers: CoverRestoration,
    },
}

impl CoverDialog {
    pub fn track_id(&self) -> TrackId {
        match self {
            Self::Set(set) => set.track,
            Self::Remove { track, .. } | Self::Restore { track, .. } => *track,
        }
    }
}

/// A picked image waiting for "Save cover".
pub struct SetCover {
    pub track: TrackId,
    pub source: SharedCover,
    /// Preview of the whole image.
    pub pixels: Pixels,
    pub width: u32,
    pub height: u32,
    /// Where the square crop sits along the longer side, `0.0..=1.0`.
    pub position: f32,
    /// Show the whole image instead of cropping it.
    pub whole: bool,
}

impl SetCover {
    pub fn is_square(&self) -> bool {
        self.width == self.height
    }

    fn fit(&self) -> CoverFit {
        if self.whole {
            CoverFit::Whole
        } else {
            CoverFit::Crop {
                position: self.position,
            }
        }
    }
}

/// The open "Rename song" dialog. What is typed is in [`State::song_name_edit`].
pub struct RenameDialog {
    pub track: TrackId,
    /// Waiting for the library to rename the song.
    pub saving: bool,
    /// The last name that couldn't be used, and why.
    pub failed: Option<(String, String)>,
}

/// A right-click menu outside the lists of songs, and the song it was opened for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongMenu {
    pub place: SongMenuPlace,
    pub press: PointerPress,
    pub track: TrackId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongMenuPlace {
    /// The title in the now-playing sheet.
    NowPlaying,
    /// The queue row with this ID in [`State::queue_uids`].
    Queue(u64),
}

/// What an image dragged from another app is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropTarget {
    Track(TrackId),
    NowPlaying,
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
    /// Adds an "Undo" button for this change.
    pub undo: Option<Undo>,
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
    // Library data (wrenn-core domain types + precomputed UI lookup tables)
    pub tracks: Vec<Track>,
    pub track_keys: Vec<String>,
    pub track_durations: Vec<String>,
    pub track_index: HashMap<TrackId, usize>,
    pub track_album: HashMap<TrackId, AlbumId>,
    pub albums: Vec<Album>,
    pub album_index: HashMap<AlbumId, usize>,
    pub album_tracks: HashMap<AlbumId, Vec<usize>>,
    pub artists: Vec<Artist>,
    pub artist_keys: Vec<String>,
    pub artist_search_keys: Vec<String>,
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
    pub visible_playlists: Vec<usize>,
    pub visible_playlist_entries: Vec<usize>,
    /// Monotonic versions bumped whenever the corresponding visible list or order changes, so
    /// Rune's `virtual_rows_version` skips scanning all row keys on unrelated commits.
    pub tracks_version: u64,
    pub artists_version: u64,
    pub playlists_version: u64,

    // Play queue & now-playing state
    pub queue: Queue,
    /// Stable unique numeric IDs parallel to `queue.items()` so `SortableList` never sees
    /// duplicate keys while replacing a 50k-track queue allocates zero per-item Strings.
    pub queue_uids: Vec<u64>,
    pub queue_version: u64,
    next_queue_uid: u64,
    pub qsort: SortableState,
    pub current_track: Option<TrackId>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    /// `true` when the player backend currently holds a loaded track for `current_track`.
    /// Cleared on natural `Ended`, `Stop`, or track `Error`, so `play()` issues a fresh `Load`.
    pub loaded_in_player: bool,
    /// Monotonic generation counter bumped on every `Load` and `Stop` to discard stale events
    /// emitted by superseded loads in the player backend.
    pub playback_gen: u64,
    /// What the slider shows: the current song's volume, or that of all songs.
    pub volume: u8,
    pub muted: bool,
    pub volumes: Volumes,
    /// Whether the slider is being dragged. A drag ends when the song does, so what is left of it
    /// doesn't change the next song.
    volume_drag: bool,
    /// The level the player was last given for the next song.
    next_level: Option<u8>,
    pub seek_preview: Option<f32>,

    // Outboxes for audio playback and host intents
    pub pending: Vec<PlayerCommand>,
    pub intents: Vec<AppIntent>,

    // Backend workers, player, and system media controls handles
    pub backend_config: Option<BackendConfig>,
    pub backend: Option<BackendHandles>,
    pending_control_socket: Option<BoundControlSocket>,
    control_server: Option<ControlServer>,
    control_bg_rx: Option<Receiver<BgEvent>>,
    pending_reload_replies: Vec<(u64, Sender<ControlReply>)>,
    pub player: Option<Box<dyn Player>>,
    pub player_failed: bool,
    pub media_controls: Option<Box<dyn MediaControlsSink>>,
    last_media_metadata: Option<MediaMetadata>,
    last_media_status: Option<MediaStatusKind>,
    last_media_volume: Option<f64>,
    media_position_dirty: bool,
    media_volume_dirty: bool,
    pending_restore_seek: Option<(PathBuf, u64)>,
    /// The last song file that was renamed. The player may still report it under its old path.
    last_rename: Option<SongRename>,
    consecutive_errors: usize,
    persist_dirty: bool,
    persist_due_at: Option<f64>,
    window: WindowMemory,
    /// Monotonic counter bumped whenever a playlist-mutating command is queued for `wrenn-library`,
    /// so stale `ScanFinished`, `FoldersUpdated`, or earlier `PlaylistsUpdated` snapshots never
    /// revert in-flight optimistic playlist edits.
    playlist_seq: u64,
    /// Positional paths / `file://` URLs passed on launch, dispatched once `LibraryLoaded` arrives.
    pending_launch_paths: Vec<PathBuf>,
    /// Launch audio file paths waiting to be queued & played once indexed.
    pending_launch_audio: Vec<PathBuf>,
    /// Parent folders added on launch for unindexed audio files; we wait until they are scanned
    /// before giving up on resolving `pending_launch_audio`.
    pending_launch_wait_folders: Vec<PathBuf>,
    last_window_title: String,

    // Settings page and the covers it lists
    pub settings: Settings,
    /// Changes made before the library has loaded, kept when it brings the stored settings.
    early_settings: Vec<SettingChange>,
    pub settings_page: Option<SettingsPage>,
    /// Whether the number field for the days is shown.
    pub custom_days: bool,
    pub days_edit: TextEdit,
    /// Where the library database is, for the About page.
    pub data_dir: Option<PathBuf>,
    /// The cover each song had before its last cover change, latest first.
    pub previous_covers: Vec<PreviousCover>,
    /// The indices of [`Self::previous_covers`] that hold a saved picture, and their row keys.
    pub saved_covers: Vec<usize>,
    pub saved_cover_keys: Vec<String>,
    pub saved_covers_bytes: u64,
    pub saved_covers_version: u64,
    pub delete_covers_confirm: bool,
    /// The layout of the last frame. In the small one, Settings has one more level.
    pub layout: Cell<LayoutMode>,
    last_theme: Theme,

    // The adaptive colors, and the parts of the window that move
    pub art: SongArt,
    pub tint: Tint,
    pub motion: Motion,
    pub focus: Focus,
    /// Whether the window was full screen in the last frame.
    pub full_screen: Cell<bool>,
    /// Whether the last frame was drawn with reduced motion.
    pub reduced_motion: Cell<bool>,

    // Chrome, overlays & theme state
    /// Fixed appearance for scenes; `None` follows the Theme setting.
    pub dark_override: Option<bool>,
    /// Whether the pointer is on the folded corner that toggles the rail.
    pub corner_hovered: bool,
    /// Active bottom-sheet mode in small windows (< 680 px): `true` shows the `Up next` queue tab,
    /// `false` shows the current library `view`. Preserves `view` when resizing back to wider modes.
    pub small_show_queue: bool,
    pub menu: Option<PointerPress>,
    pub menu_track: Option<TrackId>,
    pub menu_playlist_sub: bool,
    pub menu_playlist_entry: Option<(PlaylistId, usize)>,
    /// The now-playing cover's context menu, and the song it was opened for.
    pub cover_menu: Option<(PointerPress, TrackId)>,
    pub song_menu: Option<SongMenu>,
    pub rename_dialog: Option<RenameDialog>,
    pub song_name_edit: TextEdit,
    pub cover_dialog: Option<CoverDialog>,
    /// Bumped per image or removal preview requested, so only the latest one opens a dialog.
    cover_request: u64,
    pub drop_target: Option<DropTarget>,
    pub creating_playlist: bool,
    pub new_playlist_edit: TextEdit,
    pub new_playlist_seed_tracks: Vec<TrackId>,
    pub renaming_playlist: Option<PlaylistId>,
    pub rename_edit: TextEdit,
    pub delete_confirm: Option<(PlaylistId, String)>,
    pub plsort: SortableState,
    pub playlist_entry_uids: HashMap<PlaylistId, Vec<String>>,
    next_pl_uid: u64,
    next_local_playlist_id: i64,
    pub toast: Option<ToastNotice>,

    // Cover image decoding cache (lazy, bounded LRU, display-size scaled & GPU-only)
    pub ui_scale: Cell<f32>,
    pub cache: Option<ImageCache>,
    covers: RefCell<HashMap<(CoverId, u16), (Image, u64)>>,
    cover_tick: Cell<u64>,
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
            track_durations: Vec::new(),
            track_index: HashMap::new(),
            track_album: HashMap::new(),
            albums: Vec::new(),
            album_index: HashMap::new(),
            album_tracks: HashMap::new(),
            artists: Vec::new(),
            artist_keys: Vec::new(),
            artist_search_keys: Vec::new(),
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
            visible_playlists: Vec::new(),
            visible_playlist_entries: Vec::new(),
            tracks_version: 1,
            artists_version: 1,
            playlists_version: 1,
            queue: Queue::with_seed(0x0057_5245_4E4E),
            queue_uids: Vec::new(),
            queue_version: 1,
            next_queue_uid: 1,
            qsort: SortableState::default(),
            current_track: None,
            position_ms: 0,
            duration_ms: 0,
            playing: false,
            loaded_in_player: false,
            playback_gen: 0,
            volume: DEFAULT_VOLUME,
            volumes: Volumes::default(),
            volume_drag: false,
            next_level: None,
            muted: false,
            seek_preview: None,
            pending: Vec::new(),
            intents: Vec::new(),
            backend_config: None,
            backend: None,
            pending_control_socket: None,
            control_server: None,
            control_bg_rx: None,
            pending_reload_replies: Vec::new(),
            player: None,
            player_failed: false,
            media_controls: None,
            last_media_metadata: None,
            last_media_status: None,
            last_media_volume: None,
            media_position_dirty: false,
            media_volume_dirty: false,
            pending_restore_seek: None,
            last_rename: None,
            consecutive_errors: 0,
            persist_dirty: false,
            persist_due_at: None,
            window: WindowMemory::default(),
            playlist_seq: 0,
            pending_launch_paths: Vec::new(),
            pending_launch_audio: Vec::new(),
            pending_launch_wait_folders: Vec::new(),
            last_window_title: "Wrenn".to_owned(),
            settings: Settings::default(),
            early_settings: Vec::new(),
            settings_page: None,
            custom_days: false,
            days_edit: TextEdit::new(""),
            data_dir: None,
            previous_covers: Vec::new(),
            saved_covers: Vec::new(),
            saved_cover_keys: Vec::new(),
            saved_covers_bytes: 0,
            saved_covers_version: 1,
            delete_covers_confirm: false,
            layout: Cell::new(LayoutMode::Desktop),
            last_theme: Theme::System,
            art: SongArt::default(),
            tint: Tint::default(),
            motion: Motion::default(),
            focus: Focus::default(),
            full_screen: Cell::new(false),
            reduced_motion: Cell::new(false),
            dark_override: None,
            corner_hovered: false,
            small_show_queue: true,
            menu: None,
            menu_track: None,
            menu_playlist_sub: false,
            menu_playlist_entry: None,
            cover_menu: None,
            song_menu: None,
            rename_dialog: None,
            song_name_edit: TextEdit::new(""),
            cover_dialog: None,
            cover_request: 0,
            drop_target: None,
            creating_playlist: false,
            new_playlist_edit: TextEdit::new(""),
            new_playlist_seed_tracks: Vec::new(),
            renaming_playlist: None,
            rename_edit: TextEdit::new(""),
            delete_confirm: None,
            plsort: SortableState::default(),
            playlist_entry_uids: HashMap::new(),
            next_pl_uid: 1,
            next_local_playlist_id: 1,
            toast: None,
            ui_scale: Cell::new(1.0),
            cache: None,
            covers: RefCell::new(HashMap::new()),
            cover_tick: Cell::new(0),
        }
    }

    /// Lightweight initial state for a real app launch. The only disk access is one small read for
    /// the theme, because the first frame needs it. `AppSpec::setup` spawns the background workers
    /// that do the rest.
    pub fn for_backend(config: BackendConfig) -> Self {
        let mut s = Self::base();
        s.loading = true;
        s.covers_dir = Some(config.paths.covers_dir.clone());
        s.data_dir = config.paths.db_path.parent().map(Path::to_path_buf);
        s.apply_settings(Settings::peek(&config.paths.db_path));
        s.backend_config = Some(config);
        s
    }

    /// Tells the state how the window opens, so only a change from it is saved.
    pub fn with_window(mut self, window: WindowState) -> Self {
        self.window = WindowMemory::new(window);
        self
    }

    /// Queues positional file/folder paths (e.g. from CLI arguments or `.desktop` `%U`) to be
    /// opened once the library finishes loading.
    pub fn with_launch_paths(mut self, paths: Vec<PathBuf>) -> Self {
        self.pending_launch_paths = paths;
        self
    }

    /// Attaches a pre-bound control socket to be served by `wrenn-control` once `AppSpec::setup`
    /// runs.
    #[cfg(test)]
    pub fn with_control_socket(mut self, bound: BoundControlSocket) -> Self {
        self.pending_control_socket = Some(bound);
        self
    }

    /// Attaches an optional pre-bound control socket to be served by `wrenn-control`.
    pub fn with_optional_control_socket(mut self, bound: Option<BoundControlSocket>) -> Self {
        self.pending_control_socket = bound;
        self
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

    /// Starts the background library/scanner and control socket threads if configured.
    /// Called once from `AppSpec::setup` with Rune's event-loop `Waker`.
    pub fn start_backend(&mut self, waker: Waker) {
        if let Some(config) = self.backend_config.take() {
            self.covers_dir = Some(config.paths.covers_dir.clone());
            self.backend = Some(spawn_backend(config, waker.clone()));
        }
        if let Some(bound) = self.pending_control_socket.take() {
            let bg_tx = if let Some(backend) = &self.backend {
                backend.bg_tx()
            } else {
                let (tx, rx) = mpsc::channel();
                self.control_bg_rx = Some(rx);
                tx
            };
            match ControlServer::start(bound, bg_tx, waker) {
                Ok(server) => self.control_server = Some(server),
                Err(err) => eprintln!("wrenn: failed to start control socket server: {err}"),
            }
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
        let prepared = PreparedLibrary::build(tracks, albums, artists, playlists, playlist_entries);
        self.apply_prepared_library(prepared);
    }

    /// Installs a pre-indexed [`PreparedLibrary`] built off the UI thread in O(1) time.
    pub fn apply_prepared_library(&mut self, prepared: PreparedLibrary) {
        self.apply_prepared_library_inner(prepared, false);
    }

    fn apply_prepared_library_inner(
        &mut self,
        prepared: PreparedLibrary,
        preserve_playlists: bool,
    ) {
        self.tracks = prepared.tracks;
        self.track_keys = prepared.track_keys;
        self.track_durations = prepared.track_durations;
        self.track_index = prepared.track_index;
        self.track_album = prepared.track_album;
        self.albums = prepared.albums;
        self.album_index = prepared.album_index;
        self.album_tracks = prepared.album_tracks;
        self.artists = prepared.artists;
        self.artist_keys = prepared.artist_keys;
        self.artist_search_keys = prepared.artist_search_keys;
        self.artist_tracks = prepared.artist_tracks;
        if !preserve_playlists {
            let entry_uids =
                self.reconcile_playlist_uids(&prepared.playlists, &prepared.playlist_entries);
            self.playlists = prepared.playlists;
            self.playlist_entries = prepared.playlist_entries;
            self.playlist_entry_uids = entry_uids;
        }
        self.search_index = prepared.search_index;
        self.recompute();
    }

    fn reconcile_playlist_uids(
        &mut self,
        playlists: &[Playlist],
        playlist_entries: &HashMap<PlaylistId, Vec<PlaylistEntry>>,
    ) -> HashMap<PlaylistId, Vec<String>> {
        let max_pl_id = playlists.iter().map(|p| p.id.0).max().unwrap_or(0);
        if max_pl_id >= self.next_local_playlist_id {
            self.next_local_playlist_id = max_pl_id + 1;
        }
        let mut entry_uids = HashMap::with_capacity(playlist_entries.len());
        for (&pid, entries) in playlist_entries {
            let unchanged = self.playlist_entries.get(&pid).is_some_and(|old| {
                old.len() == entries.len()
                    && old
                        .iter()
                        .zip(entries.iter())
                        .all(|(a, b)| a.track_id == b.track_id && a.path == b.path)
            });
            if unchanged
                && let Some(existing) = self.playlist_entry_uids.get(&pid)
                && existing.len() == entries.len()
            {
                entry_uids.insert(pid, existing.clone());
            } else {
                let uids = (0..entries.len())
                    .map(|_| self.alloc_playlist_uid())
                    .collect();
                entry_uids.insert(pid, uids);
            }
        }
        entry_uids
    }

    /// Updates only playlist state from a lightweight background [`PlaylistsSnapshot`] without
    /// touching tracks, albums, artists, or the search index.
    pub fn refresh_playlists(&mut self, pl: PlaylistsSnapshot) {
        let entry_uids = self.reconcile_playlist_uids(&pl.playlists, &pl.playlist_entries);
        self.playlists = pl.playlists;
        self.playlist_entries = pl.playlist_entries;
        self.playlist_entry_uids = entry_uids;

        if let View::Playlist(pid) = self.view
            && self.playlist(pid).is_none()
        {
            self.view = View::Playlists;
        }

        let raw_q = self.search.text.trim();
        let folded_q = fold_for_search(raw_q);
        let tokens: Vec<&str> = folded_q.split_whitespace().collect();
        self.recompute_playlists(&tokens);
        self.recompute_playlist_entries(&tokens);
    }

    /// Applies the initial library snapshot loaded from SQLite and restores persisted playback
    /// state paused at the saved position (unless audio files were passed on launch).
    pub fn apply_library_loaded(
        &mut self,
        snapshot: LibrarySnapshot,
        persisted: PersistedPlayback,
        settings: Settings,
        song_volumes: HashMap<PathBuf, u8>,
    ) {
        self.loading = false;
        self.volumes.load(song_volumes);
        self.music_folders = snapshot.folders;
        self.set_previous_covers(snapshot.previous_covers);
        self.apply_settings(settings);
        self.apply_prepared_library(snapshot.prepared);

        let launch = std::mem::take(&mut self.pending_launch_paths);
        if launch.is_empty() {
            self.restore_playback(persisted);
            return;
        }

        let mut playlist_files = Vec::new();
        let mut audio_files = Vec::new();
        let mut folder_paths = Vec::new();
        for path in launch {
            if is_supported_playlist_path(&path) {
                playlist_files.push(path);
            } else if is_supported_audio_path(&path) {
                audio_files.push(path);
            } else if path.is_dir() {
                folder_paths.push(path);
            }
        }

        if audio_files.is_empty() {
            self.restore_playback(persisted);
        } else {
            self.restore_playback_inner(persisted, false);
        }

        for pl_path in playlist_files {
            self.request_import_playlist(pl_path);
        }
        if !folder_paths.is_empty() {
            self.add_music_folders(folder_paths);
        }

        if !audio_files.is_empty() {
            self.pending_launch_audio = audio_files;
            self.try_resolve_launch_audio(true);
        }
    }

    /// Opens local filesystem paths (audio files, playlists, or folders) using the same rules as
    /// launching Wrenn with positional arguments.
    pub fn open_paths(&mut self, paths: Vec<PathBuf>) -> OpenJson {
        let mut playlist_files = Vec::new();
        let mut audio_files = Vec::new();
        let mut folder_paths = Vec::new();
        for path in paths {
            if is_supported_playlist_path(&path) {
                playlist_files.push(path);
            } else if is_supported_audio_path(&path) {
                audio_files.push(path);
            } else if path.is_dir() {
                folder_paths.push(path);
            }
        }
        let summary = OpenJson {
            opened: audio_files.len() + playlist_files.len() + folder_paths.len(),
            audio: audio_files.len(),
            playlists: playlist_files.len(),
            folders: folder_paths.len(),
        };

        if self.loading {
            self.pending_launch_paths.extend(playlist_files);
            self.pending_launch_paths.extend(folder_paths);
            self.pending_launch_paths.extend(audio_files);
            return summary;
        }

        for pl_path in playlist_files {
            self.request_import_playlist(pl_path);
        }
        if !folder_paths.is_empty() {
            self.add_music_folders(folder_paths);
        }
        if !audio_files.is_empty() {
            self.pending_launch_audio = audio_files;
            self.try_resolve_launch_audio_with_rescan(false);
        }
        summary
    }

    fn resolve_track_id_for_path(&self, path: &Path) -> Option<TrackId> {
        if let Some(tr) = self.tracks.iter().find(|t| t.path == path) {
            return Some(tr.id);
        }
        let canon = std::fs::canonicalize(path).ok()?;
        self.tracks
            .iter()
            .find(|t| std::fs::canonicalize(&t.path).ok().as_deref() == Some(canon.as_path()))
            .map(|t| t.id)
    }

    fn try_resolve_launch_audio(&mut self, on_initial_load: bool) {
        self.try_resolve_launch_audio_inner(on_initial_load, false);
    }

    fn try_resolve_launch_audio_with_rescan(&mut self, on_initial_load: bool) {
        self.try_resolve_launch_audio_inner(on_initial_load, true);
    }

    fn try_resolve_launch_audio_inner(&mut self, on_initial_load: bool, request_rescan: bool) {
        if self.pending_launch_audio.is_empty() {
            return;
        }
        let mut resolved = Vec::with_capacity(self.pending_launch_audio.len());
        let mut unresolved = Vec::new();
        for path in &self.pending_launch_audio {
            if let Some(tid) = self.resolve_track_id_for_path(path) {
                resolved.push(tid);
            } else {
                unresolved.push(path.clone());
            }
        }

        if unresolved.is_empty() {
            self.pending_launch_audio.clear();
            self.pending_launch_wait_folders.clear();
            if !resolved.is_empty() {
                self.replace_queue(resolved, 0);
            }
            return;
        }

        if on_initial_load || request_rescan {
            let mut missing_folders = Vec::new();
            for path in &unresolved {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
                    && !self.music_folders.iter().any(|f| path.starts_with(f))
                    && !missing_folders.iter().any(|f| f == parent)
                {
                    missing_folders.push(parent.to_path_buf());
                }
            }
            if !missing_folders.is_empty() {
                self.pending_launch_wait_folders = missing_folders.clone();
                self.add_music_folders(missing_folders);
                return;
            }
            if on_initial_load && !self.music_folders.is_empty() {
                // If all unresolved files are already under configured folders, the startup scan is
                // already running on `wrenn-library` and will emit `ScanFinished` shortly.
                return;
            }
            if request_rescan && !self.music_folders.is_empty() {
                self.intents.push(AppIntent::RescanRequested);
                return;
            }
        } else if !self.pending_launch_wait_folders.is_empty()
            && !self
                .pending_launch_wait_folders
                .iter()
                .all(|f| self.music_folders.contains(f))
        {
            // A pre-existing startup scan finished before `AddFolders` ran; wait for the scan
            // triggered by `AddFolders`.
            return;
        }

        // Scan finished: play whatever could be indexed, or show a clear error toast.
        let first_missing = unresolved.first().cloned();
        self.pending_launch_audio.clear();
        self.pending_launch_wait_folders.clear();
        if !resolved.is_empty() {
            self.replace_queue(resolved, 0);
        } else if let Some(path) = first_missing {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("audio file");
            self.show_toast(format!("Couldn't open {name}"), true);
        }
    }

    /// Refreshes library data after a background scan or folder change while preserving selection,
    /// queue, and now-playing state by [`TrackId`].
    pub fn refresh_library(&mut self, snapshot: LibrarySnapshot) {
        self.refresh_library_inner(snapshot, false);
    }

    fn refresh_library_inner(&mut self, snapshot: LibrarySnapshot, preserve_playlists: bool) {
        self.loading = false;
        self.music_folders = snapshot.folders;
        self.set_previous_covers(snapshot.previous_covers);

        let selected_keys: Vec<String> = self.table.selected().map(str::to_owned).collect();

        self.apply_prepared_library_inner(snapshot.prepared, preserve_playlists);

        // Fall back gracefully if a drilled-in artist/playlist disappeared.
        match &self.view {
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

        // A menu or dialog for a song that is gone has nothing left to act on.
        if let Some(open) = &self.cover_dialog
            && !self.track_index.contains_key(&open.track_id())
        {
            self.cover_dialog = None;
        }
        if let Some((_, id)) = self.cover_menu
            && !self.track_index.contains_key(&id)
        {
            self.cover_menu = None;
        }
        if let Some(menu) = self.song_menu
            && !self.track_index.contains_key(&menu.track)
        {
            self.song_menu = None;
        }
        if let Some(dialog) = &self.rename_dialog
            && !self.track_index.contains_key(&dialog.track)
        {
            self.rename_dialog = None;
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
            self.queue_version = self.queue_version.wrapping_add(1);
            self.mark_persist_dirty();
        }
    }

    /// Captures the current playback state for persistence in SQLite.
    pub fn persisted_playback(&self) -> PersistedPlayback {
        PersistedPlayback {
            queue: self.queue.items().to_vec(),
            current_index: self.queue.current_index(),
            position_ms: self.position_ms,
            volume: self.volumes.base(),
            muted: self.muted,
            shuffle: self.queue.is_shuffled(),
            repeat: self.queue.repeat(),
        }
    }

    /// Restores persisted queue, position, volume, mute, shuffle, and repeat settings, loading
    /// the saved track paused at its saved position. Does not initialize `libmpv` until a track is
    /// actually loaded or playback starts.
    pub fn restore_playback(&mut self, pb: PersistedPlayback) {
        self.restore_playback_inner(pb, true);
    }

    fn restore_playback_inner(&mut self, pb: PersistedPlayback, load_queue: bool) {
        self.consecutive_errors = 0;
        self.volumes.restore_base(pb.volume.min(100));
        self.volume = self.volumes.base();
        self.muted = pb.muted;
        if self.player.is_some() {
            self.pending
                .push(PlayerCommand::SetVolume(self.output_volume()));
            self.pending.push(PlayerCommand::SetMuted(self.muted));
        }

        self.queue.set_repeat(pb.repeat);
        self.queue.set_shuffle(pb.shuffle);

        if !load_queue {
            return;
        }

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
            self.queue_version = self.queue_version.wrapping_add(1);
            self.current_track = None;
            self.position_ms = 0;
            self.duration_ms = 0;
            self.playing = false;
            self.loaded_in_player = false;
            return;
        }

        let len = surviving.len();
        self.queue.replace(surviving, mapped_current);
        self.queue_uids = (0..len).map(|_| self.alloc_queue_uid()).collect();
        self.queue_version = self.queue_version.wrapping_add(1);

        self.current_track = self.queue.current();
        self.enter_song();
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
            self.playback_gen = self.playback_gen.wrapping_add(1);
            let generation = self.playback_gen;
            self.loaded_in_player = true;
            let level = self.level_of(&path);
            self.pending.push(PlayerCommand::Load {
                path,
                start_paused: true,
                generation,
                level,
            });
            self.push_set_next();
        } else {
            self.loaded_in_player = false;
        }
    }

    /// Whether to draw in dark colors, given what the desktop uses.
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.dark_override.unwrap_or(match self.settings.theme {
            Theme::System => system_dark,
            Theme::Light => false,
            Theme::Dark => true,
        })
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

    /// The song whose cover stands for an artist: their first one with a cover, or else their first.
    pub fn cover_song_of_artist(&self, name: &str) -> Option<&Track> {
        let songs = self.artist_tracks.get(name)?;
        let with_cover = songs.iter().find(|&&i| self.tracks[i].cover.is_some());
        with_cover.or(songs.first()).map(|&i| &self.tracks[i])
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
            undo: None,
            expires_at: None,
        });
    }

    /// Undoes the change the visible toast is about.
    pub fn undo_from_toast(&mut self) {
        match self.toast.take().and_then(|toast| toast.undo) {
            Some(Undo::Cover(id)) => self.queue_cover_change(AppIntent::RestoreCover {
                id,
                overwrite: false,
            }),
            Some(Undo::Rename(rename)) => self.queue_rename(AppIntent::UndoRename(rename)),
            None => {}
        }
    }

    /// Whether the player and the queue are open, or tucked away at the right edge. A small window has
    /// no edge to tuck them away to.
    pub fn player_open(&self) -> bool {
        match self.layout.get() {
            LayoutMode::Desktop => self.settings.player_open.wide,
            LayoutMode::Narrow => self.settings.player_open.narrow,
            LayoutMode::Small => true,
        }
    }

    /// Opens the player and the queue, or tucks them away.
    pub fn toggle_player(&mut self) {
        let open = !self.player_open();
        self.change_setting(match self.layout.get() {
            LayoutMode::Desktop => SettingChange::WidePlayer(open),
            LayoutMode::Narrow => SettingChange::NarrowPlayer(open),
            LayoutMode::Small => return,
        });
        self.corner_hovered = false;
        self.motion.drop_corner();
    }

    /// Closes the track context menu and resets submenu/entry state.
    pub fn close_menu(&mut self) {
        self.menu = None;
        self.menu_track = None;
        self.menu_playlist_sub = false;
        self.menu_playlist_entry = None;
        self.cover_menu = None;
        self.song_menu = None;
    }

    // ---- Covers ----------------------------------------------------------------------------

    /// Asks for an image file to use as the cover of `track`.
    pub fn request_set_cover(&mut self, track: TrackId) {
        self.intents.push(AppIntent::PickCover(track));
    }

    /// Reads the picked or dropped image at `path`, then opens the "Set cover" dialog.
    pub fn load_cover_image(&mut self, track: TrackId, path: PathBuf) {
        self.cover_request += 1;
        match &self.backend {
            Some(backend) => backend.load_cover(self.cover_request, track, path),
            None => self.open_set_cover(track, LoadedCover::open(&path)),
        }
    }

    pub fn open_set_cover(&mut self, track: TrackId, loaded: Result<LoadedCover, String>) {
        match loaded {
            Ok(cover) if self.track_index.contains_key(&track) => {
                self.close_menu();
                let (width, height) = cover.source.0.dimensions();
                let (w, h, rgba) = cover.preview;
                self.cover_dialog = Some(CoverDialog::Set(SetCover {
                    track,
                    source: cover.source,
                    pixels: Pixels::from_rgba(w, h, rgba),
                    width,
                    height,
                    position: 0.5,
                    whole: false,
                }));
            }
            Ok(_) => {}
            Err(reason) => self.show_toast(format!("Couldn't use that image: {reason}"), true),
        }
    }

    /// Finds out what removing the cover of `track` would leave, then asks for confirmation.
    pub fn request_remove_cover(&mut self, track: TrackId) {
        let Some(path) = self.track(track).map(|tr| tr.path.clone()) else {
            return;
        };
        let Some(covers_dir) = self.covers_dir.clone() else {
            return;
        };
        self.cover_request += 1;
        match &self.backend {
            Some(backend) => {
                backend.preview_cover_removal(self.cover_request, track, path, covers_dir);
            }
            None => {
                let result =
                    preview_cover_removal(&path, &covers_dir).map_err(|err| err.to_string());
                self.open_remove_cover(track, result);
            }
        }
    }

    fn open_remove_cover(&mut self, track: TrackId, removal: Result<CoverRemoval, String>) {
        match removal {
            Ok(removal) if removal.embedded => {
                if self.track_index.contains_key(&track) {
                    self.close_menu();
                    self.cover_dialog = Some(CoverDialog::Remove {
                        track,
                        after: removal.after,
                    });
                }
            }
            Ok(_) => self.show_toast(
                "This cover is an image in the song's folder. There's nothing in the song to remove.",
                false,
            ),
            Err(reason) => self.show_toast(format!("Couldn't read the song: {reason}"), true),
        }
    }

    /// The saved previous cover of a song, if it has one.
    pub fn previous_cover_of(&self, track: TrackId) -> Option<&PreviousCover> {
        self.previous_covers.iter().find(|p| p.track == Some(track))
    }

    /// Compares the song's cover with its previous one, then asks for confirmation.
    pub fn request_restore_cover(&mut self, id: PreviousCoverId) {
        let Some(previous) = self.previous_covers.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let Some(covers_dir) = self.covers_dir.clone() else {
            return;
        };
        self.cover_request += 1;
        match &self.backend {
            Some(backend) => {
                backend.preview_cover_restoration(self.cover_request, previous, covers_dir);
            }
            None => {
                let result = preview_cover_restoration(&previous, &covers_dir)
                    .map_err(|err| err.to_string());
                self.open_restore_cover(id, result);
            }
        }
    }

    fn open_restore_cover(
        &mut self,
        id: PreviousCoverId,
        covers: Result<CoverRestoration, String>,
    ) {
        // The song or the saved cover may have gone away while the file was read.
        let Some(track) = self
            .previous_covers
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.track)
        else {
            return;
        };
        match covers {
            Ok(covers) => {
                self.close_menu();
                self.cover_dialog = Some(CoverDialog::Restore { track, id, covers });
            }
            Err(reason) => self.show_toast(format!("Couldn't read the song: {reason}"), true),
        }
    }

    /// Switches a wide or tall image between cropping and showing all of it.
    pub fn set_cover_whole(&mut self, whole: bool) {
        if let Some(CoverDialog::Set(set)) = &mut self.cover_dialog {
            set.whole = whole;
        }
    }

    pub fn close_cover_dialog(&mut self) {
        self.cover_dialog = None;
    }

    /// Saves or removes the cover in the background and closes the dialog.
    pub fn confirm_cover_dialog(&mut self) {
        let intent = match self.cover_dialog.take() {
            Some(CoverDialog::Set(set)) => AppIntent::SetCover {
                track: set.track,
                fit: set.fit(),
                source: set.source,
            },
            Some(CoverDialog::Remove { track, .. }) => AppIntent::RemoveCover(track),
            Some(CoverDialog::Restore { id, covers, .. }) => AppIntent::RestoreCover {
                id,
                // The dialog showed the cover that is there now, whoever put it there.
                overwrite: covers.changed_elsewhere,
            },
            None => return,
        };
        self.queue_cover_change(intent);
    }

    fn queue_cover_change(&mut self, intent: AppIntent) {
        // Cover changes run on the library thread, which a scan keeps busy.
        if self.scan_progress.is_some() {
            self.show_toast("The cover will be updated after the scan", false);
        }
        self.intents.push(intent);
    }

    /// Replaces the list of previous covers and closes what no longer has one to act on.
    pub fn set_previous_covers(&mut self, covers: PreviousCovers) {
        self.previous_covers = covers.items;
        self.saved_covers_bytes = covers.total_bytes;
        self.index_saved_covers();
        let exists = |id: PreviousCoverId| self.previous_covers.iter().any(|p| p.id == id);
        if let Some(CoverDialog::Restore { id, .. }) = &self.cover_dialog
            && !exists(*id)
        {
            self.cover_dialog = None;
        }
        // The song got yet another cover, for example from the command line.
        if let Some(Undo::Cover(id)) = self.toast.as_ref().and_then(|t| t.undo.as_ref())
            && !exists(*id)
        {
            self.toast = None;
        }
    }

    fn index_saved_covers(&mut self) {
        // A song that had no cover of its own can be restored too, but nothing is saved for it.
        self.saved_covers = (0..self.previous_covers.len())
            .filter(|&i| self.previous_covers[i].stored_bytes > 0)
            .collect();
        self.saved_cover_keys = self
            .saved_covers
            .iter()
            .map(|&i| format!("saved-cover-{}", self.previous_covers[i].id.0))
            .collect();
        self.saved_covers_version += 1;
        self.delete_covers_confirm &= !self.saved_covers.is_empty();
    }

    /// Deletes one saved cover. The row goes at once, even if a scan keeps the library busy.
    pub fn delete_previous_cover(&mut self, id: PreviousCoverId) {
        self.previous_covers.retain(|p| p.id != id);
        self.index_saved_covers();
        self.intents.push(AppIntent::DeletePreviousCover(id));
    }

    pub fn delete_all_saved_covers(&mut self) {
        self.previous_covers.retain(|p| p.stored_bytes == 0);
        self.saved_covers_bytes = 0;
        self.index_saved_covers();
        self.intents.push(AppIntent::DeleteAllPreviousCovers);
    }

    /// "12 covers, 4.1 MB"
    pub fn saved_covers_label(&self) -> String {
        match self.saved_covers.len() {
            0 => "No saved covers".to_owned(),
            n => format!(
                "{} {}, {}",
                format_count(n),
                if n == 1 { "cover" } else { "covers" },
                format_size(self.saved_covers_bytes)
            ),
        }
    }

    // ---- Renaming songs --------------------------------------------------------------------

    /// Shows the song's file in the desktop's file manager.
    pub fn show_in_file_manager(&mut self, track: TrackId, tx: &mut Tx) {
        let Some(path) = self.track(track).map(|tr| tr.path.clone()) else {
            return;
        };
        if let Err(err) = tx.reveal_path(&path) {
            self.show_toast(format!("Couldn't open the file manager: {err}"), true);
        }
    }

    /// Opens the "Rename song" dialog with the current name selected, ready to be typed over.
    pub fn open_rename_song(&mut self, track: TrackId, tx: &mut Tx) {
        let Some(name) = self.track(track).map(|tr| tr.title.clone()) else {
            return;
        };
        let end = name.len();
        self.song_name_edit = TextEdit::new(name);
        self.song_name_edit.set_selection(0, end);
        self.rename_dialog = Some(RenameDialog {
            track,
            saving: false,
            failed: None,
        });
        tx.focus_when_shown("song-name-input", true);
    }

    pub fn close_rename_song(&mut self) {
        self.rename_dialog = None;
    }

    /// What the file will be called, or why the typed name can't be used.
    pub fn new_file_name(&self) -> Result<String, String> {
        let name = self.song_name_edit.text.trim();
        let Some(dialog) = &self.rename_dialog else {
            return Ok(String::new());
        };
        if let Some((failed, why)) = &dialog.failed
            && failed == name
        {
            return Err(why.clone());
        }
        let path = self.track(dialog.track).map(|tr| tr.path.as_path());
        let new = renamed_path(path.unwrap_or(Path::new("")), name).map_err(|e| e.to_string())?;
        Ok(new
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default())
    }

    /// Renames the song in the background. The dialog closes when that worked.
    pub fn confirm_rename_song(&mut self) {
        if self.new_file_name().is_err() {
            return;
        }
        let name = self.song_name_edit.text.trim().to_owned();
        let Some(dialog) = &mut self.rename_dialog else {
            return;
        };
        if dialog.saving {
            return;
        }
        let track = dialog.track;
        if self.scan_progress.is_some() {
            // It can take a while, so don't keep the user waiting.
            self.rename_dialog = None;
        } else {
            dialog.saving = true;
        }
        self.queue_rename(AppIntent::RenameSong { track, name });
    }

    fn queue_rename(&mut self, intent: AppIntent) {
        // Runs on the library thread, which a scan keeps busy.
        if self.scan_progress.is_some() {
            self.show_toast("The song will be renamed after the scan", false);
        }
        // So that a volume chosen just now is stored before it moves along.
        self.settle_volumes();
        self.intents.push(intent);
    }

    /// Follows a song to its new name everywhere its path is remembered.
    fn song_renamed(&mut self, rename: SongRename) {
        let (from, to) = (&rename.from, &rename.to);
        if let Some(&row) = self.track_index.get(&rename.track) {
            self.tracks[row].title = file_title(to);
            self.tracks[row].path.clone_from(to);
        }
        if self
            .rename_dialog
            .as_ref()
            .is_some_and(|d| d.track == rename.track)
        {
            self.rename_dialog = None;
        }

        let volume = self.volumes.renamed(from, to);
        // A volume saved while the library was busy may have gone to the old path.
        for (path, volume) in [(from, None), (to, volume)] {
            self.intents.push(AppIntent::SaveSongVolume {
                path: path.clone(),
                volume,
            });
        }

        if let Some((path, _)) = &mut self.pending_restore_seek
            && path == from
        {
            path.clone_from(to);
        }
        // Commands wait here until the player has started.
        for command in &mut self.pending {
            if let PlayerCommand::Load { path, .. }
            | PlayerCommand::SetLevel(path, _)
            | PlayerCommand::SetNext(Some((path, _))) = command
                && path == from
            {
                path.clone_from(to);
            }
        }
        if self.loaded_in_player {
            self.pending
                .push(PlayerCommand::Renamed(from.clone(), to.clone()));
            self.push_set_next();
        }
        self.last_rename = Some(rename);
    }

    fn song_not_renamed(&mut self, track: TrackId, failed: Option<(String, String)>) {
        let dialog = self
            .rename_dialog
            .as_mut()
            .filter(|d| d.track == track && d.saving);
        match (dialog, failed) {
            (Some(dialog), Some(failed)) => {
                dialog.saving = false;
                dialog.failed = Some(failed);
            }
            (Some(_), None) => self.rename_dialog = None,
            (None, Some((name, why))) => {
                self.show_toast(format!("Couldn't rename to {name}: {why}"), true);
            }
            (None, None) => {}
        }
    }

    // ---- Settings --------------------------------------------------------------------------

    fn apply_settings(&mut self, mut settings: Settings) {
        for change in self.early_settings.drain(..) {
            change.apply(&mut settings);
        }
        if settings == self.settings {
            // Usual when the library has loaded. The user may be typing in the field already.
            return;
        }
        self.settings = settings;
        self.custom_days = !PREVIOUS_COVER_DAY_PRESETS.contains(&settings.previous_cover_days);
        self.days_edit = TextEdit::new(settings.previous_cover_days.to_string());
    }

    /// Changes a setting of the big view, unless it is that already.
    pub fn change_big_view(&mut self, change: SettingChange) {
        let mut settings = self.settings;
        change.apply(&mut settings);
        if settings != self.settings {
            self.change_setting(change);
        }
    }

    pub(crate) fn change_setting(&mut self, change: SettingChange) {
        change.apply(&mut self.settings);
        if self.loading {
            self.early_settings.push(change);
        }
        self.intents.push(AppIntent::SaveSetting(change));
    }

    /// Opens Settings, or closes it when it's open.
    pub fn toggle_settings(&mut self) {
        if self.settings_page.is_some() {
            self.close_settings();
        } else {
            self.close_menu();
            self.folders_open = false;
            self.show_settings_page(SettingsPage::Index);
        }
    }

    pub fn show_settings_page(&mut self, page: SettingsPage) {
        self.commit_custom_days();
        self.delete_covers_confirm = false;
        self.settings_page = Some(page);
    }

    pub fn close_settings(&mut self) {
        if self.settings_page.is_some() {
            self.commit_custom_days();
            self.delete_covers_confirm = false;
            self.settings_page = None;
        }
    }

    /// Goes up one level, or closes Settings from its top level.
    pub fn settings_back(&mut self) {
        match self.settings_page {
            Some(SettingsPage::SavedCovers) => self.show_settings_page(SettingsPage::Covers),
            Some(page) if self.layout.get() == LayoutMode::Small && page != SettingsPage::Index => {
                self.show_settings_page(SettingsPage::Index);
            }
            _ => self.close_settings(),
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        if self.settings.theme != theme {
            self.change_setting(SettingChange::Theme(theme));
        }
    }

    /// Keeps previous covers for one of the preset times, or shows the field for another one.
    pub fn pick_previous_cover_days(&mut self, preset: Option<u32>) {
        self.custom_days = preset.is_none();
        if let Some(days) = preset {
            self.set_previous_cover_days(days);
        }
        self.days_edit = TextEdit::new(self.settings.previous_cover_days.to_string());
        // All selected, so typing replaces the number.
        self.days_edit.set_selection(0, self.days_edit.text.len());
    }

    fn set_previous_cover_days(&mut self, days: u32) {
        if self.settings.previous_cover_days != days {
            self.change_setting(SettingChange::PreviousCoverDays(days));
        }
    }

    /// Takes over the typed number of days, or puts the last valid one back. Runs when the user is
    /// done with the field, so typing "45" never means 4 days for a moment.
    pub fn commit_custom_days(&mut self) {
        if !self.custom_days {
            return;
        }
        if let Some(days) = parse_days(&self.days_edit.text) {
            self.set_previous_cover_days(days);
        }
        self.days_edit = TextEdit::new(self.settings.previous_cover_days.to_string());
    }

    /// Reloads the whole library after another process, such as the CLI, changed tracks.
    pub fn request_reload_library(&mut self) {
        self.intents.push(AppIntent::ReloadLibrary);
    }

    /// Switches to `view`, clears table selection and open overlays, and refreshes cached rows
    /// for the newly active view.
    pub fn set_view(&mut self, view: View) {
        self.close_settings();
        self.small_show_queue = false;
        if self.view != view {
            self.view = view;
            self.table.clear_selection();
            self.close_menu();
            self.creating_playlist = false;
            self.new_playlist_seed_tracks.clear();
            self.renaming_playlist = None;
            self.delete_confirm = None;
            self.recompute_active_view();
        }
    }

    /// Whether there are songs or playlists to show.
    pub fn has_library(&self) -> bool {
        !(self.tracks.is_empty() && self.playlists.is_empty())
    }

    /// Empties the search field and shows the whole list again.
    pub fn clear_search(&mut self) {
        self.search.clear();
        self.recompute();
    }

    /// Scrolls to the playing song: in the open list if it is there, or else in Songs.
    pub fn show_playing_song(&mut self, tx: &mut Tx) {
        let Some(id) = self.current_track else {
            return;
        };
        let row = match self.playing_row(id) {
            Some(row) => row,
            None => {
                self.search.clear();
                self.set_view(View::Songs);
                self.recompute();
                match self.playing_row(id) {
                    Some(row) => row,
                    None => return,
                }
            }
        };
        self.close_settings();
        self.small_show_queue = false;
        tx.scroll_center(row);
    }

    /// The key of the row with this song in the open list.
    fn playing_row(&self, id: TrackId) -> Option<String> {
        let View::Playlist(playlist) = self.view else {
            let song = *self.track_index.get(&id)?;
            let listed = self.visible_tracks.contains(&song);
            return listed.then(|| self.track_keys[song].clone());
        };
        let entries = self.playlist_entries.get(&playlist)?;
        let entry = *self
            .visible_playlist_entries
            .iter()
            .find(|&&entry| entries[entry].track_id == Some(id))?;
        if !self.search.text.trim().is_empty() {
            return Some(format!("ple{}-{entry}", playlist.0));
        }
        let uid = self.playlist_entry_uids.get(&playlist)?.get(entry)?;
        Some(format!("playlist-entries-item-{uid}"))
    }

    /// Switches to a top-level folder tab.
    pub fn set_tab(&mut self, tab: Tab) {
        let target = match tab {
            Tab::Songs => View::Songs,
            Tab::Artists => View::Artists,
            Tab::Playlists => View::Playlists,
        };
        self.set_view(target);
    }

    /// Sets the active table sort and re-sorts only the cached visible track rows.
    pub fn set_sort(&mut self, col: String, dir: SortDir) {
        self.sort = Some((col, dir));
        self.sort_visible_tracks();
    }

    /// Recomputes only the cached visible list needed by the currently active view.
    fn recompute_active_view(&mut self) {
        let raw_q = self.search.text.trim().to_owned();
        let folded_q = fold_for_search(&raw_q);
        let tokens: Vec<&str> = folded_q.split_whitespace().collect();
        match self.view {
            View::Songs | View::Artist(_) => {
                self.recompute_tracks(&raw_q, tokens.is_empty());
            }
            View::Artists => self.recompute_artists(&tokens),
            View::Playlists => self.recompute_playlists(&tokens),
            View::Playlist(_) => self.recompute_playlist_entries(&tokens),
        }
    }

    /// Recomputes all cached filtered and sorted row vectors. Call only when search or library
    /// data changes.
    pub fn recompute(&mut self) {
        let raw_q = self.search.text.trim().to_owned();
        let folded_q = fold_for_search(&raw_q);
        let tokens: Vec<&str> = folded_q.split_whitespace().collect();

        self.recompute_tracks(&raw_q, tokens.is_empty());
        self.recompute_artists(&tokens);
        self.recompute_playlists(&tokens);
        self.recompute_playlist_entries(&tokens);
    }

    fn recompute_tracks(&mut self, raw_q: &str, empty_query: bool) {
        let rows: Vec<usize> = match &self.view {
            View::Songs => self.search_index.filter(raw_q),
            View::Artist(name) => {
                let base = self.artist_tracks.get(name).cloned().unwrap_or_default();
                if empty_query {
                    base
                } else {
                    let hits: HashSet<usize> =
                        self.search_index.filter(raw_q).into_iter().collect();
                    base.into_iter().filter(|i| hits.contains(i)).collect()
                }
            }
            View::Artists | View::Playlists | View::Playlist(_) => Vec::new(),
        };
        self.visible_tracks = rows;
        self.tracks_version = self.tracks_version.wrapping_add(1);
        self.sort_visible_tracks();
    }

    fn sort_visible_tracks(&mut self) {
        let Some((col, dir)) = &self.sort else {
            return;
        };
        let sort_col = match col.as_str() {
            "num" => TrackSortColumn::Number,
            "title" => TrackSortColumn::Title,
            "artist" => TrackSortColumn::Artist,
            "time" => TrackSortColumn::Duration,
            _ => return,
        };
        let descending = matches!(dir, SortDir::Descending);
        sort_track_indices(&self.tracks, &mut self.visible_tracks, sort_col, descending);
        self.tracks_version = self.tracks_version.wrapping_add(1);
    }

    fn recompute_artists(&mut self, tokens: &[&str]) {
        self.visible_artists = if tokens.is_empty() {
            (0..self.artists.len()).collect()
        } else {
            self.artist_search_keys
                .iter()
                .enumerate()
                .filter(|(_, hay)| tokens.iter().all(|tok| hay.contains(tok)))
                .map(|(i, _)| i)
                .collect()
        };
        self.artists_version = self.artists_version.wrapping_add(1);
    }

    fn recompute_playlists(&mut self, tokens: &[&str]) {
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
        self.playlists_version = self.playlists_version.wrapping_add(1);
    }

    fn recompute_playlist_entries(&mut self, tokens: &[&str]) {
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
        self.playlists_version = self.playlists_version.wrapping_add(1);
    }

    // ---- Window ------------------------------------------------------------------------------

    /// Notes the window's new size or state. `poll_background` saves it once it stops changing.
    pub fn window_changed(&mut self, now: WindowGeometry, tx: &mut Tx) {
        self.window.observe(now);
        tx.request_poll();
    }

    fn save_window(&mut self) {
        if let Some(window) = self.window.settle()
            && let Some(backend) = &self.backend
        {
            let _ = backend.lib_tx.send(LibraryCommand::SaveWindow(window));
        }
    }

    // ---- Playback & Queue ------------------------------------------------------------------

    fn alloc_queue_uid(&mut self) -> u64 {
        let uid = self.next_queue_uid;
        self.next_queue_uid += 1;
        uid
    }

    fn alloc_playlist_uid(&mut self) -> String {
        let uid = self.next_pl_uid;
        self.next_pl_uid += 1;
        format!("p{uid}")
    }

    fn mark_persist_dirty(&mut self) {
        self.persist_dirty = true;
        self.persist_due_at = None;
    }

    fn push_set_next(&mut self) {
        if !self.loaded_in_player {
            return;
        }
        let next = self.next_with_level();
        self.next_level = next.as_ref().map(|(_, level)| *level);
        self.pending.push(PlayerCommand::SetNext(next));
    }

    fn next_with_level(&self) -> Option<(PathBuf, u8)> {
        let path = &self.track(self.queue.peek_next()?)?.path;
        Some((path.clone(), self.level_of(path)))
    }

    fn load_current(&mut self, start_paused: bool) {
        self.current_track = self.queue.current();
        self.enter_song();
        self.position_ms = 0;
        self.seek_preview = None;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        self.playback_gen = self.playback_gen.wrapping_add(1);
        let generation = self.playback_gen;
        if let Some(id) = self.current_track
            && let Some((dur, path)) = self.track(id).map(|tr| (tr.duration_ms, tr.path.clone()))
        {
            self.duration_ms = dur;
            self.playing = !start_paused;
            self.loaded_in_player = true;
            let level = self.level_of(&path);
            self.pending.push(PlayerCommand::Load {
                path,
                start_paused,
                generation,
                level,
            });
            self.push_set_next();
        } else {
            self.duration_ms = 0;
            self.playing = false;
            self.loaded_in_player = false;
            self.pending.push(PlayerCommand::Stop);
        }
        if self.queue.is_shuffled() {
            self.queue_version = self.queue_version.wrapping_add(1);
        }
        self.mark_persist_dirty();
    }

    /// Stops playback in the backend while keeping `current_track` visible at 0:00 (used on
    /// end-of-queue skip or unrecoverable track errors). Pressing Play afterwards reloads cleanly.
    fn stop_player_keep_track(&mut self) {
        self.playing = false;
        self.loaded_in_player = false;
        self.position_ms = 0;
        self.seek_preview = None;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        self.playback_gen = self.playback_gen.wrapping_add(1);
        self.pending.push(PlayerCommand::Stop);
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

    /// Plays all playable entries of playlist `pid` from the start, skipping missing entries.
    pub fn play_playlist(&mut self, pid: PlaylistId) {
        let list: Vec<TrackId> = self
            .playlist_entries
            .get(&pid)
            .map(|entries| entries.iter().filter_map(|e| e.track_id).collect())
            .unwrap_or_default();
        if !list.is_empty() {
            self.replace_queue(list, 0);
        }
    }

    // ---- Playlists CRUD, Import & Export ---------------------------------------------------

    /// Opens the inline new-playlist input bar in the Playlists tab.
    pub fn start_new_playlist(&mut self, tx: &mut Tx) {
        self.renaming_playlist = None;
        self.delete_confirm = None;
        self.new_playlist_seed_tracks.clear();
        self.new_playlist_edit = TextEdit::new("");
        self.creating_playlist = true;
        tx.focus_when_shown("new-playlist-input", true);
    }

    /// Switches to the Playlists tab and opens the inline new-playlist input bar seeded with
    /// `track_id` (used by Track context menu -> Add to playlist -> New playlist…).
    pub fn start_new_playlist_with_track(&mut self, track_id: TrackId, tx: &mut Tx) {
        self.close_menu();
        self.set_view(View::Playlists);
        self.new_playlist_seed_tracks = vec![track_id];
        self.new_playlist_edit = TextEdit::new("");
        self.creating_playlist = true;
        tx.focus_when_shown("new-playlist-input", true);
    }

    /// Cancels inline playlist creation.
    pub fn cancel_new_playlist(&mut self) {
        self.creating_playlist = false;
        self.new_playlist_edit = TextEdit::new("");
        self.new_playlist_seed_tracks.clear();
    }

    /// Commits the inline new-playlist input, creating the playlist (with any seeded tracks).
    pub fn commit_new_playlist(&mut self) {
        let name = self.new_playlist_edit.text.trim().to_owned();
        if name.is_empty() {
            self.cancel_new_playlist();
            return;
        }
        let seed_ids = std::mem::take(&mut self.new_playlist_seed_tracks);
        let entries: Vec<NewPlaylistEntry> = seed_ids
            .iter()
            .filter_map(|&id| self.track(id))
            .map(NewPlaylistEntry::from_track)
            .collect();
        let toast = if entries.is_empty() {
            Some(format!("Created playlist {name}"))
        } else {
            Some(format!("Added to {name}"))
        };
        self.creating_playlist = false;
        self.new_playlist_edit = TextEdit::new("");
        self.create_playlist_with_entries(name, entries, false, toast);
    }

    /// Saves the current play queue (in active playback order) as a new playlist with a unique
    /// name (`Queue`, `Queue 2`, …).
    pub fn save_queue_as_playlist(&mut self) {
        let entries: Vec<NewPlaylistEntry> = self
            .queue
            .playback_iter()
            .filter_map(|id| self.track(id))
            .map(NewPlaylistEntry::from_track)
            .collect();
        if entries.is_empty() {
            self.show_toast("Queue is empty", false);
            return;
        }
        let name = self.unique_playlist_name("Queue");
        let toast = Some(format!("Saved queue as {name}"));
        self.create_playlist_with_entries(name, entries, false, toast);
    }

    fn unique_playlist_name(&self, base: &str) -> String {
        let exists = |cand: &str| {
            self.playlists
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(cand))
        };
        if !exists(base) {
            return base.to_owned();
        }
        let mut n = 2usize;
        loop {
            let cand = format!("{base} {n}");
            if !exists(&cand) {
                return cand;
            }
            n += 1;
        }
    }

    fn next_playlist_seq(&mut self) -> u64 {
        self.playlist_seq += 1;
        self.playlist_seq
    }

    fn create_playlist_with_entries(
        &mut self,
        name: String,
        entries: Vec<NewPlaylistEntry>,
        open_after: bool,
        toast: Option<String>,
    ) {
        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents.push(AppIntent::CreatePlaylist {
                seq,
                name,
                entries,
                open_after,
                toast,
            });
            return;
        }

        // Local / demo mode without a SQLite worker.
        let id = PlaylistId(self.next_local_playlist_id);
        self.next_local_playlist_id += 1;
        let now = unix_now();
        let pl_entries: Vec<PlaylistEntry> = entries
            .into_iter()
            .enumerate()
            .map(|(pos, e)| PlaylistEntry {
                position: pos as u32,
                track_id: e.track_id,
                title: file_title(&e.path),
                path: e.path,
                tag_title: e.title,
                artist: e.artist,
                album: e.album,
                duration_ms: e.duration_ms,
            })
            .collect();
        let uids: Vec<String> = (0..pl_entries.len())
            .map(|_| self.alloc_playlist_uid())
            .collect();
        let track_count = pl_entries.len() as u32;
        self.playlists.push(Playlist {
            id,
            name,
            created_at: now,
            updated_at: now,
            track_count,
        });
        self.playlists.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        self.playlist_entries.insert(id, pl_entries);
        self.playlist_entry_uids.insert(id, uids);
        if let Some(msg) = toast {
            self.show_toast(msg, false);
        }
        if open_after {
            self.set_view(View::Playlist(id));
        } else {
            self.recompute();
        }
    }

    /// Starts inline renaming of playlist `pid`.
    pub fn start_rename_playlist(&mut self, pid: PlaylistId, tx: &mut Tx) {
        let Some(name) = self.playlist(pid).map(|p| p.name.clone()) else {
            return;
        };
        self.creating_playlist = false;
        self.new_playlist_seed_tracks.clear();
        self.delete_confirm = None;
        self.renaming_playlist = Some(pid);
        self.rename_edit = TextEdit::new(name);
        tx.focus_when_shown("playlist-rename-input", true);
    }

    /// Cancels inline playlist renaming without saving changes.
    pub fn cancel_rename_playlist(&mut self) {
        self.renaming_playlist = None;
        self.rename_edit = TextEdit::new("");
    }

    /// Commits the inline rename text for the active playlist.
    pub fn commit_rename_playlist(&mut self) {
        let Some(pid) = self.renaming_playlist.take() else {
            return;
        };
        let new_name = self.rename_edit.text.trim().to_owned();
        self.rename_edit = TextEdit::new("");
        if new_name.is_empty() {
            return;
        }
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pid) {
            if pl.name == new_name {
                return;
            }
            pl.name = new_name.clone();
            pl.updated_at = unix_now();
        } else {
            return;
        }
        self.playlists.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        self.recompute();
        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents.push(AppIntent::RenamePlaylist {
                seq,
                id: pid,
                name: new_name,
            });
        }
    }

    /// Opens the delete confirmation popover for playlist `pid` anchored at `anchor_key`.
    pub fn open_delete_confirm(&mut self, pid: PlaylistId, anchor_key: String) {
        self.renaming_playlist = None;
        self.creating_playlist = false;
        self.delete_confirm = Some((pid, anchor_key));
    }

    /// Closes the delete confirmation popover without deleting.
    pub fn cancel_delete_confirm(&mut self) {
        self.delete_confirm = None;
    }

    /// Confirms deletion of the pending playlist.
    pub fn confirm_delete_playlist(&mut self) {
        let Some((pid, _)) = self.delete_confirm.take() else {
            return;
        };
        let removed_name = self.playlist(pid).map(|p| p.name.clone());
        self.playlists.retain(|p| p.id != pid);
        self.playlist_entries.remove(&pid);
        self.playlist_entry_uids.remove(&pid);
        if self.renaming_playlist == Some(pid) {
            self.renaming_playlist = None;
        }
        if self.view == View::Playlist(pid) {
            self.view = View::Playlists;
        }
        self.recompute();
        if let Some(name) = removed_name {
            self.show_toast(format!("Deleted {name}"), false);
        }
        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents
                .push(AppIntent::DeletePlaylist { seq, id: pid });
        }
    }

    /// Appends `track_id` to playlist `pid`.
    pub fn add_track_to_playlist(&mut self, pid: PlaylistId, track_id: TrackId) {
        let Some(track) = self.track(track_id).cloned() else {
            return;
        };
        let Some(pl_name) = self.playlist(pid).map(|p| p.name.clone()) else {
            return;
        };
        let new_entry = NewPlaylistEntry::from_track(&track);
        let toast = format!("Added to {pl_name}");

        let entries = self.playlist_entries.entry(pid).or_default();
        let pos = entries.len() as u32;
        entries.push(PlaylistEntry {
            position: pos,
            track_id: new_entry.track_id,
            path: new_entry.path.clone(),
            title: track.title.clone(),
            tag_title: new_entry.title.clone(),
            artist: new_entry.artist.clone(),
            album: new_entry.album.clone(),
            duration_ms: new_entry.duration_ms,
        });
        let new_count = entries.len() as u32;
        let uid = self.alloc_playlist_uid();
        self.playlist_entry_uids.entry(pid).or_default().push(uid);
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pid) {
            pl.track_count = new_count;
            pl.updated_at = unix_now();
        }
        self.recompute();
        self.show_toast(toast.clone(), false);

        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents.push(AppIntent::AppendPlaylistEntries {
                seq,
                id: pid,
                entries: vec![new_entry],
                toast: None,
            });
        }
    }

    /// Removes the entry at `position` from playlist `pid`.
    pub fn remove_playlist_entry(&mut self, pid: PlaylistId, position: usize) {
        let Some(entries) = self.playlist_entries.get_mut(&pid) else {
            return;
        };
        if position >= entries.len() {
            return;
        }
        entries.remove(position);
        for (i, e) in entries.iter_mut().enumerate() {
            e.position = i as u32;
        }
        let new_count = entries.len() as u32;
        if let Some(uids) = self.playlist_entry_uids.get_mut(&pid)
            && position < uids.len()
        {
            uids.remove(position);
        }
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pid) {
            pl.track_count = new_count;
            pl.updated_at = unix_now();
        }
        self.recompute();
        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents.push(AppIntent::RemovePlaylistEntry {
                seq,
                id: pid,
                position,
            });
        }
    }

    /// Moves a playlist entry from `from` to `to` within playlist `pid`.
    pub fn move_playlist_entry(&mut self, pid: PlaylistId, from: usize, to: usize) {
        let Some(entries) = self.playlist_entries.get_mut(&pid) else {
            return;
        };
        let len = entries.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let item = entries.remove(from);
        entries.insert(to, item);
        for (i, e) in entries.iter_mut().enumerate() {
            e.position = i as u32;
        }
        if let Some(uids) = self.playlist_entry_uids.get_mut(&pid)
            && from < uids.len()
        {
            let uid = uids.remove(from);
            uids.insert(to.min(uids.len()), uid);
        }
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pid) {
            pl.updated_at = unix_now();
        }
        self.recompute();
        if self.backend.is_some() {
            let seq = self.next_playlist_seq();
            self.intents.push(AppIntent::MovePlaylistEntry {
                seq,
                id: pid,
                from,
                to,
            });
        }
    }

    /// Requests the host layer to open a native file dialog to import a playlist.
    pub fn request_import_playlist_dialog(&mut self) {
        self.intents.push(AppIntent::ImportPlaylistRequested);
    }

    /// Queues a playlist file path to be imported off the UI thread.
    pub fn request_import_playlist(&mut self, path: PathBuf) {
        let seq = if self.backend.is_some() {
            self.next_playlist_seq()
        } else {
            0
        };
        self.intents.push(AppIntent::ImportPlaylist { seq, path });
    }

    /// Requests the host layer to open a save dialog to export playlist `pid`.
    pub fn request_export_playlist(&mut self, pid: PlaylistId) {
        self.intents.push(AppIntent::ExportPlaylistRequested(pid));
    }

    /// Queues a playlist export to `path` off the UI thread.
    pub fn export_playlist_to(&mut self, pid: PlaylistId, path: PathBuf) {
        self.intents
            .push(AppIntent::ExportPlaylist { id: pid, path });
    }
    /// Replaces the entire queue with `ids`, starting playback at `start`.
    pub fn replace_queue(&mut self, ids: Vec<TrackId>, start: usize) {
        let len = ids.len();
        self.consecutive_errors = 0;
        self.queue.replace(ids, Some(start));
        self.queue_uids = (0..len).map(|_| self.alloc_queue_uid()).collect();
        self.queue_version = self.queue_version.wrapping_add(1);
        self.load_current(false);
    }

    /// Inserts `track_id` right after the currently playing track (or at the front if empty).
    pub fn play_next(&mut self, track_id: TrackId) {
        self.play_next_tracks(&[track_id]);
    }

    /// Inserts `track_ids` in order immediately after the currently playing track.
    pub fn play_next_tracks(&mut self, track_ids: &[TrackId]) {
        if track_ids.is_empty() {
            return;
        }
        let insert_at = self.queue.current_index().map_or(0, |i| i + 1);
        self.queue.play_next(track_ids.iter().copied());
        let uids: Vec<u64> = (0..track_ids.len())
            .map(|_| self.alloc_queue_uid())
            .collect();
        let pos = insert_at.min(self.queue_uids.len());
        self.queue_uids.splice(pos..pos, uids);
        self.queue_version = self.queue_version.wrapping_add(1);
        self.push_set_next();
        self.mark_persist_dirty();
    }

    /// Appends `track_id` to the end of the queue.
    pub fn add_to_queue(&mut self, track_id: TrackId) {
        self.add_tracks_to_queue(&[track_id]);
    }

    /// Appends `track_ids` to the end of the queue.
    pub fn add_tracks_to_queue(&mut self, track_ids: &[TrackId]) {
        if track_ids.is_empty() {
            return;
        }
        self.queue.append(track_ids.iter().copied());
        let uids: Vec<u64> = (0..track_ids.len())
            .map(|_| self.alloc_queue_uid())
            .collect();
        self.queue_uids.extend(uids);
        self.queue_version = self.queue_version.wrapping_add(1);
        self.push_set_next();
        self.mark_persist_dirty();
    }

    /// Empties the play queue and stops playback.
    pub fn clear_queue(&mut self) {
        self.queue.clear();
        self.queue_uids.clear();
        self.queue_version = self.queue_version.wrapping_add(1);
        self.stop_playback();
    }

    /// Jumps directly to the track at playback-order position `pos` and starts playing it.
    pub fn jump_to_queue_index(&mut self, pos: usize) {
        self.consecutive_errors = 0;
        if self.queue.jump_to_order(pos).is_some() {
            self.load_current(false);
        }
    }

    /// Removes the queue item at playback-order position `pos`.
    pub fn remove_queue_index(&mut self, pos: usize) {
        let Some(item_idx) = self.queue.order_index(pos) else {
            return;
        };
        let was_current = self.queue.order_pos() == Some(pos);
        if self.queue.remove(item_idx).is_some() {
            if item_idx < self.queue_uids.len() {
                self.queue_uids.remove(item_idx);
            }
            self.queue_version = self.queue_version.wrapping_add(1);
            if was_current {
                self.load_current(!self.playing);
            } else {
                self.push_set_next();
                self.mark_persist_dirty();
            }
        }
    }

    /// Removes the row with this ID in [`Self::queue_uids`], wherever it is by now.
    pub fn remove_queue_uid(&mut self, uid: u64) {
        let row = (0..self.queue.len()).find(|&row| {
            let item = self.queue.order_index(row).unwrap_or(row);
            self.queue_uids.get(item) == Some(&uid)
        });
        if let Some(row) = row {
            self.remove_queue_index(row);
        }
    }

    /// Reorders queue item `from` to `to` in active playback order (`Queue::move_in_order`).
    pub fn move_queue_item(&mut self, from: usize, to: usize) {
        let shuffled = self.queue.is_shuffled();
        if self.queue.move_in_order(from, to) {
            if !shuffled && from < self.queue_uids.len() {
                let uid = self.queue_uids.remove(from);
                self.queue_uids.insert(to.min(self.queue_uids.len()), uid);
            }
            self.queue_version = self.queue_version.wrapping_add(1);
            self.push_set_next();
            self.mark_persist_dirty();
        }
    }

    /// Starts or resumes playback, loading the first available track if currently stopped/idle.
    pub fn play(&mut self) {
        if self.current_track.is_some() {
            if !self.loaded_in_player {
                self.consecutive_errors = 0;
                self.load_current(false);
            } else if !self.playing {
                self.playing = true;
                self.pending.push(PlayerCommand::Play);
                self.mark_persist_dirty();
            }
            return;
        }
        if self.queue.current().is_some() {
            self.consecutive_errors = 0;
            self.load_current(false);
        } else if !self.queue.is_empty() {
            if self.queue.jump_to_order(0).is_some() {
                self.consecutive_errors = 0;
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
            if self.loaded_in_player {
                self.pending.push(PlayerCommand::Pause);
            }
            self.mark_persist_dirty();
        }
    }

    /// Stops playback and clears the active track while keeping the queue items intact.
    pub fn stop_playback(&mut self) {
        self.current_track = None;
        self.enter_song();
        self.playing = false;
        self.loaded_in_player = false;
        self.position_ms = 0;
        self.duration_ms = 0;
        self.seek_preview = None;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        self.playback_gen = self.playback_gen.wrapping_add(1);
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
        if self.current_track.is_none() && self.queue.is_empty() {
            return;
        }
        self.consecutive_errors = 0;
        if self.queue.next().is_some() {
            self.load_current(false);
        } else if self.current_track.is_some() || self.loaded_in_player {
            self.stop_player_keep_track();
        }
    }

    /// Restarts the current track if past 3 seconds, otherwise steps to the previous track.
    pub fn prev_track(&mut self) {
        if self.current_track.is_none() {
            return;
        }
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
        if self.current_track.is_none() {
            return;
        }
        let clamped = if self.duration_ms > 0 {
            ms.min(self.duration_ms)
        } else {
            ms
        };
        self.position_ms = clamped;
        self.pending_restore_seek = None;
        self.media_position_dirty = true;
        if self.loaded_in_player {
            self.pending.push(PlayerCommand::Seek(clamped));
        } else if clamped > 0 {
            self.load_current(true);
            self.position_ms = clamped;
            self.pending.push(PlayerCommand::Seek(clamped));
        }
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
        self.queue_version = self.queue_version.wrapping_add(1);
        self.push_set_next();
        self.mark_persist_dirty();
    }

    /// Explicitly enables or disables shuffle on `Queue`.
    pub fn set_shuffle(&mut self, enabled: bool) {
        if self.queue.is_shuffled() == enabled {
            return;
        }
        self.queue.set_shuffle(enabled);
        self.queue_version = self.queue_version.wrapping_add(1);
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
        self.set_repeat(next);
    }

    /// Explicitly sets the repeat mode on `Queue`.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        if self.queue.repeat() == repeat {
            return;
        }
        self.queue.set_repeat(repeat);
        self.push_set_next();
        self.mark_persist_dirty();
    }

    /// Builds a JSON status snapshot for `wrenn status` and transport control commands.
    pub fn status_json(&self) -> StatusJson {
        let state = if self.current_track.is_none() {
            PlaybackStateJson::Stopped
        } else if self.playing {
            PlaybackStateJson::Playing
        } else {
            PlaybackStateJson::Paused
        };
        let track = self.current_track.and_then(|id| {
            let tr = self.track(id)?;
            Some(TrackJson::from_track(tr, self.album_for_track(id)))
        });
        let queue_position = self
            .current_track
            .and_then(|_| self.queue.order_pos().map(|i| i + 1));
        let scanning = self.scan_progress.map(|s| ScanProgressJson {
            scanned: s.scanned,
            total: s.total,
        });
        StatusJson {
            state,
            track,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            volume: self.volume,
            muted: self.muted,
            shuffle: self.queue.is_shuffled(),
            repeat: self.queue.repeat().into(),
            queue_position,
            queue_length: self.queue.len(),
            scanning,
        }
    }

    /// Builds a JSON snapshot of the active play queue in playback order for `wrenn queue`.
    pub fn queue_json(&self) -> QueueJson {
        let current_position = self
            .current_track
            .and_then(|_| self.queue.order_pos().map(|i| i + 1));
        let entries: Vec<QueueEntryJson> = self
            .queue
            .playback_iter()
            .enumerate()
            .filter_map(|(i, tid)| {
                let tr = self.track(tid)?;
                let pos = i + 1;
                Some(QueueEntryJson {
                    position: pos,
                    current: current_position == Some(pos),
                    track: TrackJson::from_track(tr, self.album_for_track(tid)),
                })
            })
            .collect();
        QueueJson {
            current_position,
            length: self.queue.len(),
            entries,
        }
    }

    /// Sets volume (`0..=100`) and unmutes when raising volume above zero. It is the current song's,
    /// unless all songs share one or none is playing.
    pub fn set_volume(&mut self, vol: u8) {
        let clamped = vol.min(100);
        self.volume = clamped;
        if clamped > 0 && self.muted {
            self.muted = false;
            self.pending.push(PlayerCommand::SetMuted(false));
            self.mark_persist_dirty();
        }
        if self.settings.song_volumes
            && let Some(path) = self.current_path()
        {
            self.volumes.adjust(&path, clamped);
            self.push_level(path, clamped);
            return;
        }
        self.volumes.set_base(clamped);
        self.pending
            .push(PlayerCommand::SetVolume(self.output_volume()));
    }

    /// The volume slider is being dragged.
    pub fn drag_volume(&mut self, vol: u8, phase: Phase) {
        if phase == Phase::Down {
            self.volume_drag = true;
        }
        if self.volume_drag {
            self.set_volume(vol);
        }
        if phase == Phase::Up {
            self.volume_drag = false;
        }
    }

    pub fn is_dragging_volume(&self) -> bool {
        self.volume_drag
    }

    /// Sets the volume of the songs that weren't given their own.
    pub fn set_base_volume(&mut self, vol: u8) {
        // All of them silent would seem broken.
        let vol = vol.clamp(1, 100);
        self.volumes.set_base(vol);
        match self.current_path() {
            Some(path) if self.volumes.has_own(&path) => {}
            Some(path) => {
                self.volume = vol;
                self.push_level(path, vol);
            }
            None => self.volume = vol,
        }
    }

    /// Turns volumes per song on or off. Those already given are kept.
    pub fn set_song_volumes(&mut self, on: bool) {
        if self.settings.song_volumes == on {
            return;
        }
        self.settle_volumes();
        self.change_setting(SettingChange::SongVolumes(on));
        self.enter_song();
        let volume = PlayerCommand::SetVolume(self.output_volume());
        let current = self.current_path().filter(|_| self.loaded_in_player);
        if let Some(path) = current {
            // Whichever makes it quieter goes first.
            let level = PlayerCommand::SetLevel(path.clone(), self.level_of(&path));
            self.pending
                .extend(if on { [level, volume] } else { [volume, level] });
            self.push_set_next();
        } else {
            self.pending.push(volume);
        }
    }

    fn current_path(&self) -> Option<PathBuf> {
        Some(self.track(self.current_track?)?.path.clone())
    }

    /// The volume built into a song's audio. The output has all of it when all songs share one.
    fn level_of(&self, path: &Path) -> u8 {
        if self.settings.song_volumes {
            self.volumes.of(path)
        } else {
            100
        }
    }

    fn output_volume(&self) -> u8 {
        if self.settings.song_volumes {
            100
        } else {
            self.volumes.base()
        }
    }

    fn push_level(&mut self, path: PathBuf, level: u8) {
        if self.loaded_in_player {
            self.pending.push(PlayerCommand::SetLevel(path, level));
        }
    }

    /// Shows the volume of the song that is current now, and settles that of the last one. Runs
    /// whenever [`Self::current_track`] changes.
    fn enter_song(&mut self) {
        self.settle_volumes();
        self.volume = self.volumes.base();
        if self.settings.song_volumes {
            self.volume_drag = false;
            if let Some(path) = self.current_path() {
                self.volume = self.volumes.of(&path);
            }
        }
    }

    /// Saves the volume the user has chosen, if it's a new one.
    fn settle_volumes(&mut self) {
        let Some(settled) = self.volumes.settle() else {
            return;
        };
        if let Some((path, volume)) = settled.song {
            self.intents
                .push(AppIntent::SaveSongVolume { path, volume });
        }
        if settled.base_changed {
            self.mark_persist_dirty();
        }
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

    /// Handles OS files/folders dropped onto the window: playlist files (`.wrenn`, `.m3u`,
    /// `.m3u8`) are imported, while audio files and folders add their directories and scan them.
    /// Images only do something on a song or the playing cover, which handle them themselves.
    pub fn handle_dropped_paths(&mut self, paths: &[PathBuf]) {
        if !paths.is_empty() && paths.iter().all(|p| is_supported_cover_path(p)) {
            self.show_toast(
                "To set a cover, drop the image on a song or on the playing cover",
                false,
            );
            return;
        }
        let mut playlist_files = Vec::new();
        let mut other_paths = Vec::new();
        for path in paths {
            if is_supported_playlist_path(path) {
                playlist_files.push(path.clone());
            } else if !is_supported_cover_path(path) {
                other_paths.push(path.clone());
            }
        }
        for pl_path in playlist_files {
            self.request_import_playlist(pl_path);
        }
        let folders = dropped_paths_to_folders(&other_paths);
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

    /// Requests `wrenn-library` to reload playlists from SQLite (triggered by CLI
    /// `library-changed` notifications).
    ///
    /// When the library is still loading or a scan is already running, replies immediately with
    /// `{"reloaded": false}` so the CLI does not stall behind a multi-second scan while still
    /// queuing `ReloadPlaylists` to apply once the scan completes.
    pub fn request_reload_playlists(&mut self, reply: Sender<ControlReply>) {
        if self.backend.is_some() {
            self.intents.push(AppIntent::ReloadPlaylists);
            if self.loading || self.scan_progress.is_some() {
                let _ = reply.send(ControlReply::ok(&LibraryChangedJson { reloaded: false }));
            } else {
                let seq = self.playlist_seq;
                self.pending_reload_replies.push((seq, reply));
            }
        } else {
            let _ = reply.send(ControlReply::ok(&LibraryChangedJson { reloaded: true }));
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
    pub fn apply_player_event(&mut self, mut ev: PlayerEvent) -> bool {
        if let Some(ev_gen) = ev.generation()
            && ev_gen != self.playback_gen
        {
            return false;
        }
        // A file that was renamed since the player heard of it.
        let mut old_name = false;
        if let Some(rename) = &self.last_rename
            && let PlayerEvent::Loaded { path, .. }
            | PlayerEvent::TrackAdvanced { path, .. }
            | PlayerEvent::Error { path, .. } = &mut ev
            && *path == rename.from
        {
            path.clone_from(&rename.to);
            old_name = true;
        }
        match ev {
            PlayerEvent::Loaded {
                path, duration_ms, ..
            } => {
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
            PlayerEvent::Position { position_ms, .. } => {
                if self.seek_preview.is_some() {
                    return false;
                }
                let changed = self.position_ms != position_ms;
                self.position_ms = position_ms;
                changed
            }
            PlayerEvent::Playing { .. } => {
                let changed = !self.playing;
                self.playing = true;
                changed
            }
            PlayerEvent::Paused { .. } => {
                let changed = self.playing;
                self.playing = false;
                if changed {
                    self.mark_persist_dirty();
                }
                changed
            }
            PlayerEvent::TrackAdvanced { path, .. } => {
                self.consecutive_errors = 0;
                let expected_next_matches = self
                    .queue
                    .peek_next()
                    .and_then(|id| self.track(id))
                    .is_some_and(|tr| tr.path == path);

                if expected_next_matches {
                    self.queue.next();
                    self.current_track = self.queue.current();
                    self.enter_song();
                    // It was changed too shortly before for the player to preload it again.
                    if let Some(path) = self.current_path()
                        && self.next_level != Some(self.level_of(&path))
                    {
                        let level = self.level_of(&path);
                        self.push_level(path, level);
                    }
                    self.position_ms = 0;
                    self.seek_preview = None;
                    self.pending_restore_seek = None;
                    self.media_position_dirty = true;
                    if let Some(dur) = self
                        .current_track
                        .and_then(|id| self.track(id))
                        .map(|tr| tr.duration_ms)
                    {
                        self.duration_ms = dur;
                    }
                    if self.queue.is_shuffled() {
                        self.queue_version = self.queue_version.wrapping_add(1);
                    }
                    self.push_set_next();
                    self.mark_persist_dirty();
                } else if self.queue.next().is_some() {
                    // The upcoming queue changed right as the previous track ended in mpv; load
                    // the actual next track instead of letting mpv play the stale preloaded one.
                    self.load_current(!self.playing);
                } else {
                    self.stop_player_keep_track();
                }
                true
            }
            PlayerEvent::Ended { .. } => {
                self.playing = false;
                self.loaded_in_player = false;
                self.position_ms = 0;
                self.seek_preview = None;
                self.pending_restore_seek = None;
                self.media_position_dirty = true;
                self.mark_persist_dirty();
                true
            }
            PlayerEvent::Error {
                path, next_track, ..
            } => {
                let was_playing = self.playing;
                self.loaded_in_player = false;
                if old_name {
                    // The player got to the song just as its file was renamed.
                    let is_current = self.current_path().as_ref() == Some(&path);
                    if is_current || self.queue.next().is_some() {
                        self.load_current(!was_playing);
                        return true;
                    }
                }
                let title = self.title_for_error(&path);
                self.show_toast(format!("Couldn't play {title}"), true);
                self.consecutive_errors += 1;

                let failed_was_next = next_track || {
                    let matches_current = self
                        .current_track
                        .and_then(|id| self.track(id))
                        .is_some_and(|tr| tr.path == path);
                    let matches_next = self
                        .queue
                        .peek_next()
                        .and_then(|id| self.track(id))
                        .is_some_and(|tr| tr.path == path);
                    !matches_current && matches_next
                };

                if failed_was_next && self.queue.next().is_some() {
                    self.current_track = self.queue.current();
                    self.enter_song();
                    if let Some(dur) = self
                        .current_track
                        .and_then(|id| self.track(id))
                        .map(|tr| tr.duration_ms)
                    {
                        self.duration_ms = dur;
                    }
                }

                let can_skip = self.queue.repeat() != Repeat::One
                    && self.consecutive_errors < self.queue.len().max(1);
                if can_skip && self.queue.next().is_some() {
                    self.load_current(!was_playing);
                } else {
                    self.stop_player_keep_track();
                }
                true
            }
            PlayerEvent::Volume(vol) => {
                // Only the output's volume. A song's own isn't in it.
                if self.settings.song_volumes {
                    return false;
                }
                let clamped = vol.min(100);
                let changed = self.volume != clamped;
                self.volume = clamped;
                self.volumes.restore_base(clamped);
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
    /// If `player` is not initialized yet (and hasn't failed), spawns `wrenn-audio-init` lazily
    /// when a playback command arrives and keeps commands buffered until `PlayerReady` arrives.
    pub fn flush_player_commands(&mut self) {
        if self.player_failed {
            self.pending.clear();
            return;
        }
        if self.player.is_none() {
            let output_volume = self.output_volume();
            if !self.pending.is_empty()
                && let Some(backend) = self.backend.as_mut()
            {
                let needs_audio = self.pending.iter().any(|cmd| {
                    matches!(
                        cmd,
                        PlayerCommand::Load { .. } | PlayerCommand::Play | PlayerCommand::Seek(_)
                    )
                });
                if needs_audio {
                    backend.ensure_audio_started(output_volume);
                }
            }
            return;
        }
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let cmds = std::mem::take(&mut self.pending);
        for cmd in cmds {
            match cmd {
                PlayerCommand::Load {
                    path,
                    start_paused,
                    generation,
                    level,
                } => player.load(&path, start_paused, generation, level),
                PlayerCommand::SetNext(next) => {
                    player.set_next(next.as_ref().map(|(path, level)| (path.as_path(), *level)));
                }
                PlayerCommand::SetLevel(path, level) => player.set_level(&path, level),
                PlayerCommand::Renamed(from, to) => player.renamed(&from, &to),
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

        // 1. Drain background events from `wrenn-library`, `wrenn-audio-init`, `wrenn-mpv`,
        // `wrenn-control`, and system media controls.
        let mut events = Vec::new();
        if let Some(backend) = &self.backend {
            while let Ok(ev) = backend.bg_rx.try_recv() {
                events.push(ev);
            }
        }
        if let Some(rx) = &self.control_bg_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                BgEvent::LibraryLoaded {
                    snapshot,
                    persisted,
                    settings,
                    song_volumes,
                } => {
                    self.apply_library_loaded(snapshot, persisted, settings, song_volumes);
                    changed = true;
                }
                BgEvent::LibraryError(msg) => {
                    self.loading = false;
                    self.scan_progress = None;
                    for (_, reply) in self.pending_reload_replies.drain(..) {
                        let _ = reply.send(ControlReply::err(msg.clone()));
                    }
                    self.show_toast(msg, true);
                    changed = true;
                }
                BgEvent::CoverColors { cover, colors } => {
                    self.art.set_colors(cover, colors);
                }
                BgEvent::Picture {
                    cover,
                    side,
                    picture,
                } => {
                    changed |= self.focus.set_picture(&cover, side, picture);
                }
                BgEvent::Loudness { track, parts } => {
                    self.art.set_loudness(track, parts);
                }
                BgEvent::ScanStarted => {
                    self.scan_progress = Some(ScanStatus {
                        scanned: 0,
                        total: 0,
                    });
                    for (_, reply) in self.pending_reload_replies.drain(..) {
                        let _ =
                            reply.send(ControlReply::ok(&LibraryChangedJson { reloaded: false }));
                    }
                    changed = true;
                }
                BgEvent::ScanProgress { scanned, total } => {
                    let next = Some(ScanStatus { scanned, total });
                    if self.scan_progress != next {
                        self.scan_progress = next;
                        changed = true;
                    }
                }
                BgEvent::ScanFinished {
                    snapshot,
                    report,
                    playlist_seq,
                } => {
                    self.scan_progress = None;
                    if let Some(snapshot) = snapshot {
                        let preserve_playlists = playlist_seq < self.playlist_seq;
                        self.refresh_library_inner(snapshot, preserve_playlists);
                    }
                    if !self.pending_launch_audio.is_empty() {
                        self.try_resolve_launch_audio(false);
                    }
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
                BgEvent::FoldersUpdated {
                    snapshot,
                    playlist_seq,
                } => {
                    let preserve_playlists = playlist_seq < self.playlist_seq;
                    self.refresh_library_inner(snapshot, preserve_playlists);
                    changed = true;
                }
                BgEvent::TracksUpdated {
                    snapshot,
                    playlist_seq,
                    toast,
                    undo,
                } => {
                    let preserve_playlists = playlist_seq < self.playlist_seq;
                    self.refresh_library_inner(snapshot, preserve_playlists);
                    if let Some(msg) = toast {
                        self.show_toast(msg, false);
                        if let Some(toast) = &mut self.toast {
                            toast.undo = undo;
                        }
                    }
                    changed = true;
                }
                BgEvent::CoverFailed(msg) => {
                    self.show_toast(msg, true);
                    changed = true;
                }
                BgEvent::SongRenamed(rename) => {
                    self.song_renamed(rename);
                    changed = true;
                }
                BgEvent::SongNotRenamed { track, failed } => {
                    self.song_not_renamed(track, failed);
                    if self.rename_dialog.is_some() {
                        // Pressing "Rename" took the focus. Another name can be typed right away.
                        tx.focus("song-name-input", true);
                    }
                    changed = true;
                }
                BgEvent::PreviousCoversUpdated(covers) => {
                    self.set_previous_covers(covers);
                    changed = true;
                }
                BgEvent::CoverRestorationReady {
                    request,
                    id,
                    result,
                } => {
                    if request == self.cover_request {
                        self.open_restore_cover(id, result);
                        changed = true;
                    }
                }
                BgEvent::CoverLoaded {
                    request,
                    track,
                    result,
                } => {
                    if request == self.cover_request {
                        self.open_set_cover(track, result);
                        changed = true;
                    }
                }
                BgEvent::CoverRemovalReady {
                    request,
                    track,
                    result,
                } => {
                    if request == self.cover_request {
                        self.open_remove_cover(track, result);
                        changed = true;
                    }
                }
                BgEvent::PlaylistsUpdated {
                    playlists,
                    open_playlist,
                    toast,
                    playlist_seq,
                } => {
                    if playlist_seq >= self.playlist_seq {
                        self.refresh_playlists(playlists);
                    }
                    let mut remaining = Vec::new();
                    for (waiter_seq, reply) in self.pending_reload_replies.drain(..) {
                        if playlist_seq >= waiter_seq {
                            let _ = reply
                                .send(ControlReply::ok(&LibraryChangedJson { reloaded: true }));
                        } else {
                            remaining.push((waiter_seq, reply));
                        }
                    }
                    self.pending_reload_replies = remaining;
                    if let Some(pid) = open_playlist {
                        self.set_view(View::Playlist(pid));
                    }
                    if let Some(msg) = toast {
                        self.show_toast(msg, false);
                    }
                    changed = true;
                }
                BgEvent::PlaylistImported {
                    playlists,
                    report,
                    playlist_seq,
                } => {
                    if playlist_seq >= self.playlist_seq {
                        self.refresh_playlists(playlists);
                    }
                    self.show_toast(format_import_toast(&report), false);
                    changed = true;
                }
                BgEvent::PlaylistExported { path } => {
                    self.show_toast(format!("Exported to {}", tilde_path(&path)), false);
                    changed = true;
                }
                BgEvent::PlayerReady(player) => {
                    player.set_volume(self.output_volume());
                    if self.muted {
                        player.set_muted(true);
                    }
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
                BgEvent::Control { request, reply } => {
                    if apply_control_command(self, request, reply, tx) {
                        changed = true;
                    }
                }
            }
        }

        // Volumes the user has stopped changing. Before the intents and player commands, which it adds
        // to.
        match self.volumes.settles_in(now_s, PERSIST_DEBOUNCE_SECS) {
            Some(0.0) => {
                self.settle_volumes();
                // The next song may be this one again, or follow the volume of the others.
                if self.next_with_level().map(|(_, level)| level) != self.next_level {
                    self.push_set_next();
                }
            }
            Some(wait) => tx.wake_after(Duration::from_secs_f64(wait.max(0.01))),
            None => {}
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
                AppIntent::ImportPlaylistRequested => {
                    let opts = FileDialogOptions {
                        title: "Import playlist".to_owned(),
                        confirm_label: Some("Import".to_owned()),
                        ..FileDialogOptions::default()
                    }
                    .filter("Playlists", &["wrenn", "m3u", "m3u8"])
                    .filter("Wrenn playlists", &["wrenn"])
                    .filter("M3U playlists", &["m3u", "m3u8"]);
                    tx.open_file(opts, |s: &mut State, result, _tx| match result {
                        Ok(Some(path)) => s.request_import_playlist(path),
                        Ok(None) => {}
                        Err(err) => {
                            s.show_toast(format!("Couldn't open file picker: {err}"), true);
                        }
                    });
                }
                AppIntent::ImportPlaylist { seq, path } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::ImportPlaylist { seq, path });
                    } else {
                        self.show_toast("Import requires a library database", true);
                    }
                }
                AppIntent::ExportPlaylistRequested(pid) => {
                    let base = self
                        .playlist(pid)
                        .map(|p| sanitize_export_filename(&p.name))
                        .unwrap_or_else(|| "playlist".to_owned());
                    let opts = FileDialogOptions {
                        title: "Export playlist".to_owned(),
                        file_name: Some(format!("{base}.wrenn")),
                        confirm_label: Some("Export".to_owned()),
                        ..FileDialogOptions::default()
                    }
                    .filter("Wrenn playlist", &["wrenn"])
                    .filter("M3U8 playlist", &["m3u8"]);
                    tx.save_file_with_filter(
                        opts,
                        move |s: &mut State, result, _tx| match result {
                            Ok(Some(choice)) => {
                                let dest = resolve_export_path(choice.path, choice.filter_index);
                                s.export_playlist_to(pid, dest);
                            }
                            Ok(None) => {}
                            Err(err) => {
                                s.show_toast(format!("Couldn't open save dialog: {err}"), true);
                            }
                        },
                    );
                }
                AppIntent::ExportPlaylist { id, path } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::ExportPlaylist { id, path });
                    } else {
                        self.show_toast(format!("Exported to {}", tilde_path(&path)), false);
                    }
                }
                AppIntent::CreatePlaylist {
                    seq,
                    name,
                    entries,
                    open_after,
                    toast,
                } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::CreatePlaylist {
                            seq,
                            name,
                            entries,
                            open_after,
                            toast,
                        });
                    }
                }
                AppIntent::RenamePlaylist { seq, id, name } => {
                    if let Some(backend) = &self.backend {
                        let _ =
                            backend
                                .lib_tx
                                .send(LibraryCommand::RenamePlaylist { seq, id, name });
                    }
                }
                AppIntent::DeletePlaylist { seq, id } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::DeletePlaylist { seq, id });
                    }
                }
                AppIntent::AppendPlaylistEntries {
                    seq,
                    id,
                    entries,
                    toast,
                } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::AppendPlaylistEntries {
                            seq,
                            id,
                            entries,
                            toast,
                        });
                    }
                }
                AppIntent::RemovePlaylistEntry { seq, id, position } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::RemovePlaylistEntry {
                            seq,
                            id,
                            position,
                        });
                    }
                }
                AppIntent::MovePlaylistEntry { seq, id, from, to } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::MovePlaylistEntry {
                            seq,
                            id,
                            from,
                            to,
                        });
                    }
                }
                AppIntent::ReloadPlaylists => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::ReloadPlaylists);
                    }
                }
                AppIntent::ReloadLibrary => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::ReloadLibrary);
                    }
                }
                AppIntent::PickCover(track) => {
                    let opts = FileDialogOptions {
                        title: "Set cover".to_owned(),
                        confirm_label: Some("Choose".to_owned()),
                        ..FileDialogOptions::default()
                    }
                    .filter("Images", SUPPORTED_COVER_EXTENSIONS);
                    tx.open_file(opts, move |s: &mut State, result, _tx| match result {
                        Ok(Some(path)) => s.load_cover_image(track, path),
                        Ok(None) => {}
                        Err(err) => {
                            s.show_toast(format!("Couldn't open file picker: {err}"), true);
                        }
                    });
                }
                AppIntent::SetCover { track, source, fit } => {
                    if let Some(backend) = &self.backend {
                        let _ =
                            backend
                                .lib_tx
                                .send(LibraryCommand::SetCover { track, source, fit });
                    } else {
                        self.show_toast("Setting a cover requires a library database", true);
                    }
                }
                AppIntent::RemoveCover(track) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::RemoveCover(track));
                    } else {
                        self.show_toast("Removing a cover requires a library database", true);
                    }
                }
                AppIntent::RestoreCover { id, overwrite } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::RestoreCover { id, overwrite });
                    } else {
                        self.show_toast("Restoring a cover requires a library database", true);
                    }
                }
                AppIntent::DeletePreviousCover(id) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::DeletePreviousCover(id));
                    }
                }
                AppIntent::DeleteAllPreviousCovers => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::DeleteAllPreviousCovers);
                    }
                }
                AppIntent::RenameSong { track, name } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::RenameSong { track, name });
                    } else {
                        let why = "Renaming a song requires a library database".to_owned();
                        self.song_not_renamed(track, Some((name, why)));
                    }
                }
                AppIntent::UndoRename(rename) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::UndoRename(rename));
                    }
                }
                AppIntent::SaveSetting(change) => {
                    if let Some(backend) = &self.backend {
                        let _ = backend.lib_tx.send(LibraryCommand::SaveSetting(change));
                    }
                }
                AppIntent::SaveSongVolume { path, volume } => {
                    if let Some(backend) = &self.backend {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::SaveSongVolume { path, volume });
                    }
                }
            }
        }

        // 3. Flush queued playback commands to the audio backend, and start deferred OS media
        // controls registration once the first frame has settled (`poll` runs after frame 1).
        if let Some(backend) = self.backend.as_mut() {
            backend.ensure_media_controls_started();
        }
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

        // The window's size and state, saved the same way.
        match self.window.settles_in(now_s, PERSIST_DEBOUNCE_SECS) {
            Some(0.0) => self.save_window(),
            Some(wait) => tx.wake_after(Duration::from_secs_f64(wait.max(0.01))),
            None => {}
        }

        // 5. Auto-dismiss ephemeral toasts (one-shot timer, never fires while no toast is visible).
        if let Some(toast) = &mut self.toast {
            let dur = if toast.is_error {
                TOAST_ERROR_SECS
            } else if toast.undo.is_some() {
                TOAST_UNDO_SECS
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
        if self.settings.theme != self.last_theme {
            self.last_theme = self.settings.theme;
            // For the parts of the window Rune draws itself. The desktop draws its own title bar.
            tx.set_color_scheme(match self.settings.theme {
                Theme::System => ColorScheme::System,
                Theme::Light => ColorScheme::Light,
                Theme::Dark => ColorScheme::Dark,
            });
        }
        self.sync_media_controls();

        // 7. Colors and animations, last because everything above can change what is shown.
        self.update_looks(now_s, tx) || changed
    }

    /// Flushes queued library commands and final playback state FIFO through `wrenn-library`,
    /// cancels any in-progress scan, and joins the worker with a bounded timeout before releasing
    /// MPRIS and `libmpv`.
    pub fn flush_on_quit(&mut self) {
        self.commit_custom_days();
        self.save_window();
        self.settle_volumes();
        let remaining_intents = self.drain_intents();
        if let Some(backend) = self.backend.take() {
            for intent in remaining_intents {
                match intent {
                    AppIntent::AddFolders(folders) => {
                        let _ = backend.lib_tx.send(LibraryCommand::AddFolders(folders));
                    }
                    AppIntent::RemoveFolder(dir) => {
                        let _ = backend.lib_tx.send(LibraryCommand::RemoveFolder(dir));
                    }
                    AppIntent::ImportPlaylist { seq, path } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::ImportPlaylist { seq, path });
                    }
                    AppIntent::ExportPlaylist { id, path } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::ExportPlaylist { id, path });
                    }
                    AppIntent::CreatePlaylist {
                        seq,
                        name,
                        entries,
                        open_after,
                        toast,
                    } => {
                        let _ = backend.lib_tx.send(LibraryCommand::CreatePlaylist {
                            seq,
                            name,
                            entries,
                            open_after,
                            toast,
                        });
                    }
                    AppIntent::RenamePlaylist { seq, id, name } => {
                        let _ =
                            backend
                                .lib_tx
                                .send(LibraryCommand::RenamePlaylist { seq, id, name });
                    }
                    AppIntent::DeletePlaylist { seq, id } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::DeletePlaylist { seq, id });
                    }
                    AppIntent::AppendPlaylistEntries {
                        seq,
                        id,
                        entries,
                        toast,
                    } => {
                        let _ = backend.lib_tx.send(LibraryCommand::AppendPlaylistEntries {
                            seq,
                            id,
                            entries,
                            toast,
                        });
                    }
                    AppIntent::RemovePlaylistEntry { seq, id, position } => {
                        let _ = backend.lib_tx.send(LibraryCommand::RemovePlaylistEntry {
                            seq,
                            id,
                            position,
                        });
                    }
                    AppIntent::MovePlaylistEntry { seq, id, from, to } => {
                        let _ = backend.lib_tx.send(LibraryCommand::MovePlaylistEntry {
                            seq,
                            id,
                            from,
                            to,
                        });
                    }
                    AppIntent::SetCover { track, source, fit } => {
                        let _ =
                            backend
                                .lib_tx
                                .send(LibraryCommand::SetCover { track, source, fit });
                    }
                    AppIntent::RemoveCover(track) => {
                        let _ = backend.lib_tx.send(LibraryCommand::RemoveCover(track));
                    }
                    AppIntent::RestoreCover { id, overwrite } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::RestoreCover { id, overwrite });
                    }
                    AppIntent::DeletePreviousCover(id) => {
                        let _ = backend.lib_tx.send(LibraryCommand::DeletePreviousCover(id));
                    }
                    AppIntent::DeleteAllPreviousCovers => {
                        let _ = backend.lib_tx.send(LibraryCommand::DeleteAllPreviousCovers);
                    }
                    AppIntent::RenameSong { track, name } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::RenameSong { track, name });
                    }
                    AppIntent::UndoRename(rename) => {
                        let _ = backend.lib_tx.send(LibraryCommand::UndoRename(rename));
                    }
                    AppIntent::SaveSetting(change) => {
                        let _ = backend.lib_tx.send(LibraryCommand::SaveSetting(change));
                    }
                    AppIntent::SaveSongVolume { path, volume } => {
                        let _ = backend
                            .lib_tx
                            .send(LibraryCommand::SaveSongVolume { path, volume });
                    }
                    AppIntent::AddFolderRequested
                    | AppIntent::PickCover(_)
                    | AppIntent::ReloadLibrary
                    | AppIntent::RescanRequested
                    | AppIntent::ImportPlaylistRequested
                    | AppIntent::ExportPlaylistRequested(_)
                    | AppIntent::ReloadPlaylists => {}
                }
            }
            for (_, reply) in self.pending_reload_replies.drain(..) {
                let _ = reply.send(ControlReply::err("Wrenn is shutting down"));
            }
            if !self.loading {
                let snapshot = self.persisted_playback();
                let _ = backend.lib_tx.send(LibraryCommand::SavePlayback(snapshot));
            }
            self.persist_dirty = false;
            self.persist_due_at = None;
            backend.shutdown_and_join(QUIT_JOIN_TIMEOUT);
        }
        // Drop any standalone control receiver so in-flight requests wake before joining the
        // control listener thread, then stop `wrenn-control` and remove the socket file.
        self.control_bg_rx = None;
        if let Some(mut server) = self.control_server.take() {
            server.shutdown_and_join();
        }
        // Dropping `MediaControls` detaches from MPRIS and releases the bus name cleanly.
        self.media_controls = None;
        // Dropping `MpvPlayer` wakes and joins the `wrenn-mpv` thread cleanly.
        self.player = None;
    }

    // ---- Cover image cache -----------------------------------------------------------------

    /// Releases cached off-screen cover handles when the window rests or under memory pressure.
    /// Elements still mounted on screen keep their own `Pixels` alive and `ImageCache` reuses them
    /// in O(1) without re-decoding on the next frame.
    pub fn trim_cover_cache(&mut self) {
        self.covers.borrow_mut().clear();
    }

    /// Lazily loads a cover thumbnail (`covers_dir/<hash>.jpg`) scaled to the displayed device
    /// pixel size (`<= 256 px`, no extra mipmaps, CPU pixels released after GPU upload) with
    /// bounded LRU eviction. Returns `None` when no file is available so the cover component falls
    /// back to a gradient.
    pub fn cover_image(&self, cover_id: Option<&CoverId>, size: f32) -> Option<Image> {
        let cover_id = cover_id?;
        let dir = self.covers_dir.as_ref()?;
        let cache = self.cache.as_ref()?;

        let scale = self.ui_scale.get().clamp(1.0, 4.0);
        let bucket_px = ((size * scale).ceil() as u32).clamp(32, 256) as u16;
        let key = (cover_id.clone(), bucket_px);
        let tick = self.cover_tick.get().wrapping_add(1);
        self.cover_tick.set(tick);

        {
            let mut covers = self.covers.borrow_mut();
            if let Some((img, last_used)) = covers.get_mut(&key) {
                *last_used = tick;
                return Some(img.clone());
            }
        }

        let path = dir.join(format!("{}.jpg", cover_id.as_str()));
        let img = cache.file_scaled_with_limits(&path, f32::from(bucket_px), 1.0, COVER_LIMITS);

        let mut covers = self.covers.borrow_mut();
        let area = |side: u16| usize::from(side).pow(2);
        let mut pixels =
            covers.keys().map(|&(_, side)| area(side)).sum::<usize>() + area(bucket_px);
        while (covers.len() >= COVER_BUDGET || pixels > COVER_PIXEL_BUDGET)
            && let Some(oldest_key) = covers
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone())
        {
            pixels -= area(oldest_key.1);
            covers.remove(&oldest_key);
        }
        covers.insert(key, (img.clone(), tick));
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

/// Formats a file size the way file managers do, such as "4.1 MB".
pub fn format_size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// "1 day", "30 days"
pub fn format_days(days: u32) -> String {
    match days {
        1 => "1 day".to_owned(),
        n => format!("{n} days"),
    }
}

fn format_import_toast(report: &ImportReport) -> String {
    let matched = report.matched_by.total();
    let song_word = if matched == 1 { "song" } else { "songs" };
    if report.missing > 0 {
        format!(
            "Imported {}: {} {}, {} missing",
            report.name, matched, song_word, report.missing
        )
    } else {
        format!("Imported {}: {} {}", report.name, matched, song_word)
    }
}

fn sanitize_export_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "playlist".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn resolve_export_path(path: PathBuf, filter_index: Option<usize>) -> PathBuf {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match (ext.as_deref(), filter_index) {
        // Switching the native save filter to M3U8 while keeping the pre-filled `.wrenn` suffix
        // should still produce an `.m3u8` file.
        (Some("wrenn"), Some(1)) => path.with_extension("m3u8"),
        (Some("wrenn" | "m3u" | "m3u8"), _) => path,
        (_, Some(1)) => {
            let mut os = path.into_os_string();
            os.push(".m3u8");
            PathBuf::from(os)
        }
        _ => {
            let mut os = path.into_os_string();
            os.push(".wrenn");
            PathBuf::from(os)
        }
    }
}
