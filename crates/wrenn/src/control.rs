//! Unix domain control socket server (`wrenn-control`) and request dispatch onto [`State`].
//!
//! The listener thread blocks in `UnixListener::accept` (zero idle CPU, no polling timers),
//! parses newline-terminated JSON requests capped at 64 KiB, forwards each request to the UI
//! thread as [`BgEvent::Control`] with a one-shot reply channel, and invokes Rune's [`Waker`].

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use rune::Tx;
use wrenn_cli::control::{
    ControlCommand, ControlReply, ForwardedFolderAddJson, ForwardedFolderRemoveJson,
    ForwardedScanJson, LibraryChangedJson, QueueClearJson, QueueMutateJson, QueueRemoveJson,
    QuitJson, RepeatJson, ShowJson, ShuffleJson, ShuffleMode, VolumeJson,
};
use wrenn_cli::resolve_playlist_in;
use wrenn_core::{AlbumId, TrackId, decode_cli_path_arg};

use crate::state::State;

#[cfg(unix)]
mod unix_server {
    use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
    use std::io::{self, Read, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use rune::Waker;
    use wrenn_cli::control::{
        CLIENT_TIMEOUT, ControlReply, MAX_REQUEST_BYTES, encode_reply, parse_request_line,
    };
    use wrenn_core::{ControlSocketPath, validate_unix_socket_path_len};

    use crate::worker::BgEvent;

    /// Total deadline for reading a single request line from a client (prevents trickling or idle
    /// clients from tying up a handler thread).
    const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(2);

    /// Maximum number of concurrent in-flight connection handler threads.
    const MAX_CONCURRENT_HANDLERS: usize = 32;

    /// Error returned when binding the control socket.
    #[derive(Debug)]
    pub enum BindError {
        /// Another Wrenn instance holds the lock or is actively listening on this socket.
        AlreadyRunning,
        /// Filesystem, permission, path-length, or socket bind error.
        Io(io::Error),
    }

    impl std::fmt::Display for BindError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::AlreadyRunning => f.write_str("another Wrenn instance is already running"),
                Self::Io(err) => err.fmt(f),
            }
        }
    }

    /// A bound Unix domain listener and its exclusive `control.lock` file, waiting to be handed
    /// to [`ControlServer::start`] in `AppSpec::setup`.
    pub struct BoundControlSocket {
        listener: UnixListener,
        path: PathBuf,
        lock_file: File,
    }

    impl BoundControlSocket {
        /// Validates the socket path length, prepares the socket directory, acquires an exclusive
        /// non-blocking lock on `control.lock`, removes any stale socket under that lock, binds a
        /// new `UnixListener`, and sets socket permissions to `0o600`.
        pub fn bind(location: &ControlSocketPath) -> Result<Self, BindError> {
            location.validate_path_len().map_err(BindError::Io)?;
            location.prepare_dir_for_server().map_err(BindError::Io)?;
            Self::bind_prepared(location.path.clone(), location.lock_path())
        }

        /// Binds directly to an explicit socket path (primarily for tests).
        #[cfg(test)]
        pub fn bind_path(path: impl Into<PathBuf>) -> Result<Self, BindError> {
            let path = path.into();
            validate_unix_socket_path_len(&path).map_err(BindError::Io)?;
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent).map_err(BindError::Io)?;
            }
            let lock_path = path.with_extension("lock");
            Self::bind_prepared(path, lock_path)
        }

        fn bind_prepared(path: PathBuf, lock_path: PathBuf) -> Result<Self, BindError> {
            validate_unix_socket_path_len(&path).map_err(BindError::Io)?;

            // Acquire an exclusive lock before touching `control.sock` so two concurrent launches
            // after a stale socket never race to unlink each other's fresh socket.
            let lock_file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&lock_path)
                .map_err(BindError::Io)?;

            match lock_file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Err(BindError::AlreadyRunning),
                Err(TryLockError::Error(err)) => return Err(BindError::Io(err)),
            }

            let listener = match UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
                    // Even with the lock held, probe first in case an unlocked process owns it.
                    if UnixStream::connect(&path).is_ok() {
                        return Err(BindError::AlreadyRunning);
                    }
                    // Stale socket left by a crashed/SIGTERM'd process: safe to unlink under lock.
                    match fs::remove_file(&path) {
                        Ok(()) => {}
                        Err(rm_err) if rm_err.kind() == io::ErrorKind::NotFound => {}
                        Err(rm_err) => return Err(BindError::Io(rm_err)),
                    }
                    match UnixListener::bind(&path) {
                        Ok(listener) => listener,
                        Err(rebind_err) if rebind_err.kind() == io::ErrorKind::AddrInUse => {
                            return Err(BindError::AlreadyRunning);
                        }
                        Err(rebind_err) => return Err(BindError::Io(rebind_err)),
                    }
                }
                Err(err) => return Err(BindError::Io(err)),
            };

            if let Err(err) = fs::set_permissions(&path, Permissions::from_mode(0o600)) {
                drop(listener);
                let _ = fs::remove_file(&path);
                return Err(BindError::Io(err));
            }

            Ok(Self {
                listener,
                path,
                lock_file,
            })
        }

        /// Returns the bound socket path.
        #[cfg(test)]
        #[allow(dead_code)]
        pub fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    /// Running `wrenn-control` listener thread handle. Holds `control.lock` open until after
    /// `control.sock` is removed on shutdown.
    pub struct ControlServer {
        path: PathBuf,
        shutdown: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        lock_file: Option<File>,
    }

    impl ControlServer {
        /// Starts the `wrenn-control` blocking accept thread.
        pub fn start(
            bound: BoundControlSocket,
            bg_tx: Sender<BgEvent>,
            waker: Waker,
        ) -> io::Result<Self> {
            let path = bound.path;
            let listener = bound.listener;
            let lock_file = bound.lock_file;
            let shutdown = Arc::new(AtomicBool::new(false));
            let thread_shutdown = Arc::clone(&shutdown);
            let active_handlers = Arc::new(AtomicUsize::new(0));

            let handle = thread::Builder::new()
                .name("wrenn-control".to_owned())
                .spawn(move || {
                    for stream in listener.incoming() {
                        if thread_shutdown.load(Ordering::Acquire) {
                            break;
                        }
                        match stream {
                            Ok(mut stream) => {
                                if !try_acquire_handler_slot(&active_handlers) {
                                    let _ = stream.set_write_timeout(Some(REQUEST_READ_DEADLINE));
                                    write_reply(
                                        &mut stream,
                                        &ControlReply::err("too many concurrent control requests"),
                                    );
                                    continue;
                                }
                                let tx = bg_tx.clone();
                                let wk = waker.clone();
                                let sd = Arc::clone(&thread_shutdown);
                                let slots = Arc::clone(&active_handlers);
                                let spawned = thread::Builder::new()
                                    .name("wrenn-ctrl-req".to_owned())
                                    .spawn(move || {
                                        let _slot = HandlerSlotGuard(slots);
                                        handle_connection(stream, &tx, &wk, &sd);
                                    });
                                if spawned.is_err() {
                                    active_handlers.fetch_sub(1, Ordering::AcqRel);
                                }
                            }
                            Err(err) => {
                                if thread_shutdown.load(Ordering::Acquire) {
                                    break;
                                }
                                eprintln!("wrenn: control socket accept error: {err}");
                            }
                        }
                    }
                })?;

            Ok(Self {
                path,
                shutdown,
                thread: Some(handle),
                lock_file: Some(lock_file),
            })
        }

        /// Stops the accept thread cleanly without waiting on slow in-flight handlers, removes the
        /// socket file under the lock, and then releases `control.lock`.
        pub fn shutdown_and_join(&mut self) {
            if let Some(handle) = self.thread.take() {
                self.shutdown.store(true, Ordering::Release);
                // Connect once to unblock `listener.incoming()` immediately. If the socket file
                // was deleted while Wrenn ran (a tmp cleaner, a removed runtime dir), nothing can
                // wake the accept thread, so leave it detached instead of hanging quit on it.
                if UnixStream::connect(&self.path).is_ok() {
                    let _ = handle.join();
                }
                let _ = fs::remove_file(&self.path);
            }
            // Drop `lock_file` after removing `control.sock` (leaving `control.lock` in place so
            // concurrent lockers always coordinate on the same inode).
            self.lock_file = None;
        }
    }

    impl Drop for ControlServer {
        fn drop(&mut self) {
            self.shutdown_and_join();
        }
    }

    fn try_acquire_handler_slot(active: &AtomicUsize) -> bool {
        let mut cur = active.load(Ordering::Acquire);
        loop {
            if cur >= MAX_CONCURRENT_HANDLERS {
                return false;
            }
            match active.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    struct HandlerSlotGuard(Arc<AtomicUsize>);

    impl Drop for HandlerSlotGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn handle_connection(
        mut stream: UnixStream,
        bg_tx: &Sender<BgEvent>,
        waker: &Waker,
        shutdown: &AtomicBool,
    ) {
        let _ = stream.set_write_timeout(Some(REQUEST_READ_DEADLINE));

        let buf = match read_request_line(&mut stream) {
            Ok(buf) => buf,
            Err(ReadError::Empty) => return,
            Err(ReadError::Timeout) => {
                write_reply(
                    &mut stream,
                    &ControlReply::err("timed out waiting for request"),
                );
                return;
            }
            Err(ReadError::TooLarge) => {
                write_reply(
                    &mut stream,
                    &ControlReply::err(format!("request exceeds {MAX_REQUEST_BYTES} byte limit")),
                );
                return;
            }
            Err(ReadError::Io(err)) => {
                if !matches!(
                    err.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::BrokenPipe
                ) {
                    write_reply(
                        &mut stream,
                        &ControlReply::err(format!("failed to read request: {err}")),
                    );
                }
                return;
            }
        };

        if shutdown.load(Ordering::Acquire) {
            write_reply(&mut stream, &ControlReply::err("Wrenn is shutting down"));
            return;
        }

        let request = match parse_request_line(&buf) {
            Ok(req) => req,
            Err(msg) => {
                write_reply(&mut stream, &ControlReply::err(msg));
                return;
            }
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        if bg_tx
            .send(BgEvent::Control {
                request,
                reply: reply_tx,
            })
            .is_err()
        {
            write_reply(&mut stream, &ControlReply::err("Wrenn is shutting down"));
            return;
        }
        waker();

        let reply = match reply_rx.recv_timeout(CLIENT_TIMEOUT) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => {
                ControlReply::err("timed out waiting for Wrenn to handle request")
            }
            Err(RecvTimeoutError::Disconnected) => ControlReply::err("Wrenn is shutting down"),
        };
        write_reply(&mut stream, &reply);
    }

    enum ReadError {
        Empty,
        Timeout,
        TooLarge,
        Io(io::Error),
    }

    /// Reads one newline-terminated request line within an absolute [`REQUEST_READ_DEADLINE`],
    /// recomputing the remaining timeout before each `read` so trickling clients cannot reset the
    /// timer.
    fn read_request_line(stream: &mut UnixStream) -> Result<Vec<u8>, ReadError> {
        let deadline = Instant::now() + REQUEST_READ_DEADLINE;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];

        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ReadError::Timeout);
            };
            if remaining.is_zero() {
                return Err(ReadError::Timeout);
            }
            stream
                .set_read_timeout(Some(remaining))
                .map_err(ReadError::Io)?;

            match stream.read(&mut chunk) {
                Ok(0) => {
                    if buf.is_empty() {
                        return Err(ReadError::Empty);
                    }
                    return Ok(buf);
                }
                Ok(n) => {
                    let slice = &chunk[..n];
                    if let Some(nl_pos) = slice.iter().position(|&b| b == b'\n') {
                        let needed = buf.len() + nl_pos + 1;
                        if needed > MAX_REQUEST_BYTES {
                            return Err(ReadError::TooLarge);
                        }
                        buf.extend_from_slice(&slice[..=nl_pos]);
                        return Ok(buf);
                    }
                    if buf.len() + n > MAX_REQUEST_BYTES {
                        return Err(ReadError::TooLarge);
                    }
                    buf.extend_from_slice(slice);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(ReadError::Timeout);
                }
                Err(err) => return Err(ReadError::Io(err)),
            }
        }
    }

    fn write_reply(stream: &mut UnixStream, reply: &ControlReply) {
        let encoded = encode_reply(reply);
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

#[cfg(not(unix))]
mod unix_server {
    use std::io;
    use std::sync::mpsc::Sender;

    use rune::Waker;

    use crate::worker::BgEvent;

    #[allow(dead_code)]
    pub struct BoundControlSocket;

    pub struct ControlServer;

    impl ControlServer {
        pub fn start(
            _bound: BoundControlSocket,
            _bg_tx: Sender<BgEvent>,
            _waker: Waker,
        ) -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "control socket is only supported on Unix",
            ))
        }

        pub fn shutdown_and_join(&mut self) {}
    }
}

