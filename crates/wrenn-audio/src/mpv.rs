//! libmpv playback backend ([`MpvPlayer`]).
//!
//! `MpvPlayer` owns a `libmpv2::Mpv` instance shared via `Arc<Mpv>` with a dedicated background
//! thread (`wrenn-mpv`). Commands arrive over an unbounded `std::sync::mpsc` channel so callers
//! never block on audio or disk I/O. The event loop blocks indefinitely in `wait_event(-1.0)`
//! when idle and is woken immediately when a command is sent by updating an observed
//! `user-data/wrenn-wake` property on the shared `Mpv` handle.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use libmpv2::events::{Event, PropertyData};
use libmpv2::{Format, Mpv, mpv_end_file_reason, mpv_error};

use crate::{Error, EventCallback, Player, PlayerEvent, Result};

const PROP_DURATION: u64 = 1;
const PROP_TIME_POS: u64 = 2;
const PROP_PAUSE: u64 = 3;
const PROP_VOLUME: u64 = 4;
const PROP_MUTE: u64 = 5;
const PROP_IDLE_ACTIVE: u64 = 6;
const PROP_WAKE: u64 = 7;

const WAKE_PROPERTY: &str = "user-data/wrenn-wake";

/// Minimum interval between routine `Position` events while playing (~5 updates/second).
const POSITION_EMIT_INTERVAL: Duration = Duration::from_millis(200);

/// Configuration for constructing an [`MpvPlayer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpvConfig {
    /// Explicit mpv audio output driver (`ao`), such as `Some("null".into())` for headless tests.
    ///
    /// When `None`, mpv selects the system default output (e.g. PipeWire or PulseAudio).
    pub audio_output: Option<String>,
    /// Client name reported to the audio server (shows up in PipeWire/PulseAudio).
    pub client_name: String,
    /// Initial volume in `0..=100` (values above `100` are clamped).
    pub initial_volume: u8,
}

impl Default for MpvConfig {
    fn default() -> Self {
        Self {
            audio_output: None,
            client_name: "wrenn".to_owned(),
            initial_volume: 100,
        }
    }
}

enum Command {
    Load { path: PathBuf, start_paused: bool },
    SetNext(Option<PathBuf>),
    Play,
    Pause,
    Toggle,
    Stop,
    Seek(u64),
    SetVolume(u8),
    SetMuted(bool),
    Shutdown,
}

/// Audio player backed by `libmpv` running on a dedicated thread.
///
/// Dropping `MpvPlayer` stops playback, wakes the event loop to issue `quit`, and joins the
/// background thread cleanly before releasing the `libmpv` handle.
pub struct MpvPlayer {
    cmd_tx: Sender<Command>,
    mpv: Arc<Mpv>,
    wake_seq: AtomicI64,
    thread: Option<JoinHandle<()>>,
}

impl MpvPlayer {
    /// Creates and initializes a new libmpv backend on a dedicated thread.
    ///
    /// Returns [`Error::CreateFailed`] if `mpv_create()` returns null (most commonly because the
    /// process C locale `LC_NUMERIC` is not `"C"`).
    pub fn new(config: MpvConfig, on_event: EventCallback) -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::sync_channel(1);

