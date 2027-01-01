//! Background library/scanner worker and lazy libmpv player initialization.
//!
//! Background threads push [`BgEvent`]s onto an `mpsc` channel and invoke Rune's [`Waker`] so
//! `AppSpec::poll` drains them on the UI thread with zero polling when idle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rune::Waker;
use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent, measure_loudness};
use wrenn_core::{
    Album, AlbumId, Artist, CoverChange, CoverColors, CoverFit, CoverId, CoverRemoval,
    CoverRestoration, CoverSource, ImportReport, Library, NewPlaylistEntry, Playlist,
    PlaylistEntry, PlaylistId, PreviousCover, PreviousCoverId, PreviousCovers, ScanReport,
    SearchIndex, SongRename, Track, TrackId, cover_colors, delete_all_previous_covers,
    delete_expired_previous_covers, delete_previous_cover, ensure_previous_cover_thumbnails,
    export_playlist_file, file_title, fold_for_search, format_duration, import_playlist_file,
    preview_cover_removal, preview_cover_restoration, remove_track_cover, rename_song,
    restore_cover, scan_cancellable, set_track_cover, song_picture, undo_song_rename, unix_now,
};
use wrenn_platform::{Config as MediaControlsConfig, ControlEvent, MediaControls};

use crate::APP_ICON_PNG;
use crate::paths::DataPaths;
use crate::persistence::{PersistedPlayback, load_playback_state, save_playback_state};
use crate::settings::{SettingChange, Settings};
use crate::window::WindowState;

/// Minimum interval between `ScanProgress` UI wakeups so large scans keep the UI responsive.
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(50);

/// How often previous covers that are due are deleted while the app stays open.
const CLEANUP_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// How often the idle worker looks whether a cleanup is due. Waiting a whole day at once wouldn't
/// count the time the computer sleeps.
const CLEANUP_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Pre-indexed library payload built off the UI thread so applying a 50k-track library snapshot
/// on the UI thread is O(1) without causing a frame hitch.
pub struct PreparedLibrary {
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
    pub search_index: SearchIndex,
}

impl PreparedLibrary {
    /// Builds all lookup maps, cached keys/durations, and search indices for a library snapshot.
    pub fn build(
        tracks: Vec<Track>,
        albums: Vec<Album>,
        artists: Vec<Artist>,
        playlists: Vec<Playlist>,
        playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    ) -> Self {
        let search_index = SearchIndex::new(&tracks);
        let mut track_keys = Vec::with_capacity(tracks.len());
        let mut track_durations = Vec::with_capacity(tracks.len());
        let mut track_index = HashMap::with_capacity(tracks.len());
        for (i, t) in tracks.iter().enumerate() {
            track_keys.push(format!("t{}", t.id.0));
            track_durations.push(format_duration(t.duration_ms));
            track_index.insert(t.id, i);
        }

        let mut album_index = HashMap::with_capacity(albums.len());
        let mut album_lookup: HashMap<(&str, &str), AlbumId> = HashMap::with_capacity(albums.len());
        for (i, a) in albums.iter().enumerate() {
            album_index.insert(a.id, i);
            album_lookup.insert((a.title.as_str(), a.album_artist.as_str()), a.id);
        }

        let mut artist_keys = Vec::with_capacity(artists.len());
        let mut artist_search_keys = Vec::with_capacity(artists.len());
        for (i, a) in artists.iter().enumerate() {
            artist_keys.push(format!("ar{i}"));
            artist_search_keys.push(fold_for_search(&a.name));
        }

        let mut track_album = HashMap::with_capacity(tracks.len());
        let mut album_tracks: HashMap<AlbumId, Vec<usize>> = HashMap::with_capacity(albums.len());
        let mut artist_tracks: HashMap<String, Vec<usize>> = HashMap::with_capacity(artists.len());

        for (i, tr) in tracks.iter().enumerate() {
            if let Some(&aid) = album_lookup.get(&(tr.album.as_str(), tr.album_artist.as_str())) {
                track_album.insert(tr.id, aid);
                album_tracks.entry(aid).or_default().push(i);
            }
            if let Some(list) = artist_tracks.get_mut(&tr.artist) {
                list.push(i);
            } else {
                artist_tracks.insert(tr.artist.clone(), vec![i]);
            }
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

        Self {
            tracks,
            track_keys,
            track_durations,
            track_index,
            track_album,
            albums,
            album_index,
            album_tracks,
            artists,
            artist_keys,
            artist_search_keys,
            artist_tracks,
            playlists,
            playlist_entries,
            search_index,
        }
    }
}

/// Complete pre-indexed library snapshot loaded from SQLite on the background worker thread.
pub struct LibrarySnapshot {
    pub prepared: PreparedLibrary,
    pub folders: Vec<PathBuf>,
    pub previous_covers: PreviousCovers,
}

/// Lightweight playlists-only snapshot used after playlist CRUD or import so large track libraries
/// are never reloaded from SQLite when only playlists changed.
pub struct PlaylistsSnapshot {
    pub playlists: Vec<Playlist>,
    pub playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
}

/// A change that the toast about it can undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    Cover(PreviousCoverId),
    Rename(SongRename),
}

