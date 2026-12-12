//! Background library/scanner worker and lazy libmpv player initialization.
//!
//! Background threads push [`BgEvent`]s onto an `mpsc` channel and invoke Rune's [`Waker`] so
//! `AppSpec::poll` drains them on the UI thread with zero polling when idle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use rune::Waker;
use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent};
use wrenn_core::{
    Album, Artist, ImportReport, Library, NewPlaylistEntry, Playlist, PlaylistEntry, PlaylistId,
    ScanReport, Track, export_playlist_file, import_playlist_file, scan,
};
use wrenn_platform::{Config as MediaControlsConfig, ControlEvent, MediaControls};

use crate::paths::DataPaths;
use crate::persistence::{PersistedPlayback, load_playback_state, save_playback_state};

/// Minimum interval between `ScanProgress` UI wakeups so large scans keep the UI responsive.
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(50);

/// Complete library snapshot loaded from SQLite on the background worker thread.
pub struct LibrarySnapshot {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub playlist_entries: HashMap<PlaylistId, Vec<PlaylistEntry>>,
    pub folders: Vec<PathBuf>,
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
        snapshot: LibrarySnapshot,
        report: ScanReport,
    },
    FoldersUpdated {
        snapshot: LibrarySnapshot,
    },
    PlaylistsUpdated {
        snapshot: LibrarySnapshot,
        open_playlist: Option<PlaylistId>,
        toast: Option<String>,
    },
    PlaylistImported {
        snapshot: LibrarySnapshot,
        report: ImportReport,
    },
    PlaylistExported {
        path: PathBuf,
    },
    PlayerReady(Box<dyn Player>),
    PlayerInitFailed(String),
    Player(PlayerEvent),
    MediaControlsReady(MediaControls),
    MediaControl(ControlEvent),
}