        let thread = thread::Builder::new()
            .name("wrenn-mpv".to_owned())
            .spawn(move || {
                let initial_volume = config.initial_volume.min(100);
                let mpv = match init_mpv(&config, initial_volume) {
                    Ok(mpv) => {
                        let mpv = Arc::new(mpv);
                        let _ = init_tx.send(Ok(Arc::clone(&mpv)));
                        mpv
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                run_event_loop(&mpv, cmd_rx, on_event, initial_volume);
            })?;

        match init_rx.recv() {
            Ok(Ok(mpv)) => Ok(Self {
                cmd_tx,
                mpv,
                wake_seq: AtomicI64::new(0),
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(Error::Init(
                    "player thread exited before completing initialization".to_owned(),
                ))
            }
        }
    }

    fn wake(&self) {
        let seq = self.wake_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.mpv.set_property(WAKE_PROPERTY, seq);
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
        self.wake();
    }
}

impl Player for MpvPlayer {
    fn load(&self, path: &Path, start_paused: bool) {
        self.send(Command::Load {
            path: path.to_path_buf(),
            start_paused,
        });
    }

    fn set_next(&self, path: Option<&Path>) {
        self.send(Command::SetNext(path.map(Path::to_path_buf)));
    }

    fn play(&self) {
        self.send(Command::Play);
    }

    fn pause(&self) {
        self.send(Command::Pause);
    }

    fn toggle(&self) {
        self.send(Command::Toggle);
    }

    fn stop(&self) {
        self.send(Command::Stop);
    }

    fn seek(&self, position_ms: u64) {
        self.send(Command::Seek(position_ms));
    }

    fn set_volume(&self, volume: u8) {
        self.send(Command::SetVolume(volume.min(100)));
    }

    fn set_muted(&self, muted: bool) {
        self.send(Command::SetMuted(muted));
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(Command::Shutdown);
        self.wake();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn init_mpv(config: &MpvConfig, initial_volume: u8) -> Result<Mpv> {
    let mpv = Mpv::with_initializer(|init| {
        // Isolate from user mpv configuration and disable video/terminal/UI features.
        init.set_option("config", "no")?;
        init.set_option("load-scripts", "no")?;
        init.set_option("terminal", "no")?;
        init.set_option("input-default-bindings", "no")?;
        init.set_option("idle", "yes")?;
        init.set_option("keep-open", "no")?;
        init.set_option("vid", "no")?;
        init.set_option("audio-display", "no")?;
        init.set_option("gapless-audio", "weak")?;
        init.set_option("prefetch-playlist", "yes")?;
        init.set_option("ytdl", "no")?;
        init.set_option("audio-client-name", config.client_name.as_str())?;
        init.set_option("volume", i64::from(initial_volume))?;
        if let Some(ao) = &config.audio_output {
            init.set_option("ao", ao.as_str())?;
        }
        // Disable built-in mpv Lua/OSD scripts (`load-scripts=no` only skips user scripts).
        // Set best-effort because option names vary between libmpv 2.2 (mpv 0.37) and 2.5 (0.41).
        for (opt, val) in [
            ("osc", "no"),
            ("osd-level", "0"),
            ("load-stats-overlay", "no"),
            ("load-osd-console", "no"),
            ("load-console", "no"),
            ("load-select", "no"),
            ("load-positioning", "no"),
            ("load-commands", "no"),
            ("load-context-menu", "no"),
            ("load-auto-profiles", "no"),
        ] {
            let _ = init.set_option(opt, val);
        }
        Ok(())
    })
    .map_err(map_init_error)?;

    // Suppress deprecated IDLE/TICK events; we observe `idle-active` and `time-pos` instead.
    let _ = mpv.disable_deprecated_events();

    mpv.observe_property("duration", Format::Double, PROP_DURATION)
        .map_err(map_init_error)?;
    mpv.observe_property("time-pos", Format::Double, PROP_TIME_POS)
        .map_err(map_init_error)?;
    mpv.observe_property("pause", Format::Flag, PROP_PAUSE)
        .map_err(map_init_error)?;
    mpv.observe_property("volume", Format::Double, PROP_VOLUME)
        .map_err(map_init_error)?;
    mpv.observe_property("mute", Format::Flag, PROP_MUTE)
        .map_err(map_init_error)?;
    mpv.observe_property("idle-active", Format::Flag, PROP_IDLE_ACTIVE)
        .map_err(map_init_error)?;
    mpv.observe_property(WAKE_PROPERTY, Format::Int64, PROP_WAKE)
        .map_err(map_init_error)?;

    Ok(mpv)
}

fn map_init_error(err: libmpv2::Error) -> Error {
    match err {
        libmpv2::Error::Null => Error::CreateFailed,
        libmpv2::Error::VersionMismatch { linked, loaded } => {
            #[allow(clippy::useless_conversion)] // c_ulong is u32 on Windows and 32-bit targets
            Error::VersionMismatch {
                linked: u64::from(linked),
                loaded: u64::from(loaded),
            }
        }
        other => Error::Init(describe_mpv_error(&other)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaybackState {
    Idle,
    Playing,
    Paused,
}

struct BackendState {
    on_event: EventCallback,
    current_path: Option<PathBuf>,
    next_path: Option<PathBuf>,
    file_loaded: bool,
    loaded_emitted: bool,
    pending_duration_ms: Option<u64>,
    pending_track_advanced: bool,
    pending_eof: bool,
    playback_state: PlaybackState,
    mpv_paused: bool,
    last_volume: u8,
    last_muted: bool,
    last_position_emit: Option<Instant>,
    seek_in_progress: bool,
    seek_event_seen: bool,
}

impl BackendState {
    fn new(on_event: EventCallback, initial_volume: u8) -> Self {
        Self {
            on_event,
            current_path: None,
            next_path: None,
            file_loaded: false,
            loaded_emitted: false,
            pending_duration_ms: None,
            pending_track_advanced: false,
            pending_eof: false,
            playback_state: PlaybackState::Idle,
            mpv_paused: false,
            last_volume: initial_volume,
            last_muted: false,
            last_position_emit: None,
            seek_in_progress: false,
            seek_event_seen: false,
        }
    }

    fn emit(&self, event: PlayerEvent) {
        (self.on_event)(event);
    }

    fn handle_command(&mut self, mpv: &Mpv, cmd: Command) {
        match cmd {
            Command::Load { path, start_paused } => {
                let Some(path_str) = path.to_str() else {
                    self.emit(PlayerEvent::Error {
                        path,
                        message: "file path is not valid UTF-8".to_owned(),
                    });
                    return;
                };

                self.current_path = Some(path.clone());
                self.next_path = None;
                self.file_loaded = false;
                self.loaded_emitted = false;
                self.pending_duration_ms = None;
                self.pending_track_advanced = false;
                self.pending_eof = false;
                self.seek_in_progress = false;
                self.seek_event_seen = false;
                self.last_position_emit = None;
                self.playback_state = PlaybackState::Idle;
                self.mpv_paused = start_paused;

                if let Err(err) = mpv.set_property("pause", start_paused) {
                    self.emit(PlayerEvent::Error {
                        path: path.clone(),
                        message: describe_mpv_error(&err),
                    });
                }

                if let Err(err) = mpv.command("loadfile", &[path_str, "replace"]) {
                    self.current_path = None;
                    self.emit(PlayerEvent::Error {
                        path,
                        message: describe_mpv_error(&err),
                    });
                }
            }
            Command::SetNext(next) => {
                self.apply_set_next(mpv, next);
            }
            Command::Play => {
                if self.current_path.is_some() && mpv.set_property("pause", false).is_ok() {
                    self.mpv_paused = false;
                    if self.file_loaded && self.loaded_emitted {
                        self.emit_playback_transition(false);
                    }
                }
            }
            Command::Pause => {
                if self.current_path.is_some() && mpv.set_property("pause", true).is_ok() {
                    self.mpv_paused = true;
                    if self.file_loaded && self.loaded_emitted {
                        self.emit_playback_transition(true);
                    }
                }
            }
            Command::Toggle => {
                if self.current_path.is_some() {
                    let paused = mpv.get_property::<bool>("pause").unwrap_or(self.mpv_paused);
                    let next = !paused;
                    if mpv.set_property("pause", next).is_ok() {
                        self.mpv_paused = next;
                        if self.file_loaded && self.loaded_emitted {
                            self.emit_playback_transition(next);
                        }
                    }
                }
            }
            Command::Stop => {
                self.current_path = None;
                self.next_path = None;
                self.file_loaded = false;
                self.loaded_emitted = false;
                self.pending_duration_ms = None;
                self.pending_track_advanced = false;
                self.pending_eof = false;
                self.seek_in_progress = false;
                self.seek_event_seen = false;
                self.last_position_emit = None;
                self.playback_state = PlaybackState::Idle;
                let _ = mpv.command("stop", &[]);
            }
            Command::Seek(position_ms) => {
                if self.current_path.is_some() {
                    let target = format!("{:.3}", position_ms as f64 / 1000.0);
                    self.seek_in_progress = true;
                    self.seek_event_seen = false;
                    if let Err(err) = mpv.command("seek", &[&target, "absolute+exact"]) {
                        self.seek_in_progress = false;
                        self.seek_event_seen = false;
                        self.emit(PlayerEvent::Error {
                            path: self.current_path.clone().unwrap_or_default(),
                            message: describe_mpv_error(&err),
                        });
                    }
                }
            }
            Command::SetVolume(volume) => {
                let clamped = volume.min(100);
                let _ = mpv.set_property("volume", f64::from(clamped));
            }
            Command::SetMuted(muted) => {
                let _ = mpv.set_property("mute", muted);
            }
            Command::Shutdown => {}
        }
    }

    fn apply_set_next(&mut self, mpv: &Mpv, next: Option<PathBuf>) {
        // Nothing is active; there is no current track to advance from.
        if self.current_path.is_none() {
            self.next_path = None;
            return;
        }

        let count = mpv.get_property::<i64>("playlist-count").unwrap_or(0);
        let pos = mpv.get_property::<i64>("playlist-pos").unwrap_or(-1);

        // Keep only the active entry in mpv's playlist (at most 2 entries total: current + next).
        let keep_idx = if pos >= 0 && pos < count {
            pos
        } else if count > 0 {
            0
        } else {
            self.next_path = None;
            return;
        };

        for idx in (keep_idx + 1..count).rev() {
            let idx_str = idx.to_string();
            let _ = mpv.command("playlist-remove", &[&idx_str]);
        }
        for _ in 0..keep_idx {
            let _ = mpv.command("playlist-remove", &["0"]);
        }

        match next {
            Some(path) => {
                let Some(path_str) = path.to_str() else {
                    self.next_path = None;
                    self.emit(PlayerEvent::Error {
                        path,
                        message: "next file path is not valid UTF-8".to_owned(),
                    });
                    return;
                };

                if let Err(err) = mpv.command("loadfile", &[path_str, "append"]) {
                    self.next_path = None;
                    self.emit(PlayerEvent::Error {
                        path,
                        message: describe_mpv_error(&err),
                    });
                } else {
                    self.next_path = Some(path);
                }
            }
            None => {
                self.next_path = None;
            }
        }
    }

    /// Processes a single event returned by `mpv.wait_event`. Returns `false` if the player is
    /// shutting down and the loop should exit.
    fn handle_mpv_event(&mut self, mpv: &Mpv, event: libmpv2::Result<Event<'_>>) -> bool {
        match event {
            Err(err) => {
                // `libmpv2` turns `MPV_EVENT_END_FILE` with a non-zero `error` code into
                // `Some(Err(libmpv2::Error::Raw(code)))` instead of `Event::EndFile(Error)`.
                self.handle_file_error(describe_mpv_error(&err));
            }
            Ok(Event::Shutdown) => return false,
            Ok(Event::StartFile) => {
                self.handle_start_file(mpv);
            }
            Ok(Event::FileLoaded) => {
                self.handle_file_loaded(mpv);
            }
            Ok(Event::EndFile(reason)) => {
                self.handle_end_file(mpv, reason);
            }
            Ok(Event::Seek) => {
                self.seek_in_progress = true;
                self.seek_event_seen = true;
            }
            Ok(Event::PlaybackRestart) => {
                // Only complete a seek after mpv's own `Event::Seek` has been observed; otherwise
                // an initial `PlaybackRestart` from `loadfile` can prematurely report 0 ms.
                if self.seek_in_progress && self.seek_event_seen {
                    self.seek_in_progress = false;
                    self.seek_event_seen = false;
                    if let Ok(secs) = mpv.get_property::<f64>("time-pos")
                        && let Some(ms) = secs_to_ms(secs)
                    {
                        self.last_position_emit = Some(Instant::now());
                        self.emit(PlayerEvent::Position(ms));
                    }
                }
            }
            Ok(Event::PropertyChange {
                reply_userdata,
                change,
                ..
            }) => {
                self.handle_property_change(mpv, reply_userdata, change);
            }
            Ok(_) => {}
        }
        true
    }

    fn handle_start_file(&mut self, mpv: &Mpv) {
        let pos = mpv.get_property::<i64>("playlist-pos").unwrap_or(-1);

        // An explicit `load()` replaces the playlist at index 0. A gapless advance moves from
        // index 0 to index 1 (`pos > 0`), even when repeating the same file (`Repeat::One`).
        if pos > 0 {
            let next_path = self
                .next_path
                .take()
                .or_else(|| mpv.get_property::<String>("path").ok().map(PathBuf::from));
            self.current_path = next_path;
            self.pending_track_advanced = true;

            // Remove already-finished entries before `pos` so the playlist holds at most
            // `[current]` until the caller invokes `set_next`.
            for _ in 0..pos {
                let _ = mpv.command("playlist-remove", &["0"]);
            }
        }

        self.file_loaded = false;
        self.loaded_emitted = false;
        self.pending_duration_ms = None;
        self.pending_eof = false;
        self.seek_in_progress = false;
        self.seek_event_seen = false;
    }

    fn handle_file_loaded(&mut self, mpv: &Mpv) {
        self.file_loaded = true;
        let path = self
            .current_path
            .clone()
            .or_else(|| mpv.get_property::<String>("path").ok().map(PathBuf::from))
            .unwrap_or_default();

        if self.pending_track_advanced {
            self.pending_track_advanced = false;
            self.emit(PlayerEvent::TrackAdvanced { path: path.clone() });
        }

        let duration_ms = mpv
            .get_property::<f64>("duration")
            .ok()
            .and_then(secs_to_ms)
            .or(self.pending_duration_ms);

        if let Some(duration_ms) = duration_ms {
            self.emit(PlayerEvent::Loaded { path, duration_ms });
            self.loaded_emitted = true;
            self.sync_playback_state(mpv);
        }
    }

    fn handle_end_file(&mut self, mpv: &Mpv, reason: libmpv2::EndFileReason) {
        match reason {
            mpv_end_file_reason::Eof => {
                // If an ultra-short clip reached EOF before `duration` could be read, still emit
                // `Loaded` and the playback state transition before `Ended`.
                if self.file_loaded && !self.loaded_emitted {
                    let path = self.current_path.clone().unwrap_or_default();
                    let duration_ms = self.pending_duration_ms.unwrap_or(0);
                    self.emit(PlayerEvent::Loaded { path, duration_ms });
                    self.loaded_emitted = true;
                    self.sync_playback_state(mpv);
                }
                self.file_loaded = false;
                self.loaded_emitted = false;
                self.pending_duration_ms = None;
                self.seek_in_progress = false;
                self.seek_event_seen = false;
                self.pending_eof = true;
            }
            mpv_end_file_reason::Error => {
                self.handle_file_error("playback error".to_owned());
            }
            mpv_end_file_reason::Stop | mpv_end_file_reason::Quit => {
                self.file_loaded = false;
                self.loaded_emitted = false;
                self.pending_duration_ms = None;
                self.seek_in_progress = false;
                self.seek_event_seen = false;
                self.pending_eof = false;
            }
            _ => {}
        }
    }

    fn handle_file_error(&mut self, message: String) {
        let path = self.current_path.clone().unwrap_or_default();
        self.file_loaded = false;
        self.loaded_emitted = false;
        self.pending_duration_ms = None;
        self.pending_track_advanced = false;
        self.pending_eof = false;
        self.seek_in_progress = false;
        self.seek_event_seen = false;
        self.playback_state = PlaybackState::Idle;
        if self.next_path.is_none() {
            self.current_path = None;
        }
        self.emit(PlayerEvent::Error { path, message });
    }

    fn handle_property_change(&mut self, mpv: &Mpv, prop_id: u64, change: PropertyData<'_>) {
        match (prop_id, change) {
            (PROP_DURATION, PropertyData::Double(secs)) => {
                if let Some(duration_ms) = secs_to_ms(secs) {
                    self.pending_duration_ms = Some(duration_ms);
                    if self.file_loaded && !self.loaded_emitted {
                        let path = self
                            .current_path
                            .clone()
                            .or_else(|| mpv.get_property::<String>("path").ok().map(PathBuf::from))
                            .unwrap_or_default();
                        self.emit(PlayerEvent::Loaded { path, duration_ms });
                        self.loaded_emitted = true;
                        self.sync_playback_state(mpv);
                    }
                }
            }
            (PROP_TIME_POS, PropertyData::Double(secs)) => {
                if !self.file_loaded || self.seek_in_progress {
                    return;
                }
                if self.playback_state != PlaybackState::Playing {
                    return;
                }
                let Some(ms) = secs_to_ms(secs) else {
                    return;
                };
                if self
                    .last_position_emit
                    .is_none_or(|last| last.elapsed() >= POSITION_EMIT_INTERVAL)
                {
                    self.last_position_emit = Some(Instant::now());
                    self.emit(PlayerEvent::Position(ms));
                }
            }
            (PROP_PAUSE, PropertyData::Flag(paused)) => {
                self.mpv_paused = paused;
                if self.file_loaded && self.loaded_emitted {
                    self.emit_playback_transition(paused);
                }
            }
            (PROP_VOLUME, PropertyData::Double(vol)) => {
                if vol.is_finite() {
                    let rounded = vol.clamp(0.0, 100.0).round() as u8;
                    if self.last_volume != rounded {
                        self.last_volume = rounded;
                        self.emit(PlayerEvent::Volume(rounded));
                    }
                }
            }
            (PROP_MUTE, PropertyData::Flag(muted)) => {
                if self.last_muted != muted {
                    self.last_muted = muted;
                    self.emit(PlayerEvent::Muted(muted));
                }
            }
            (PROP_IDLE_ACTIVE, PropertyData::Flag(true)) if self.pending_eof => {
                self.pending_eof = false;
                self.current_path = None;
                self.next_path = None;
                self.file_loaded = false;
                self.loaded_emitted = false;
                self.pending_duration_ms = None;
                self.seek_in_progress = false;
                self.seek_event_seen = false;
                self.playback_state = PlaybackState::Idle;
                self.emit(PlayerEvent::Ended);
            }
            _ => {}
        }
    }

    fn sync_playback_state(&mut self, mpv: &Mpv) {
        let paused = mpv.get_property::<bool>("pause").unwrap_or(self.mpv_paused);
        self.mpv_paused = paused;
        self.emit_playback_transition(paused);
    }

    fn emit_playback_transition(&mut self, paused: bool) {
        let target = if paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        };
        if self.playback_state != target {
            self.playback_state = target;
            match target {
                PlaybackState::Playing => self.emit(PlayerEvent::Playing),
                PlaybackState::Paused => self.emit(PlayerEvent::Paused),
                PlaybackState::Idle => {}
            }
        }
    }
}

fn run_event_loop(
    mpv: &Mpv,
    cmd_rx: Receiver<Command>,
    on_event: EventCallback,
    initial_volume: u8,
) {
    let mut state = BackendState::new(on_event, initial_volume);

    loop {
        while let Some(ev) = mpv.wait_event(0.0) {
            if !state.handle_mpv_event(mpv, ev) {
                return;
            }
        }

        loop {
            match cmd_rx.try_recv() {
                Ok(Command::Shutdown) | Err(TryRecvError::Disconnected) => {
                    let _ = mpv.command("quit", &[]);
                    return;
                }
                Ok(cmd) => state.handle_command(mpv, cmd),
                Err(TryRecvError::Empty) => break,
            }
        }

        // Block indefinitely until libmpv emits a playback event or `MpvPlayer::wake` updates
        // `user-data/wrenn-wake`, keeping idle wakeups at ~0.
        if let Some(ev) = mpv.wait_event(-1.0)
            && !state.handle_mpv_event(mpv, ev)
        {
            return;
        }
    }
}

fn secs_to_ms(secs: f64) -> Option<u64> {
    if secs.is_finite() && secs >= 0.0 {
        Some((secs * 1000.0).round() as u64)
    } else {
        None
    }
}

fn describe_mpv_error(err: &libmpv2::Error) -> String {
    match *err {
        libmpv2::Error::Raw(code) => match code {
            mpv_error::LoadingFailed => "failed to load audio file".to_owned(),
            mpv_error::Unsupported => "unsupported audio format or operation".to_owned(),
            mpv_error::AoInitFailed => "failed to initialize audio output".to_owned(),
            mpv_error::NothingToPlay => "no playable audio stream found".to_owned(),
            mpv_error::InvalidParameter => "invalid mpv parameter".to_owned(),
            mpv_error::OptionNotFound => "unknown mpv option".to_owned(),
            mpv_error::OptionFormat => "invalid mpv option format".to_owned(),
            mpv_error::OptionError => "failed to set mpv option".to_owned(),
            mpv_error::PropertyNotFound => "unknown mpv property".to_owned(),
            mpv_error::PropertyUnavailable => "mpv property unavailable".to_owned(),
            mpv_error::Command => "mpv command failed".to_owned(),
            mpv_error::NoMem => "libmpv out of memory".to_owned(),
            mpv_error::Generic => "generic libmpv error".to_owned(),
            other => format!("libmpv error ({other})"),
        },
        libmpv2::Error::Null => "unexpected null value from libmpv".to_owned(),
        libmpv2::Error::InvalidUtf8 => "invalid UTF-8 string from libmpv".to_owned(),
        libmpv2::Error::VersionMismatch { linked, loaded } => {
            format!("libmpv version mismatch (linked {linked:#x}, loaded {loaded:#x})")
        }
    }
}