/// A decoded cover image shared between the dialog and the worker that saves it.
#[derive(Clone)]
pub struct SharedCover(pub Arc<CoverSource>);

impl PartialEq for SharedCover {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for SharedCover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.0.dimensions();
        write!(f, "SharedCover({w}x{h})")
    }
}

/// Longest side of the preview shown in the "Set cover" dialog.
const COVER_PREVIEW_SIDE: u32 = 1024;

/// An image picked as a cover, decoded, with a smaller RGBA copy for the dialog's preview.
pub struct LoadedCover {
    pub source: SharedCover,
    pub preview: (u32, u32, Vec<u8>),
}

impl LoadedCover {
    pub fn open(path: &Path) -> Result<Self, String> {
        let source = CoverSource::open(path).map_err(|err| err.to_string())?;
        Ok(Self::new(source))
    }

    pub fn new(source: CoverSource) -> Self {
        Self {
            preview: source.preview_rgba(COVER_PREVIEW_SIDE),
            source: SharedCover(Arc::new(source)),
        }
    }
}

/// Messages delivered from background threads (`wrenn-library`, `wrenn-mpv`, `wrenn-audio-init`,
/// `wrenn-media-init`, and the OS media controls service) to `AppSpec::poll` on the UI thread.
pub enum BgEvent {
    LibraryLoaded {
        snapshot: LibrarySnapshot,
        persisted: PersistedPlayback,
        settings: Settings,
        song_volumes: HashMap<PathBuf, u8>,
    },
    LibraryError(String),
    ScanStarted,
    ScanProgress {
        scanned: usize,
        total: usize,
    },
    ScanFinished {
        /// `None` when the incremental scan found zero added, updated, or removed tracks.
        snapshot: Option<LibrarySnapshot>,
        report: ScanReport,
        /// Highest playlist mutation sequence applied on `wrenn-library` when this event was built.
        playlist_seq: u64,
    },
    FoldersUpdated {
        snapshot: LibrarySnapshot,
        playlist_seq: u64,
    },
    /// A song's cover was changed in its file, or Wrenn was told the library changed.
    TracksUpdated {
        snapshot: LibrarySnapshot,
        playlist_seq: u64,
        toast: Option<String>,
        /// The change the toast is about, if it can be undone.
        undo: Option<Undo>,
    },
    /// Saving, removing or restoring a cover failed; the song is unchanged.
    CoverFailed(String),
    /// A song and its file have a new name. Sent before the reloaded library, which takes longer,
    /// because the player must know at once.
    SongRenamed(SongRename),
    /// Renaming a song failed, or wasn't needed. The song is unchanged.
    SongNotRenamed {
        track: TrackId,
        /// The name that didn't work, and why.
        failed: Option<(String, String)>,
    },
    /// Previous covers were deleted.
    PreviousCoversUpdated(PreviousCovers),
    /// An image picked as a new cover was decoded, or couldn't be.
    CoverLoaded {
        request: u64,
        track: TrackId,
        result: Result<LoadedCover, String>,
    },
    /// What removing a song's cover would leave.
    CoverRemovalReady {
        request: u64,
        track: TrackId,
        result: Result<CoverRemoval, String>,
    },
    /// What restoring a song's previous cover would change.
    CoverRestorationReady {
        request: u64,
        id: PreviousCoverId,
        result: Result<CoverRestoration, String>,
    },
    PlaylistsUpdated {
        playlists: PlaylistsSnapshot,
        open_playlist: Option<PlaylistId>,
        toast: Option<String>,
        playlist_seq: u64,
    },
    PlaylistImported {
        playlists: PlaylistsSnapshot,
        report: ImportReport,
        playlist_seq: u64,
    },
    PlaylistExported {
        path: PathBuf,
    },
    /// The colors of a cover. `None` if it is black and white, or can't be read.
    CoverColors {
        cover: CoverId,
        colors: Option<CoverColors>,
    },
    /// A song's cover at its full size, or `side` pixels if that is smaller. `None` if it can't be
    /// read.
    Picture {
        cover: CoverId,
        side: u32,
        picture: Option<(u32, u32, Vec<u8>)>,
    },
    /// How loud each part of a song is. `None` if it couldn't be measured.
    Loudness {
        track: TrackId,
        parts: Option<Vec<u8>>,
    },
    PlayerReady(Box<dyn Player>),
    PlayerInitFailed(String),
    Player(PlayerEvent),
    MediaControlsReady(MediaControls),
    MediaControl(ControlEvent),
    Control {
        request: wrenn_cli::control::ControlCommand,
        reply: Sender<wrenn_cli::control::ControlReply>,
    },
}