#[cfg(unix)]
#[allow(unused_imports)]
pub use unix_server::BindError;
#[allow(unused_imports)]
pub use unix_server::{BoundControlSocket, ControlServer};

/// Applies a validated [`ControlCommand`] to [`State`] on the UI thread, sends the reply, and
/// returns `true` when visible UI state changed.
pub fn apply_control_command(
    state: &mut State,
    request: ControlCommand,
    reply: Sender<ControlReply>,
    tx: &mut Tx,
) -> bool {
    match request {
        ControlCommand::Status => {
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            false
        }
        ControlCommand::Play {
            track_ids,
            album_id,
            playlist,
        } => {
            if let Some(raw_ids) = track_ids {
                let ids = match validate_track_ids(state, &raw_ids) {
                    Ok(ids) => ids,
                    Err(msg) => {
                        let _ = reply.send(ControlReply::err(msg));
                        return false;
                    }
                };
                state.replace_queue(ids, 0);
            } else if let Some(raw_album) = album_id {
                let aid = AlbumId(raw_album);
                if state.album(aid).is_none() {
                    let _ = reply.send(ControlReply::err(format!("album not found: {aid}")));
                    return false;
                }
                let ids: Vec<TrackId> = state
                    .album_tracks
                    .get(&aid)
                    .map(|indices| indices.iter().map(|&i| state.tracks[i].id).collect())
                    .unwrap_or_default();
                if ids.is_empty() {
                    let _ = reply.send(ControlReply::err(format!("album has no tracks: {aid}")));
                    return false;
                }
                state.replace_queue(ids, 0);
            } else if let Some(spec) = playlist {
                let pl = match resolve_playlist_in(&state.playlists, &spec) {
                    Ok(pl) => pl.clone(),
                    Err(msg) => {
                        let _ = reply.send(ControlReply::err(msg));
                        return false;
                    }
                };
                let ids: Vec<TrackId> = state
                    .playlist_entries
                    .get(&pl.id)
                    .map(|entries| entries.iter().filter_map(|e| e.track_id).collect())
                    .unwrap_or_default();
                if ids.is_empty() {
                    let _ = reply.send(ControlReply::err(format!(
                        "playlist has no playable tracks: {}",
                        pl.name
                    )));
                    return false;
                }
                state.replace_queue(ids, 0);
            } else {
                state.play();
            }
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Pause => {
            state.pause();
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Toggle => {
            state.toggle_play();
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Stop => {
            state.stop_playback();
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Next => {
            state.next_track();
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Prev => {
            state.prev_track();
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Seek {
            position_ms,
            delta_ms,
        } => {
            if state.current_track.is_none() {
                let _ = reply.send(ControlReply::err("nothing is playing"));
                return false;
            }
            if let Some(pos) = position_ms {
                state.seek_ms(pos);
            } else if let Some(delta) = delta_ms {
                state.seek_relative_ms(delta);
            }
            let _ = reply.send(ControlReply::ok(&state.status_json()));
            true
        }
        ControlCommand::Volume { value, delta } => {
            let changed = if let Some(v) = value {
                state.set_volume(v);
                true
            } else if let Some(d) = delta {
                let next = i16::from(state.volume).saturating_add(d).clamp(0, 100) as u8;
                state.set_volume(next);
                true
            } else {
                false
            };
            let _ = reply.send(ControlReply::ok(&VolumeJson {
                volume: state.volume,
                muted: state.muted,
            }));
            changed
        }
        ControlCommand::Shuffle { mode } => {
            let changed = match mode {
                Some(ShuffleMode::On) => {
                    state.set_shuffle(true);
                    true
                }
                Some(ShuffleMode::Off) => {
                    state.set_shuffle(false);
                    true
                }
                Some(ShuffleMode::Toggle) => {
                    state.toggle_shuffle();
                    true
                }
                None => false,
            };
            let _ = reply.send(ControlReply::ok(&ShuffleJson {
                shuffle: state.queue.is_shuffled(),
            }));
            changed
        }
        ControlCommand::Repeat { mode } => {
            let changed = if let Some(m) = mode {
                state.set_repeat(m.into());
                true
            } else {
                false
            };
            let _ = reply.send(ControlReply::ok(&RepeatJson {
                repeat: state.queue.repeat().into(),
            }));
            changed
        }
        ControlCommand::Queue => {
            let _ = reply.send(ControlReply::ok(&state.queue_json()));
            false
        }
        ControlCommand::QueueAdd { track_ids } => {
            let ids = match validate_track_ids(state, &track_ids) {
                Ok(ids) => ids,
                Err(msg) => {
                    let _ = reply.send(ControlReply::err(msg));
                    return false;
                }
            };
            state.add_tracks_to_queue(&ids);
            let _ = reply.send(ControlReply::ok(&QueueMutateJson {
                added: ids.len(),
                queue_length: state.queue.len(),
            }));
            true
        }
        ControlCommand::QueueNext { track_ids } => {
            let ids = match validate_track_ids(state, &track_ids) {
                Ok(ids) => ids,
                Err(msg) => {
                    let _ = reply.send(ControlReply::err(msg));
                    return false;
                }
            };
            state.play_next_tracks(&ids);
            let _ = reply.send(ControlReply::ok(&QueueMutateJson {
                added: ids.len(),
                queue_length: state.queue.len(),
            }));
            true
        }
        ControlCommand::QueueRemove { position } => {
            let len = state.queue.len();
            if position == 0 || position > len {
                let word = if len == 1 { "track" } else { "tracks" };
                let _ = reply.send(ControlReply::err(format!(
                    "position {position} out of range (queue has {len} {word})"
                )));
                return false;
            }
            state.remove_queue_index(position - 1);
            let _ = reply.send(ControlReply::ok(&QueueRemoveJson {
                removed_position: position,
                queue_length: state.queue.len(),
            }));
            true
        }
        ControlCommand::QueueClear => {
            state.clear_queue();
            let _ = reply.send(ControlReply::ok(&QueueClearJson {
                cleared: true,
                queue_length: 0,
            }));
            true
        }
        ControlCommand::Open { paths } => {
            let mut decoded = Vec::with_capacity(paths.len());
            for raw in &paths {
                match decode_cli_path_arg(raw, None) {
                    Some(p) => decoded.push(p),
                    None => {
                        let _ = reply
                            .send(ControlReply::err(format!("unsupported path or URI: {raw}")));
                        return false;
                    }
                }
            }
            let summary = state.open_paths(decoded);
            let _ = reply.send(ControlReply::ok(&summary));
            true
        }
        ControlCommand::Show => {
            let key = tx.window_key().unwrap_or("main").to_owned();
            tx.focus_window(key);
            let _ = reply.send(ControlReply::ok(&ShowJson { shown: true }));
            false
        }
        ControlCommand::Quit => {
            let _ = reply.send(ControlReply::ok(&QuitJson { quitting: true }));
            tx.quit();
            false
        }
        ControlCommand::LibraryChanged => {
            state.request_reload_playlists(reply);
            false
        }
        ControlCommand::TracksChanged => {
            // The reload follows in the background; the CLI has nothing to wait for.
            state.request_reload_library();
            let _ = reply.send(ControlReply::ok(&LibraryChangedJson { reloaded: false }));
            false
        }
        ControlCommand::Scan => {
            if state.music_folders.is_empty() {
                let _ = reply.send(ControlReply::ok(&ForwardedScanJson {
                    forwarded: true,
                    started: false,
                    already_scanning: false,
                }));
                false
            } else if state.scan_progress.is_some() {
                let _ = reply.send(ControlReply::ok(&ForwardedScanJson {
                    forwarded: true,
                    started: false,
                    already_scanning: true,
                }));
                false
            } else {
                state.request_rescan();
                let _ = reply.send(ControlReply::ok(&ForwardedScanJson {
                    forwarded: true,
                    started: true,
                    already_scanning: false,
                }));
                true
            }
        }
        ControlCommand::FolderAdd { path } => {
            let dir = PathBuf::from(&path);
            let meta = match std::fs::metadata(&dir) {
                Ok(m) => m,
                Err(_) => {
                    let _ = reply.send(ControlReply::err(format!(
                        "directory not found: {}",
                        dir.display()
                    )));
                    return false;
                }
            };
            if !meta.is_dir() {
                let _ = reply.send(ControlReply::err(format!(
                    "not a directory: {}",
                    dir.display()
                )));
                return false;
            }
            let already_configured = match_configured_folder(&state.music_folders, &dir).is_some();
            state.add_music_folders(vec![dir]);
            let _ = reply.send(ControlReply::ok(&ForwardedFolderAddJson {
                path,
                already_configured,
                forwarded: true,
            }));
            true
        }
        ControlCommand::FolderRemove { path } => {
            let dir = PathBuf::from(&path);
            let Some(matched) = match_configured_folder(&state.music_folders, &dir) else {
                let _ = reply.send(ControlReply::err(format!(
                    "folder not found: {}",
                    dir.display()
                )));
                return false;
            };
            let matched_str = matched.to_string_lossy().into_owned();
            state.request_remove_folder(matched);
            let _ = reply.send(ControlReply::ok(&ForwardedFolderRemoveJson {
                path: matched_str,
                forwarded: true,
            }));
            true
        }
    }
}

fn match_configured_folder(folders: &[PathBuf], target: &std::path::Path) -> Option<PathBuf> {
    if let Some(exact) = folders.iter().find(|f| f.as_path() == target) {
        return Some(exact.clone());
    }
    let canon = std::fs::canonicalize(target).ok()?;
    folders
        .iter()
        .find(|f| std::fs::canonicalize(f).ok().as_ref() == Some(&canon))
        .cloned()
}

fn validate_track_ids(state: &State, raw_ids: &[i64]) -> Result<Vec<TrackId>, String> {
    let mut out = Vec::with_capacity(raw_ids.len());
    for &id in raw_ids {
        let tid = TrackId(id);
        if state.track(tid).is_none() {
            return Err(format!("track not found: {tid}"));
        }
        out.push(tid);
    }
    Ok(out)
}

/// Converts a slice of `PathBuf`s into UTF-8 lossy strings for `ControlCommand::Open`.
#[cfg(unix)]
pub fn paths_to_strings(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}
