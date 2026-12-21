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
use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent};
use wrenn_core::{
    Album, AlbumId, Artist, ImportReport, Library, NewPlaylistEntry, Playlist, PlaylistEntry,
    PlaylistId, ScanReport, SearchIndex, Track, TrackId, export_playlist_file, fold_for_search,
    format_duration, import_playlist_file, scan_cancellable,
};
use wrenn_platform::{Config as MediaControlsConfig, ControlEvent, MediaControls};

use crate::paths::DataPaths;
use crate::persistence::{PersistedPlayback, load_playback_state, save_playback_state};

/// Minimum interval between `ScanProgress` UI wakeups so large scans keep the UI responsive.
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(50);

/// Pre-indexed library payload built off the UI thread so applying a 50k-track library snapshot
/// on the UI thread is O(1) without causing a frame hitch.
pub struct PreparedLibrary {
    pub tracks: Vec<Track>,
    pub track_keys: Vec<String>,
    pub track_durations: Vec<String>,
    pub track_index: HashMap<TrackId, usize>,
    pub track_album: HashMap<TrackId, AlbumId>,
    pub albums: Vec<Album>,
    pub album_keys: Vec<String>,
    pub album_search_keys: Vec<String>,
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

        let mut album_keys = Vec::with_capacity(albums.len());
        let mut album_search_keys = Vec::with_capacity(albums.len());
        let mut album_index = HashMap::with_capacity(albums.len());
        let mut album_lookup: HashMap<(&str, &str), AlbumId> = HashMap::with_capacity(albums.len());
        for (i, a) in albums.iter().enumerate() {
            album_keys.push(format!("alb{}", a.id.0));
            album_search_keys.push(format!(
                "{}\0{}",
                fold_for_search(&a.title),
                fold_for_search(&a.album_artist)
            ));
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
            album_keys,
            album_search_keys,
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
}

/// Lightweight playlists-only snapshot used after playlist CRUD or import so large track libraries
/// are never reloaded from SQLite when only playlists changed.
pub struct PlaylistsSnapshot {
    pub playlists: Vec<Playlist>,
    pub playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
}

/// Messages delivered from background threads (`wrenn-library`, `wrenn-mpv`, `wrenn-audio-init`,
/// `wrenn-media-init`, and the OS media controls service) to `AppSpec::poll` on the UI thread.
pub enum BgEvent {
    LibraryLoaded {
        snapshot: LibrarySnapshot,
        persisted: PersistedPlayback,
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
    /// `AppSpec::poll` after frame 1.
    pub fn ensure_media_controls_started(&mut self) {
        if self.media_started || !self.media_controls {
            return;
        }
        self.media_started = true;
        let media_bg_tx = self.bg_tx.clone();
        let media_waker = self.waker.clone();
        let _ = thread::Builder::new()
            .name("wrenn-media-init".to_owned())
            .spawn(move || {
                let event_tx = media_bg_tx.clone();
                let event_waker = media_waker.clone();
                match MediaControls::new(MediaControlsConfig::default(), move |ev| {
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
    Ok(LibrarySnapshot { prepared, folders })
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

    while let Ok(cmd) = lib_rx.recv() {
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
            LibraryCommand::Shutdown => break,
        }
    }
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