/// Commands sent from the UI thread to the `wrenn-library` background worker.
pub enum LibraryCommand {
    AddFolders(Vec<PathBuf>),
    RemoveFolder(PathBuf),
    Rescan,
    SavePlayback(PersistedPlayback),
    SaveWindow(WindowState),
    /// `None` when the song goes back to the volume of the others.
    SaveSongVolume {
        path: PathBuf,
        volume: Option<u8>,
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
    ImportPlaylist {
        seq: u64,
        path: PathBuf,
    },
    ExportPlaylist {
        id: PlaylistId,
        path: PathBuf,
    },
    ReloadPlaylists,
    /// Reloads everything from SQLite after another process changed tracks.
    ReloadLibrary,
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
    SaveLoudness {
        track: TrackId,
        parts: Vec<u8>,
    },
    Shutdown,
}

/// Controls how (or whether) `setup` spawns the `MpvPlayer` audio backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioBackendMode {
    /// Real desktop audio output (default PipeWire/PulseAudio).
    System,
    /// Headless libmpv with `ao=null` (for headless integration tests).
    Null,
    /// Do not initialize libmpv (for pure UI/library tests and scenes).
    Disabled,
}

/// Runtime backend configuration stored in `State` until `AppSpec::setup` starts the workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendConfig {
    pub paths: DataPaths,
    pub audio: AudioBackendMode,
    /// Whether to register system media controls (MPRIS on Linux). Always `false` in headless,
    /// scene, and test runs so tests never touch the user's real session bus.
    pub media_controls: bool,
}

/// Live handles held by `State` once `AppSpec::setup` has started the library worker.
///
/// `wrenn-audio-init` (libmpv) is started lazily on first playback demand, and `wrenn-media-init`
/// (MPRIS) is deferred until `AppSpec::poll` runs after the first frame, so startup frame 1 never
/// competes with audio or D-Bus initialization.
pub struct BackendHandles {
    pub bg_rx: Receiver<BgEvent>,
    pub lib_tx: Sender<LibraryCommand>,
    paths: DataPaths,
    /// Stops the measurement that is running.
    cancel_loudness: Arc<AtomicBool>,
    cancel_scan: Arc<AtomicBool>,
    worker_done_rx: Receiver<()>,
    worker_handle: Option<JoinHandle<()>>,
    bg_tx: Sender<BgEvent>,
    waker: Waker,
    audio_mode: AudioBackendMode,
    audio_started: bool,
    media_controls: bool,
    media_started: bool,
}

impl BackendHandles {
    /// Returns a clone of the outbound background event sender (used by `wrenn-control`).
    pub fn bg_tx(&self) -> Sender<BgEvent> {
        self.bg_tx.clone()
    }

    /// Decodes a picked image on its own thread, so a large one never blocks the UI or a scan.
    pub fn load_cover(&self, request: u64, track: TrackId, path: PathBuf) {
        self.spawn_cover_task(move || BgEvent::CoverLoaded {
            request,
            track,
            result: LoadedCover::open(&path),
        });
    }

    /// Reads a song off the UI thread to find out what removing its cover would leave.
    pub fn preview_cover_removal(
        &self,
        request: u64,
        track: TrackId,
        path: PathBuf,
        covers_dir: PathBuf,
    ) {
        self.spawn_cover_task(move || BgEvent::CoverRemovalReady {
            request,
            track,
            result: preview_cover_removal(&path, &covers_dir).map_err(|err| err.to_string()),
        });
    }

    /// Reads a song off the UI thread to find out what restoring its previous cover would change.
    pub fn preview_cover_restoration(
        &self,
        request: u64,
        previous: PreviousCover,
        covers_dir: PathBuf,
    ) {
        self.spawn_cover_task(move || BgEvent::CoverRestorationReady {
            request,
            id: previous.id,
            result: preview_cover_restoration(&previous, &covers_dir)
                .map_err(|err| err.to_string()),
        });
    }

    /// Finds the colors of a cover's thumbnail.
    pub fn read_cover_colors(&self, cover: CoverId) {
        let path = self.paths.cover_path(&cover);
        self.spawn_cover_task(move || BgEvent::CoverColors {
            colors: cover_colors(&path),
            cover,
        });
    }

    /// Reads the cover of the song at `path` for the big view, no larger than `side` pixels.
    pub fn read_picture(&self, cover: CoverId, path: PathBuf, side: u32) {
        self.spawn_cover_task(move || BgEvent::Picture {
            picture: song_picture(&path)
                .ok()
                .map(|source| source.picture_rgba(side)),
            cover,
            side,
        });
    }