/// Commands sent from the UI thread to the `wrenn-library` background worker.
pub enum LibraryCommand {
    AddFolders(Vec<PathBuf>),
    RemoveFolder(PathBuf),
    Rescan,
    SavePlayback(PersistedPlayback),
    CreatePlaylist {
        name: String,
        entries: Vec<NewPlaylistEntry>,
        open_after: bool,
        toast: Option<String>,
    },
    RenamePlaylist {
        id: PlaylistId,
        name: String,
    },
    DeletePlaylist(PlaylistId),
    AppendPlaylistEntries {
        id: PlaylistId,
        entries: Vec<NewPlaylistEntry>,
        toast: Option<String>,
    },
    RemovePlaylistEntry {
        id: PlaylistId,
        position: usize,
    },
    MovePlaylistEntry {
        id: PlaylistId,
        from: usize,
        to: usize,
    },
    ImportPlaylist(PathBuf),
    ExportPlaylist {
        id: PlaylistId,
        path: PathBuf,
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

/// Live handles held by `State` once `AppSpec::setup` has spawned the background threads.
pub struct BackendHandles {
    pub bg_rx: Receiver<BgEvent>,
    pub lib_tx: Sender<LibraryCommand>,
    pub db_path: PathBuf,
}

/// Spawns the `wrenn-library` loader/scanner thread and, unless disabled, lazily initializes
/// `MpvPlayer` on a background thread so the first frame never blocks on SQLite or libmpv.
pub fn spawn_backend(config: BackendConfig, waker: Waker) -> BackendHandles {
    let (bg_tx, bg_rx) = mpsc::channel();
    let (lib_tx, lib_rx) = mpsc::channel();

    // 1. Background library loader & incremental scanner thread.
    let lib_bg_tx = bg_tx.clone();
    let lib_waker = waker.clone();
    let lib_paths = config.paths.clone();
    let _ = thread::Builder::new()
        .name("wrenn-library".to_owned())
        .spawn(move || {
            run_library_worker(lib_paths, lib_rx, lib_bg_tx, lib_waker);
        });

    // 2. Lazy audio player initialization off the UI thread.
    if config.audio != AudioBackendMode::Disabled {
        let audio_bg_tx = bg_tx.clone();
        let audio_waker = waker.clone();
        let audio_output = match config.audio {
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

    // 3. Lazy OS media controls registration (MPRIS on Linux) off the UI thread.
    // Failure is logged and non-fatal (for example when no D-Bus session bus is running).
    if config.media_controls {
        let media_bg_tx = bg_tx;
        let media_waker = waker;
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

    BackendHandles {
        bg_rx,
        lib_tx,
        db_path: config.paths.db_path,
    }
}

fn send_event(tx: &Sender<BgEvent>, waker: &Waker, ev: BgEvent) {
    let _ = tx.send(ev);
    waker();
}

fn load_snapshot(lib: &Library) -> wrenn_core::Result<LibrarySnapshot> {
    let tracks = lib.all_tracks()?;
    let albums = lib.albums()?;
    let artists = lib.artists()?;
    let playlists = lib.playlists()?;
    let mut playlist_entries = HashMap::with_capacity(playlists.len());
    for pl in &playlists {
        playlist_entries.insert(pl.id, lib.playlist_entries(pl.id)?);
    }
    let folders = lib.music_folders()?;
    Ok(LibrarySnapshot {
        tracks,
        albums,
        artists,
        playlists,
        playlist_entries,
        folders,
    })
}

fn run_scan(
    roots: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    bg_tx: &Sender<BgEvent>,
    waker: &Waker,
) {
    if roots.is_empty() {
        return;
    }
    send_event(bg_tx, waker, BgEvent::ScanStarted);
    let mut last_emit: Option<Instant> = None;
    let scan_res = scan(roots, lib, covers_dir, |progress| {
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
        Ok(report) => match load_snapshot(lib) {
            Ok(snapshot) => {
                send_event(bg_tx, waker, BgEvent::ScanFinished { snapshot, report });
            }
            Err(err) => {
                send_event(
                    bg_tx,
                    waker,
                    BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
                );
            }
        },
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

    if !initial_folders.is_empty() {
        run_scan(
            &initial_folders,
            &mut lib,
            &paths.covers_dir,
            &bg_tx,
            &waker,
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
                if let Ok(snapshot) = load_snapshot(&lib) {
                    let folders = snapshot.folders.clone();
                    if added_any {
                        send_event(&bg_tx, &waker, BgEvent::FoldersUpdated { snapshot });
                    }
                    run_scan(&folders, &mut lib, &paths.covers_dir, &bg_tx, &waker);
                }
            }
            LibraryCommand::RemoveFolder(dir) => match lib.remove_folder(&dir) {
                Ok(_) => match load_snapshot(&lib) {
                    Ok(snapshot) => {
                        send_event(&bg_tx, &waker, BgEvent::FoldersUpdated { snapshot });
                    }
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
                        );
                    }
                },
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't remove folder: {err}")),
                    );
                }
            },
            LibraryCommand::Rescan => match lib.music_folders() {
                Ok(folders) => run_scan(&folders, &mut lib, &paths.covers_dir, &bg_tx, &waker),
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't read folders: {err}")),
                    );
                }
            },
            LibraryCommand::SavePlayback(pb) => {
                let _ = save_playback_state(&mut lib, &pb);
            }
            LibraryCommand::CreatePlaylist {
                name,
                entries,
                open_after,
                toast,
            } => match lib.create_playlist(&name).and_then(|pl| {
                if !entries.is_empty() {
                    lib.set_playlist_entries(pl.id, &entries)?;
                }
                Ok(pl)
            }) {
                Ok(pl) => match load_snapshot(&lib) {
                    Ok(snapshot) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::PlaylistsUpdated {
                                snapshot,
                                open_playlist: open_after.then_some(pl.id),
                                toast,
                            },
                        );
                    }
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
                        );
                    }
                },
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't create playlist: {err}")),
                    );
                }
            },
            LibraryCommand::RenamePlaylist { id, name } => match lib.rename_playlist(id, &name) {
                Ok(()) => emit_playlists_updated(&lib, &bg_tx, &waker, None, None),
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't rename playlist: {err}")),
                    );
                }
            },
            LibraryCommand::DeletePlaylist(id) => match lib.delete_playlist(id) {
                Ok(()) => emit_playlists_updated(&lib, &bg_tx, &waker, None, None),
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't delete playlist: {err}")),
                    );
                }
            },
            LibraryCommand::AppendPlaylistEntries { id, entries, toast } => {
                match lib.append_playlist_entries(id, &entries) {
                    Ok(()) => emit_playlists_updated(&lib, &bg_tx, &waker, None, toast),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't add to playlist: {err}")),
                        );
                    }
                }
            }
            LibraryCommand::RemovePlaylistEntry { id, position } => {
                match lib.remove_playlist_entry(id, position) {
                    Ok(()) => emit_playlists_updated(&lib, &bg_tx, &waker, None, None),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't remove from playlist: {err}")),
                        );
                    }
                }
            }
            LibraryCommand::MovePlaylistEntry { id, from, to } => {
                match lib.move_playlist_entry(id, from, to) {
                    Ok(()) => emit_playlists_updated(&lib, &bg_tx, &waker, None, None),
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't reorder playlist: {err}")),
                        );
                    }
                }
            }
            LibraryCommand::ImportPlaylist(path) => match import_playlist_file(&mut lib, &path) {
                Ok(report) => match load_snapshot(&lib) {
                    Ok(snapshot) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::PlaylistImported { snapshot, report },
                        );
                    }
                    Err(err) => {
                        send_event(
                            &bg_tx,
                            &waker,
                            BgEvent::LibraryError(format!("Couldn't reload library: {err}")),
                        );
                    }
                },
                Err(err) => {
                    send_event(
                        &bg_tx,
                        &waker,
                        BgEvent::LibraryError(format!("Couldn't import playlist: {err}")),
                    );
                }
            },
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
) {
    match load_snapshot(lib) {
        Ok(snapshot) => {
            send_event(
                bg_tx,
                waker,
                BgEvent::PlaylistsUpdated {
                    snapshot,
                    open_playlist,
                    toast,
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