    /// Looks up how loud a song is along the way, or measures it if it never was. Only one song can
    /// be measured at a time: wait for its [`BgEvent::Loudness`], also after
    /// [`Self::cancel_loudness`].
    pub fn load_loudness(&mut self, track: TrackId, path: PathBuf) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_loudness = Arc::clone(&cancel);
        let bg_tx = self.bg_tx.clone();
        let waker = self.waker.clone();
        let lib_tx = self.lib_tx.clone();
        let paths = self.paths.clone();
        let may_measure = self.audio_mode != AudioBackendMode::Disabled;
        let spawned = thread::Builder::new()
            .name("wrenn-loudness".to_owned())
            .spawn(move || {
                // Not through `wrenn-library`, which may be busy with a long scan.
                let known = Library::peek(&paths.db_path, |lib| lib.loudness(track))
                    .and_then(|known| known.ok().flatten());
                let parts = known.or_else(|| {
                    let parts = may_measure
                        .then(|| measure_loudness(&path, &paths.loudness_scratch(), &cancel))
                        .flatten()?;
                    let _ = lib_tx.send(LibraryCommand::SaveLoudness {
                        track,
                        parts: parts.clone(),
                    });
                    Some(parts)
                });
                send_event(&bg_tx, &waker, BgEvent::Loudness { track, parts });
            });
        if spawned.is_err() {
            let _ = self.bg_tx.send(BgEvent::Loudness { track, parts: None });
        }
    }

    pub fn cancel_loudness(&self) {
        self.cancel_loudness.store(true, Ordering::Relaxed);
    }

    fn spawn_cover_task(&self, task: impl FnOnce() -> BgEvent + Send + 'static) {
        let bg_tx = self.bg_tx.clone();
        let waker = self.waker.clone();
        let _ = thread::Builder::new()
            .name("wrenn-cover".to_owned())
            .spawn(move || send_event(&bg_tx, &waker, task()));
    }

    /// Lazily spawns `wrenn-audio-init` (libmpv) off the UI thread on first playback demand.
    pub fn ensure_audio_started(&mut self, initial_volume: u8) {
        if self.audio_started || self.audio_mode == AudioBackendMode::Disabled {
            return;
        }
        self.audio_started = true;
        let audio_bg_tx = self.bg_tx.clone();
        let audio_waker = self.waker.clone();
        let audio_output = match self.audio_mode {
            AudioBackendMode::System => None,
            AudioBackendMode::Null => Some("null".to_owned()),
            AudioBackendMode::Disabled => unreachable!(),
        };
        let _ = thread::Builder::new()
            .name("wrenn-audio-init".to_owned())
            .spawn(move || {
                let event_tx = audio_bg_tx.clone();
                let event_waker = audio_waker.clone();
                let mpv_cfg = MpvConfig {
                    audio_output,
                    initial_volume: initial_volume.min(100),
                    ..MpvConfig::default()
                };
                match MpvPlayer::new(
                    mpv_cfg,
                    Box::new(move |ev| {
                        let _ = event_tx.send(BgEvent::Player(ev));
                        event_waker();
                    }),
                ) {
                    Ok(player) => {
                        let _ = audio_bg_tx.send(BgEvent::PlayerReady(Box::new(player)));
                        audio_waker();
                    }
                    Err(err) => {
                        let _ = audio_bg_tx.send(BgEvent::PlayerInitFailed(err.to_string()));
                        audio_waker();
                    }
                }
            });
    }

    /// Lazily spawns `wrenn-media-init` (MPRIS / OS media controls) off the UI thread on the first
    /// `AppSpec::poll` after frame 1. On Windows, `window` is the handle of the window, and nothing
    /// starts before there is one.
    pub fn ensure_media_controls_started(&mut self, window: Option<isize>) {
        if self.media_started || !self.media_controls || (cfg!(windows) && window.is_none()) {
            return;
        }
        self.media_started = true;
        let icon = self.paths.covers_dir.with_file_name("media-icon.png");
        let media_bg_tx = self.bg_tx.clone();
        let media_waker = self.waker.clone();
        let _ = thread::Builder::new()
            .name("wrenn-media-init".to_owned())
            .spawn(move || {
                let event_tx = media_bg_tx.clone();
                let event_waker = media_waker.clone();
                let fallback_cover = cfg!(windows).then_some(icon).filter(|icon| {
                    icon.parent()
                        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
                        && std::fs::write(icon, APP_ICON_PNG).is_ok()
                });
                let config = MediaControlsConfig {
                    window,
                    fallback_cover,
                    ..MediaControlsConfig::default()
                };
                match MediaControls::new(config, move |ev| {
                    let _ = event_tx.send(BgEvent::MediaControl(ev));
                    event_waker();
                }) {
                    Ok(controls) => {
                        send_event(
                            &media_bg_tx,
                            &media_waker,
                            BgEvent::MediaControlsReady(controls),
                        );
                    }
                    Err(err) => {
                        eprintln!("wrenn: system media controls unavailable: {err}");
                    }
                }
            });
    }

    /// Signals any in-progress scan to stop promptly, queues [`LibraryCommand::Shutdown`] behind
    /// all previously sent commands (FIFO), and joins `wrenn-library` up to `timeout` so pending
    /// saves, playlist edits, and exports finish without hanging quit.
    pub fn shutdown_and_join(mut self, timeout: Duration) {
        self.cancel_scan.store(true, Ordering::Relaxed);
        self.cancel_loudness();
        let _ = self.lib_tx.send(LibraryCommand::Shutdown);
        match self.worker_done_rx.recv_timeout(timeout) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(handle) = self.worker_handle.take() {
                    let _ = handle.join();
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                eprintln!(
                    "wrenn: library worker did not exit within {} ms on quit",
                    timeout.as_millis()
                );
            }
        }
    }
}

/// Spawns the `wrenn-library` loader/scanner thread immediately off the UI thread while keeping
/// audio (`libmpv`) and OS media controls (`MPRIS`) deferred until needed / `AppSpec::poll`.
pub fn spawn_backend(config: BackendConfig, waker: Waker) -> BackendHandles {
    let (bg_tx, bg_rx) = mpsc::channel();
    let (lib_tx, lib_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let cancel_scan = Arc::new(AtomicBool::new(false));

    // 1. Background library loader & incremental scanner thread.
    let lib_bg_tx = bg_tx.clone();
    let lib_waker = waker.clone();
    let lib_paths = config.paths.clone();
    let lib_cancel = Arc::clone(&cancel_scan);
    let worker_handle = thread::Builder::new()
        .name("wrenn-library".to_owned())
        .spawn(move || {
            let _done_signal = done_tx;
            run_library_worker(lib_paths, lib_rx, lib_bg_tx, lib_waker, lib_cancel);
        })
        .ok();

    BackendHandles {
        bg_rx,
        lib_tx,
        paths: config.paths,
        cancel_loudness: Arc::new(AtomicBool::new(false)),
        cancel_scan,
        worker_done_rx: done_rx,
        worker_handle,
        bg_tx,
        waker,
        audio_mode: config.audio,
        audio_started: false,
        media_controls: config.media_controls,
        media_started: false,
    }
}

fn send_event(tx: &Sender<BgEvent>, waker: &Waker, ev: BgEvent) {
    let _ = tx.send(ev);
    waker();
}

fn load_playlists_snapshot(lib: &Library) -> wrenn_core::Result<PlaylistsSnapshot> {
    let playlists = lib.playlists()?;
    let mut playlist_entries = HashMap::with_capacity(playlists.len());
    for pl in &playlists {
        playlist_entries.insert(pl.id, lib.playlist_entries(pl.id)?);
    }
    Ok(PlaylistsSnapshot {
        playlists,
        playlist_entries,
    })
}

fn load_snapshot(lib: &Library) -> wrenn_core::Result<LibrarySnapshot> {
    let tracks = lib.all_tracks()?;
    let albums = lib.albums()?;
    let artists = lib.artists()?;
    let pl = load_playlists_snapshot(lib)?;
    let folders = lib.music_folders()?;
    let prepared =
        PreparedLibrary::build(tracks, albums, artists, pl.playlists, pl.playlist_entries);
    Ok(LibrarySnapshot {
        prepared,
        folders,
        previous_covers: lib.previous_covers()?,
    })
}

#[allow(clippy::too_many_arguments)]
fn run_scan(
    roots: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    cancel: &AtomicBool,
    playlist_seq: u64,
) {
    if roots.is_empty() || cancel.load(Ordering::Relaxed) {
        return;
    }
    send_event(bg_tx, waker, BgEvent::ScanStarted);
    let mut last_emit: Option<Instant> = None;
    let scan_res = scan_cancellable(roots, lib, covers_dir, cancel, |progress| {
        let is_boundary = progress.scanned <= 1 || progress.scanned >= progress.total;
        let due = last_emit.is_none_or(|t| t.elapsed() >= PROGRESS_EMIT_INTERVAL);
        if is_boundary || due {
            last_emit = Some(Instant::now());
            send_event(
                bg_tx,
                waker,
                BgEvent::ScanProgress {
                    scanned: progress.scanned,
                    total: progress.total,
                },
            );
        }
    });

    match scan_res {
        Ok(report) => {
            if report.cancelled {
                return;
            }
            if report.added == 0 && report.updated == 0 && report.removed == 0 {
                send_event(
                    bg_tx,
                    waker,
                    BgEvent::ScanFinished {
                        snapshot: None,
                        report,
                        playlist_seq,
                    },
                );
                return;
            }
            match load_snapshot(lib) {
                Ok(snapshot) => {
                    send_event(
                        bg_tx,
                        waker,
                        BgEvent::ScanFinished {
                            snapshot: Some(snapshot),
                            report,
                            playlist_seq,
                        },
                    );
                }
                Err(err) => {
                    send_event(
                        bg_tx,
                        waker,
                        BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
                    );
                }
            }
        }
        Err(err) => {
            send_event(
                bg_tx,
                waker,
                BgEvent::LibraryError(format!("Scan failed: {err}")),
            );
        }
    }
}

fn run_library_worker(
    paths: DataPaths,
    lib_rx: Receiver<LibraryCommand>,
    bg_tx: Sender<BgEvent>,
    waker: Waker,
    cancel: Arc<AtomicBool>,
) {
    let mut lib = match Library::open(&paths.db_path) {
        Ok(lib) => lib,
        Err(err) => {
            send_event(
                &bg_tx,
                &waker,
                BgEvent::LibraryError(format!("Couldn't open library: {err}")),
            );
            return;
        }
    };

    let mut applied_playlist_seq: u64 = 0;

    let initial_folders = match load_snapshot(&lib) {
        Ok(snapshot) => {
            let folders = snapshot.folders.clone();
            let persisted = load_playback_state(&lib);
            send_event(
                &bg_tx,
                &waker,
                BgEvent::LibraryLoaded {
                    snapshot,
                    persisted,
                    settings: Settings::load(&lib),
                    song_volumes: lib.song_volumes().unwrap_or_default(),
                },
            );
            folders
        }
        Err(err) => {
            send_event(
                &bg_tx,
                &waker,
                BgEvent::LibraryError(format!("Couldn't read library: {err}")),
            );
            Vec::new()
        }
    };

    if let Ok(covers) = lib.previous_covers() {
        ensure_previous_cover_thumbnails(&covers, &paths);
    }
    clean_up_previous_covers(&mut lib, &paths, &bg_tx, &waker);
    let mut last_cleanup = unix_now();

    if !initial_folders.is_empty() && !cancel.load(Ordering::Relaxed) {
        run_scan(
            &initial_folders,
            &mut lib,
            &paths.covers_dir,
            &bg_tx,
            &waker,
            &cancel,
            applied_playlist_seq,
        );
    }

    loop {
        // Wall clock time, in either direction: the clock can be set back too.
        if (unix_now() - last_cleanup).abs() >= CLEANUP_INTERVAL_SECS {
            clean_up_previous_covers(&mut lib, &paths, &bg_tx, &waker);
            last_cleanup = unix_now();
        }
        let cmd = match lib_rx.recv_timeout(CLEANUP_CHECK_INTERVAL) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match cmd {
            LibraryCommand::AddFolders(new_folders) => {
                let mut added_any = false;
                for dir in &new_folders {
                    match lib.add_folder(dir) {
                        Ok(true) => added_any = true,
                        Ok(false) => {}
                        Err(err) => {
                            send_event(
                                &bg_tx,
                                &waker,
                                BgEvent::LibraryError(format!("Couldn't add folder: {err}")),
                            );
                        }
                    }
                }
                if !cancel.load(Ordering::Relaxed)
                    && let Ok(snapshot) = load_snapshot(&lib)
                {
                    let folders = snapshot.folders.clone();
                    if added_any {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::FoldersUpdated {
                                snapshot,
                                playlist_seq: applied_playlist_seq,
                            },
                        );
                    }
                    run_scan(
                        &folders,
                        &mut lib,
                        &paths.covers_dir,
                        &bg_tx,
                        &waker,
                        &cancel,
                        applied_playlist_seq,
                    );
                }
            }
            LibraryCommand::RemoveFolder(dir) => match lib.remove_folder(&dir) {
                Ok(_) => {
                    if !cancel.load(Ordering::Relaxed) {
                        match load_snapshot(&lib) {
                            Ok(snapshot) => {
                                send_event(
                                    &bg_tx,
                                    &waker,
                                    BgEvent::FoldersUpdated {
                                        snapshot,
                                        playlist_seq: applied_playlist_seq,
                                    },
                                );
                            }
                            Err(err) => {
                                send_event(
                                    &bg_tx,
                                    &waker,
                                    BgEvent::LibraryError(format!(
                                        "Couldn't reload library: {err}"
                                    )),
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't remove folder: {err}")),
                    );
                }
            },
            LibraryCommand::Rescan => {
                if !cancel.load(Ordering::Relaxed) {
                    match lib.music_folders() {
                        Ok(folders) => run_scan(
                            &folders,
                            &mut lib,
                            &paths.covers_dir,
                            &bg_tx,
                            &waker,
                            &cancel,
                            applied_playlist_seq,
                        ),
                        Err(err) => {
                            send_event(
                                &bg_tx,
                                &waker,
                                BgEvent::LibraryError(format!("Couldn't read folders: {err}")),
                            );
                        }
                    }
                }
            }
            LibraryCommand::SavePlayback(pb) => {
                let _ = save_playback_state(&mut lib, &pb);
            }
            LibraryCommand::SaveSongVolume { path, volume } => {
                if let Err(err) = lib.set_song_volume(&path, volume) {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't save the song's volume: {err}")),
                    );
                }
            }
            LibraryCommand::SaveWindow(window) => {
                let _ = window.save(&mut lib);
            }
            LibraryCommand::SaveLoudness { track, parts } => {
                // If this fails, the song is measured again the next time it plays.
                let _ = lib.set_loudness(track, &parts);
            }
            LibraryCommand::CreatePlaylist {
                seq,
                name,
                entries,
                open_after,
                toast,
            } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.create_playlist(&name).and_then(|pl| {
                    if !entries.is_empty() {
                        lib.set_playlist_entries(pl.id, &entries)?;
                    }
                    Ok(pl)
                }) {
                    Ok(pl) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        open_after.then_some(pl.id),
                        toast,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't create playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::RenamePlaylist { seq, id, name } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.rename_playlist(id, &name) {
                    Ok(()) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        None,
                        None,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't rename playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::DeletePlaylist { seq, id } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.delete_playlist(id) {
                    Ok(()) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        None,
                        None,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't delete playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::AppendPlaylistEntries {
                seq,
                id,
                entries,
                toast,
            } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.append_playlist_entries(id, &entries) {
                    Ok(()) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        None,
                        toast,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't add to playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::RemovePlaylistEntry { seq, id, position } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.remove_playlist_entry(id, position) {
                    Ok(()) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        None,
                        None,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't remove from playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::MovePlaylistEntry { seq, id, from, to } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match lib.move_playlist_entry(id, from, to) {
                    Ok(()) => emit_playlists_updated(
                        &lib,
                        &bg_tx,
                        &waker,
                        None,
                        None,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't reorder playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::ImportPlaylist { seq, path } => {
                applied_playlist_seq = applied_playlist_seq.max(seq);
                match import_playlist_file(&mut lib, &path) {
                    Ok(report) => match load_playlists_snapshot(&lib) {
                        Ok(playlists) => {
                            send_event(
                                &bg_tx,
                                &waker,
                                BgEvent::PlaylistImported {
                                    playlists,
                                    report,
                                    playlist_seq: applied_playlist_seq,
                                },
                            );
                        }
                        Err(err) => {
                            send_event(
                                &bg_tx,
                                &waker,
                                BgEvent::LibraryError(format!("Couldn't reload playlists: {err}")),
                            );
                        }
                    },
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't import playlist: {err}")),
                        );
                        emit_playlists_updated(
                            &lib,
                            &bg_tx,
                            &waker,
                            None,
                            None,
                            applied_playlist_seq,
                        );
                    }
                }
            }
            LibraryCommand::ExportPlaylist { id, path } => {
                match export_playlist_file(&lib, id, &path) {
                    Ok(()) => {
                        send_event(&bg_tx, &waker, BgEvent::PlaylistExported { path });
                    }
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't export playlist: {err}")),
                        );
                    }
                }
            }
            LibraryCommand::ReloadPlaylists => {
                emit_playlists_updated(&lib, &bg_tx, &waker, None, None, applied_playlist_seq);
            }
            LibraryCommand::ReloadLibrary => {
                emit_tracks_updated(
                    &lib,
                    &bg_tx,
                    &waker,
                    &cancel,
                    None,
                    None,
                    applied_playlist_seq,
                );
            }
            LibraryCommand::SetCover { track, source, fit } => {
                let result = source
                    .0
                    .prepare(fit)
                    .and_then(|data| set_track_cover(&mut lib, &paths, track, &data));
                emit_cover_changed(
                    &lib,
                    &bg_tx,
                    &waker,
                    &cancel,
                    result,
                    ("Cover saved", "Couldn't save cover"),
                    applied_playlist_seq,
                );
            }
            LibraryCommand::RemoveCover(track) => {
                let result = remove_track_cover(&mut lib, &paths, track);
                emit_cover_changed(
                    &lib,
                    &bg_tx,
                    &waker,
                    &cancel,
                    result,
                    ("Cover removed", "Couldn't remove cover"),
                    applied_playlist_seq,
                );
            }
            LibraryCommand::RestoreCover { id, overwrite } => {
                let result = restore_cover(&mut lib, &paths, id, overwrite);
                emit_cover_changed(
                    &lib,
                    &bg_tx,
                    &waker,
                    &cancel,
                    result,
                    ("Cover restored", "Couldn't restore cover"),
                    applied_playlist_seq,
                );
            }
            LibraryCommand::DeletePreviousCover(id) => {
                let result = delete_previous_cover(&mut lib, &paths, id);
                emit_previous_covers_deleted(&lib, &bg_tx, &waker, result);
            }
            LibraryCommand::DeleteAllPreviousCovers => {
                let result = delete_all_previous_covers(&mut lib, &paths).map(|_| ());
                emit_previous_covers_deleted(&lib, &bg_tx, &waker, result);
            }
            LibraryCommand::RenameSong { track, name } => {
                match rename_song(&mut lib, &paths, track, &name) {
                    Ok(Some(rename)) => emit_song_renamed(
                        &lib,
                        &bg_tx,
                        &waker,
                        &cancel,
                        rename,
                        applied_playlist_seq,
                    ),
                    Ok(None) => {
                        let ev = BgEvent::SongNotRenamed {
                            track,
                            failed: None,
                        };
                        send_event(&bg_tx, &waker, ev);
                    }
                    Err(err) => {
                        let ev = BgEvent::SongNotRenamed {
                            track,
                            failed: Some((name, err.to_string())),
                        };
                        send_event(&bg_tx, &waker, ev);
                    }
                }
            }
            LibraryCommand::UndoRename(rename) => {
                match undo_song_rename(&mut lib, &paths, &rename) {
                    Ok(undone) => emit_song_renamed(
                        &lib,
                        &bg_tx,
                        &waker,
                        &cancel,
                        undone,
                        applied_playlist_seq,
                    ),
                    Err(err) => {
                        let ev = BgEvent::SongNotRenamed {
                            track: rename.track,
                            failed: Some((file_title(&rename.from), err.to_string())),
                        };
                        send_event(&bg_tx, &waker, ev);
                    }
                }
            }
            LibraryCommand::SaveSetting(change) => {
                if let Err(err) = change.save(&mut lib) {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't save settings: {err}")),
                    );
                }
            }
            LibraryCommand::Shutdown => break,
        }
    }
}

/// Deletes previous covers that are due. A failure isn't shown, because the next cleanup retries.
fn clean_up_previous_covers(
    lib: &mut Library,
    paths: &DataPaths,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
) {
    if delete_expired_previous_covers(lib, paths, unix_now()).is_ok_and(|deleted| deleted > 0)
        && let Ok(covers) = lib.previous_covers()
    {
        send_event(bg_tx, waker, BgEvent::PreviousCoversUpdated(covers));
    }
}

/// Reports a finished cover change, given its success message and what to put before an error.
fn emit_cover_changed(
    lib: &Library,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    cancel: &AtomicBool,
    result: wrenn_core::Result<CoverChange>,
    (done, failed): (&str, &str),
    playlist_seq: u64,
) {
    match result {
        Ok(change) => emit_tracks_updated(
            lib,
            bg_tx,
            waker,
            cancel,
            Some(done),
            change.undo.map(Undo::Cover),
            playlist_seq,
        ),
        Err(err) => send_event(
            bg_tx,
            waker,
            BgEvent::CoverFailed(format!("{failed}: {err}")),
        ),
    }
}

fn emit_song_renamed(
    lib: &Library,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    cancel: &AtomicBool,
    rename: SongRename,
    playlist_seq: u64,
) {
    send_event(bg_tx, waker, BgEvent::SongRenamed(rename.clone()));
    emit_tracks_updated(
        lib,
        bg_tx,
        waker,
        cancel,
        Some(&format!("Renamed to {}", file_title(&rename.to))),
        Some(Undo::Rename(rename)),
        playlist_seq,
    );
}

fn emit_previous_covers_deleted(
    lib: &Library,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    result: wrenn_core::Result<()>,
) {
    if let Err(err) = result {
        send_event(
            bg_tx,
            waker,
            BgEvent::LibraryError(format!("Couldn't delete saved covers: {err}")),
        );
    }
    // Also after a failure, to bring back rows the list already took out.
    if let Ok(covers) = lib.previous_covers() {
        send_event(bg_tx, waker, BgEvent::PreviousCoversUpdated(covers));
    }
}

fn emit_tracks_updated(
    lib: &Library,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    cancel: &AtomicBool,
    toast: Option<&str>,
    undo: Option<Undo>,
    playlist_seq: u64,
) {
    // Quitting: the change is stored, and nobody is left to show it to.
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let event = match load_snapshot(lib) {
        Ok(snapshot) => BgEvent::TracksUpdated {
            snapshot,
            playlist_seq,
            toast: toast.map(str::to_owned),
            undo,
        },
        Err(err) => BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
    };
    send_event(bg_tx, waker, event);
}

fn emit_playlists_updated(
    lib: &Library,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
    open_playlist: Option<PlaylistId>,
    toast: Option<String>,
    playlist_seq: u64,
) {
    match load_playlists_snapshot(lib) {
        Ok(playlists) => {
            send_event(
                bg_tx,
                waker,
                BgEvent::PlaylistsUpdated {
                    playlists,
                    open_playlist,
                    toast,
                    playlist_seq,
                },
            );
        }
        Err(err) => {
            send_event(
                bg_tx,
                waker,
                BgEvent::LibraryError(format!("Couldn't reload playlists: {err}")),
            );
        }
    }
}
