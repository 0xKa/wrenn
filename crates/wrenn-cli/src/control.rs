//! Control socket protocol types, framing, validation, and Unix domain socket client.
//!
//! Protocol: one request per connection, newline-terminated JSON, followed by one
//! newline-terminated JSON reply.
//!
//! - Request: `{"v":1,"cmd":"<name>", ...args}\n` (at most [`MAX_REQUEST_BYTES`] bytes).
//! - Reply: `{"ok":true,"result":...}\n` or `{"ok":false,"error":"..."}\n`.

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
/// Windows has Unix sockets too, but not yet in the standard library.
#[cfg(windows)]
pub use uds_windows::{UnixListener, UnixStream};

use crate::output::TrackJson;

/// Current control protocol version.
pub const PROTOCOL_VERSION: u32 = 1;

/// Maximum accepted request size in bytes (64 KiB, including trailing newline).
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// Maximum reply size accepted by the client (64 MiB, enough for very large queues).
pub const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

/// Read/write timeout applied to client connections.
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum accepted seek position or relative delta in milliseconds (1 year, matching
/// `wrenn_core::MAX_IMPORT_DURATION_MS`).
pub const MAX_SEEK_MS: u64 = wrenn_core::MAX_IMPORT_DURATION_MS;

/// User-facing error message when no Wrenn instance is listening on the control socket.
pub const NOT_RUNNING_MESSAGE: &str = "Wrenn isn't running";

/// Shuffle setting accepted by `wrenn shuffle [on|off|toggle]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShuffleMode {
    On,
    Off,
    Toggle,
}

/// Repeat mode used in both requests (`wrenn repeat [off|all|one]`) and replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }
}

impl From<wrenn_core::Repeat> for RepeatMode {
    fn from(r: wrenn_core::Repeat) -> Self {
        match r {
            wrenn_core::Repeat::Off => Self::Off,
            wrenn_core::Repeat::All => Self::All,
            wrenn_core::Repeat::One => Self::One,
        }
    }
}

impl From<RepeatMode> for wrenn_core::Repeat {
    fn from(r: RepeatMode) -> Self {
        match r {
            RepeatMode::Off => Self::Off,
            RepeatMode::All => Self::All,
            RepeatMode::One => Self::One,
        }
    }
}

/// Coarse playback state returned by `wrenn status` and transport commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStateJson {
    Playing,
    Paused,
    Stopped,
}

impl PlaybackStateJson {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }
}

/// Typed command sent over the control socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum ControlCommand {
    Status,
    Play {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track_ids: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        album_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        playlist: Option<String>,
    },
    Pause,
    Toggle,
    Stop,
    Next,
    Prev,
    Seek {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_ms: Option<i64>,
    },
    Volume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<i16>,
    },
    Shuffle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<ShuffleMode>,
    },
    Repeat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<RepeatMode>,
    },
    Queue,
    QueueAdd {
        track_ids: Vec<i64>,
    },
    QueueNext {
        track_ids: Vec<i64>,
    },
    QueueRemove {
        position: usize,
    },
    QueueClear,
    Open {
        paths: Vec<String>,
    },
    Show,
    Quit,
    LibraryChanged,
    TracksChanged,
    Scan,
    FolderAdd {
        path: String,
    },
    FolderRemove {
        path: String,
    },
}

#[derive(Serialize)]
struct WireRequest<'a> {
    v: u32,
    #[serde(flatten)]
    command: &'a ControlCommand,
}

/// Reply returned by the running Wrenn instance for one control request.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlReply {
    Ok(Value),
    Err(String),
}

impl ControlReply {
    /// Serializes `value` into a success reply (`{"ok":true,"result":...}`).
    pub fn ok<T: Serialize>(value: &T) -> Self {
        match serde_json::to_value(value) {
            Ok(v) => Self::Ok(v),
            Err(err) => Self::Err(format!("failed to encode reply: {err}")),
        }
    }

    /// Constructs an error reply (`{"ok":false,"error":"..."}`).
    pub fn err(message: impl Into<String>) -> Self {
        Self::Err(message.into())
    }
}

#[derive(Serialize)]
struct WireOk<'a> {
    ok: bool,
    result: &'a Value,
}

#[derive(Serialize)]
struct WireErr<'a> {
    ok: bool,
    error: &'a str,
}

#[derive(Deserialize)]
struct WireReply {
    ok: bool,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<String>,
}

// ---- Typed reply payloads ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanProgressJson {
    pub scanned: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusJson {
    pub state: PlaybackStateJson,
    pub track: Option<TrackJson>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: u8,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// 1-based position of the current track in active playback order (`None` when stopped).
    pub queue_position: Option<usize>,
    pub queue_length: usize,
    pub scanning: Option<ScanProgressJson>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeJson {
    pub volume: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShuffleJson {
    pub shuffle: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatJson {
    pub repeat: RepeatMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueEntryJson {
    /// 1-based position in active playback order.
    pub position: usize,
    pub current: bool,
    pub track: TrackJson,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueJson {
    /// 1-based position of the current track in active playback order (`None` when stopped).
    pub current_position: Option<usize>,
    pub length: usize,
    pub entries: Vec<QueueEntryJson>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueMutateJson {
    pub added: usize,
    pub queue_length: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueRemoveJson {
    pub removed_position: usize,
    pub queue_length: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueClearJson {
    pub cleared: bool,
    pub queue_length: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenJson {
    pub opened: usize,
    pub audio: usize,
    pub playlists: usize,
    pub folders: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowJson {
    pub shown: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuitJson {
    pub quitting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryChangedJson {
    pub reloaded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedScanJson {
    pub forwarded: bool,
    pub started: bool,
    pub already_scanning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedFolderAddJson {
    pub path: String,
    pub already_configured: bool,
    pub forwarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedFolderRemoveJson {
    pub path: String,
    pub forwarded: bool,
}

// ---- Framing & validation (never panics on untrusted bytes) --------------------------------

/// Encodes `cmd` into a single newline-terminated JSON request line, rejecting requests that
/// would exceed [`MAX_REQUEST_BYTES`].
pub fn encode_request(cmd: &ControlCommand) -> Result<String, String> {
    let mut line = serde_json::to_string(&WireRequest {
        v: PROTOCOL_VERSION,
        command: cmd,
    })
    .map_err(|err| format!("failed to serialize request: {err}"))?;
    line.push('\n');
    if line.len() > MAX_REQUEST_BYTES {
        return Err(format!(
            "request exceeds {MAX_REQUEST_BYTES} byte limit ({} bytes)",
            line.len()
        ));
    }
    Ok(line)
}

/// Parses and validates a single newline-terminated JSON request line received on the server.
pub fn parse_request_line(raw: &[u8]) -> Result<ControlCommand, String> {
    if raw.len() > MAX_REQUEST_BYTES {
        return Err(format!("request exceeds {MAX_REQUEST_BYTES} byte limit"));
    }
    let text = std::str::from_utf8(raw).map_err(|_| "request is not valid UTF-8".to_owned())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty request".to_owned());
    }

    let mut value: Value =
        serde_json::from_str(trimmed).map_err(|err| format!("invalid JSON request: {err}"))?;
    let Some(obj) = value.as_object_mut() else {
        return Err("request must be a JSON object".to_owned());
    };

    let Some(v_val) = obj.remove("v") else {
        return Err("missing protocol version field \"v\"".to_owned());
    };
    let Some(v_num) = v_val.as_u64() else {
        return Err("protocol version \"v\" must be an integer".to_owned());
    };
    if v_num != u64::from(PROTOCOL_VERSION) {
        return Err(format!(
            "unsupported protocol version: {v_num} (expected {PROTOCOL_VERSION})"
        ));
    }

    let cmd_name = match obj.get("cmd").and_then(Value::as_str) {
        Some(name) if !name.is_empty() => name.to_owned(),
        Some(_) => return Err("command name \"cmd\" cannot be empty".to_owned()),
        None => return Err("missing string field \"cmd\"".to_owned()),
    };

    let known = matches!(
        cmd_name.as_str(),
        "status"
            | "play"
            | "pause"
            | "toggle"
            | "stop"
            | "next"
            | "prev"
            | "seek"
            | "volume"
            | "shuffle"
            | "repeat"
            | "queue"
            | "queue-add"
            | "queue-next"
            | "queue-remove"
            | "queue-clear"
            | "open"
            | "show"
            | "quit"
            | "library-changed"
            | "tracks-changed"
            | "scan"
            | "folder-add"
            | "folder-remove"
    );
    if !known {
        return Err(format!("unknown command: {cmd_name}"));
    }

    let cmd: ControlCommand = serde_json::from_value(value)
        .map_err(|err| format!("invalid arguments for {cmd_name}: {err}"))?;
    validate_command(&cmd)?;
    Ok(cmd)
}

fn validate_command(cmd: &ControlCommand) -> Result<(), String> {
    let max_seek_delta = i64::try_from(MAX_SEEK_MS).unwrap_or(i64::MAX);
    match cmd {
        ControlCommand::Play {
            track_ids,
            album_id,
            playlist,
        } => {
            let modes = usize::from(track_ids.is_some())
                + usize::from(album_id.is_some())
                + usize::from(playlist.is_some());
            if modes > 1 {
                return Err(
                    "play accepts at most one of track_ids, album_id, or playlist".to_owned(),
                );
            }
            if let Some(ids) = track_ids {
                if ids.is_empty() {
                    return Err("play track_ids cannot be empty".to_owned());
                }
                if ids.iter().any(|&id| id <= 0) {
                    return Err("track IDs must be positive integers".to_owned());
                }
            }
            if album_id.is_some_and(|id| id <= 0) {
                return Err("album_id must be a positive integer".to_owned());
            }
            if playlist.as_deref().is_some_and(|s| s.trim().is_empty()) {
                return Err("play playlist cannot be empty".to_owned());
            }
        }
        ControlCommand::Seek {
            position_ms,
            delta_ms,
        } => {
            if position_ms.is_some() == delta_ms.is_some() {
                return Err("seek requires exactly one of position_ms or delta_ms".to_owned());
            }
            if position_ms.is_some_and(|ms| ms > MAX_SEEK_MS) {
                return Err(format!("seek position_ms exceeds maximum ({MAX_SEEK_MS})"));
            }
            if delta_ms.is_some_and(|d| !(-max_seek_delta..=max_seek_delta).contains(&d)) {
                return Err(format!(
                    "seek delta_ms must be between -{max_seek_delta} and {max_seek_delta}"
                ));
            }
        }
        ControlCommand::Volume { value, delta } => {
            if value.is_some() && delta.is_some() {
                return Err("volume accepts at most one of value or delta".to_owned());
            }
            if value.is_some_and(|v| v > 100) {
                return Err("volume must be between 0 and 100".to_owned());
            }
            if delta.is_some_and(|d| !(-100..=100).contains(&d)) {
                return Err("volume delta must be between -100 and 100".to_owned());
            }
        }
        ControlCommand::QueueAdd { track_ids } | ControlCommand::QueueNext { track_ids } => {
            if track_ids.is_empty() {
                return Err("track_ids cannot be empty".to_owned());
            }
            if track_ids.iter().any(|&id| id <= 0) {
                return Err("track IDs must be positive integers".to_owned());
            }
        }
        ControlCommand::QueueRemove { position } => {
            if *position == 0 {
                return Err("position must be 1 or greater (positions are 1-based)".to_owned());
            }
        }
        ControlCommand::Open { paths } => {
            if paths.is_empty() {
                return Err("open requires at least one path".to_owned());
            }
        }
        ControlCommand::FolderAdd { path } | ControlCommand::FolderRemove { path } => {
            if path.trim().is_empty() {
                return Err("folder path cannot be empty".to_owned());
            }
        }
        ControlCommand::Status
        | ControlCommand::Pause
        | ControlCommand::Toggle
        | ControlCommand::Stop
        | ControlCommand::Next
        | ControlCommand::Prev
        | ControlCommand::Shuffle { .. }
        | ControlCommand::Repeat { .. }
        | ControlCommand::Queue
        | ControlCommand::QueueClear
        | ControlCommand::Show
        | ControlCommand::Quit
        | ControlCommand::LibraryChanged
        | ControlCommand::TracksChanged
        | ControlCommand::Scan => {}
    }
    Ok(())
}

/// Encodes `reply` into a single newline-terminated JSON line.
pub fn encode_reply(reply: &ControlReply) -> String {
    let encoded = match reply {
        ControlReply::Ok(result) => serde_json::to_string(&WireOk { ok: true, result }),
        ControlReply::Err(error) => serde_json::to_string(&WireErr { ok: false, error }),
    };
    let mut line = encoded
        .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"internal encoding error\"}".to_owned());
    line.push('\n');
    line
}

/// Parses a single newline-terminated JSON reply line received by the client.
pub fn parse_reply_line(raw: &[u8]) -> Result<ControlReply, String> {
    if raw.len() > MAX_REPLY_BYTES {
        return Err("reply exceeds maximum size limit".to_owned());
    }
    let text = std::str::from_utf8(raw).map_err(|_| "reply is not valid UTF-8".to_owned())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty reply from Wrenn".to_owned());
    }
    let wire: WireReply =
        serde_json::from_str(trimmed).map_err(|err| format!("invalid JSON reply: {err}"))?;
    if wire.ok {
        Ok(ControlReply::Ok(wire.result.unwrap_or(Value::Null)))
    } else {
        Ok(ControlReply::Err(
            wire.error
                .unwrap_or_else(|| "unknown error from Wrenn".to_owned()),
        ))
    }
}

// ---- Client --------------------------------------------------------------------------------

/// Error returned when communicating with a running Wrenn instance over its control socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// No running Wrenn instance is listening on the socket.
    NotRunning,
    /// The running Wrenn instance returned `{"ok":false,"error":...}`.
    Remote(String),
    /// Socket permission, I/O, timeout, or malformed protocol response error.
    Protocol(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunning => f.write_str(NOT_RUNNING_MESSAGE),
            Self::Remote(msg) | Self::Protocol(msg) => f.write_str(msg),
        }
    }
}

/// Sends `cmd` to the running Wrenn instance for `data_dir` (or the default runtime socket when
/// `data_dir` is `None`).
pub fn send_command(data_dir: Option<&Path>, cmd: &ControlCommand) -> Result<Value, ClientError> {
    let socket = wrenn_core::ControlSocketPath::resolve(data_dir)
        .map_err(|err| ClientError::Protocol(err.to_string()))?;
    match socket.validate_dir_for_client() {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ClientError::NotRunning);
        }
        Err(err) => return Err(ClientError::Protocol(err.to_string())),
    }
    send_command_to_path(&socket.path, cmd)
}

/// Sends `cmd` directly to a specific Unix domain socket path (used by tests and single-instance
/// forwarding).
pub fn send_command_to_path(
    socket_path: &Path,
    cmd: &ControlCommand,
) -> Result<Value, ClientError> {
    use std::io::{self, BufRead, BufReader, Read, Write};

    wrenn_core::validate_unix_socket_path_len(socket_path)
        .map_err(|err| ClientError::Protocol(err.to_string()))?;

    let mut stream = match UnixStream::connect(socket_path) {
        Ok(s) => s,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(ClientError::NotRunning);
        }
        // Without the folder of the socket, Windows says the network is down.
        Err(_) if is_missing(socket_path) => return Err(ClientError::NotRunning),
        Err(err) => return Err(ClientError::Protocol(format!("failed to connect: {err}"))),
    };

    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));

    let request = encode_request(cmd).map_err(ClientError::Protocol)?;
    stream
        .write_all(request.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|err| ClientError::Protocol(format!("failed to send request: {err}")))?;

    let mut reader = BufReader::new(stream.take((MAX_REPLY_BYTES + 1) as u64));
    let mut buf = Vec::new();
    let n = reader.read_until(b'\n', &mut buf).map_err(|err| {
        if matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ) {
            ClientError::Protocol("timed out waiting for reply from Wrenn".to_owned())
        } else {
            ClientError::Protocol(format!("failed to read reply: {err}"))
        }
    })?;
    if n == 0 {
        return Err(ClientError::Protocol(
            "Wrenn closed the connection without replying".to_owned(),
        ));
    }
    if buf.len() > MAX_REPLY_BYTES {
        return Err(ClientError::Protocol(
            "reply exceeded maximum size limit".to_owned(),
        ));
    }

    match parse_reply_line(&buf).map_err(ClientError::Protocol)? {
        ControlReply::Ok(val) => Ok(val),
        ControlReply::Err(msg) => Err(ClientError::Remote(msg)),
    }
}

fn is_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// Sends `cmd` and deserializes the `result` JSON into `T`.
pub fn send_typed<T: DeserializeOwned>(
    data_dir: Option<&Path>,
    cmd: &ControlCommand,
) -> Result<T, ClientError> {
    let val = send_command(data_dir, cmd)?;
    serde_json::from_value(val)
        .map_err(|err| ClientError::Protocol(format!("unexpected reply payload: {err}")))
}

/// Sends `cmd` to `socket_path` and deserializes the `result` JSON into `T`.
pub fn send_typed_to_path<T: DeserializeOwned>(
    socket_path: &Path,
    cmd: &ControlCommand,
) -> Result<T, ClientError> {
    let val = send_command_to_path(socket_path, cmd)?;
    serde_json::from_value(val)
        .map_err(|err| ClientError::Protocol(format!("unexpected reply payload: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_parses_requests_round_trip() {
        let cases = vec![
            ControlCommand::Status,
            ControlCommand::Play {
                track_ids: None,
                album_id: None,
                playlist: None,
            },
            ControlCommand::Play {
                track_ids: Some(vec![1, 2, 3]),
                album_id: None,
                playlist: None,
            },
            ControlCommand::Play {
                track_ids: None,
                album_id: Some(7),
                playlist: None,
            },
            ControlCommand::Play {
                track_ids: None,
                album_id: None,
                playlist: Some("Late Night".to_owned()),
            },
            ControlCommand::Pause,
            ControlCommand::Toggle,
            ControlCommand::Stop,
            ControlCommand::Next,
            ControlCommand::Prev,
            ControlCommand::Seek {
                position_ms: Some(90_000),
                delta_ms: None,
            },
            ControlCommand::Seek {
                position_ms: None,
                delta_ms: Some(-10_000),
            },
            ControlCommand::Volume {
                value: None,
                delta: None,
            },
            ControlCommand::Volume {
                value: Some(40),
                delta: None,
            },
            ControlCommand::Volume {
                value: None,
                delta: Some(-5),
            },
            ControlCommand::Shuffle {
                mode: Some(ShuffleMode::Toggle),
            },
            ControlCommand::Repeat {
                mode: Some(RepeatMode::All),
            },
            ControlCommand::Queue,
            ControlCommand::QueueAdd {
                track_ids: vec![4, 5],
            },
            ControlCommand::QueueNext { track_ids: vec![6] },
            ControlCommand::QueueRemove { position: 2 },
            ControlCommand::QueueClear,
            ControlCommand::Open {
                paths: vec!["/music/a.flac".to_owned()],
            },
            ControlCommand::Show,
            ControlCommand::Quit,
            ControlCommand::LibraryChanged,
            ControlCommand::TracksChanged,
            ControlCommand::Scan,
            ControlCommand::FolderAdd {
                path: "/music/Jazz".to_owned(),
            },
            ControlCommand::FolderRemove {
                path: "/music/Jazz".to_owned(),
            },
        ];

        for cmd in cases {
            let line = encode_request(&cmd).unwrap();
            assert!(line.ends_with('\n'));
            assert!(line.contains("\"v\":1"));
            let parsed = parse_request_line(line.as_bytes()).unwrap();
            assert_eq!(parsed, cmd);
        }
    }

    #[test]
    fn rejects_oversized_unknown_version_and_unknown_commands() {
        // Size limit (> 64 KiB)
        let big = format!(
            "{{\"v\":1,\"cmd\":\"open\",\"paths\":[\"{}\"]}}\n",
            "a".repeat(MAX_REQUEST_BYTES)
        );
        assert!(big.len() > MAX_REQUEST_BYTES);
        assert!(
            parse_request_line(big.as_bytes())
                .unwrap_err()
                .contains("limit")
        );
        assert!(
            encode_request(&ControlCommand::Open {
                paths: vec!["a".repeat(MAX_REQUEST_BYTES)],
            })
            .is_err()
        );

        // Missing or wrong version
        assert!(
            parse_request_line(br#"{"cmd":"status"}"#)
                .unwrap_err()
                .contains("version")
        );
        assert!(
            parse_request_line(br#"{"v":2,"cmd":"status"}"#)
                .unwrap_err()
                .contains("unsupported protocol version")
        );
        assert!(
            parse_request_line(br#"{"v":0,"cmd":"status"}"#)
                .unwrap_err()
                .contains("unsupported protocol version")
        );

        // Unknown command
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"self-destruct"}"#)
                .unwrap_err()
                .contains("unknown command")
        );

        // Semantic validation errors
        assert!(parse_request_line(br#"{"v":1,"cmd":"seek"}"#).is_err());
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"seek","position_ms":1000,"delta_ms":500}"#)
                .is_err()
        );
        assert!(parse_request_line(br#"{"v":1,"cmd":"volume","value":101}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"volume","delta":32767}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"volume","delta":-101}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"volume","delta":101}"#).is_err());
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"seek","position_ms":18446744073709551615}"#)
                .is_err()
        );
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"seek","delta_ms":-9223372036854775808}"#).is_err()
        );
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"seek","delta_ms":9223372036854775807}"#).is_err()
        );
        assert!(parse_request_line(br#"{"v":1,"cmd":"play","track_ids":[0]}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"play","track_ids":[-5]}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"play","album_id":0}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"queue-add","track_ids":[0]}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"queue-next","track_ids":[-1]}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"queue-remove","position":0}"#).is_err());
        assert!(parse_request_line(br#"{"v":1,"cmd":"queue-add","track_ids":[]}"#).is_err());
        assert!(
            parse_request_line(br#"{"v":1,"cmd":"play","track_ids":[1],"album_id":2}"#).is_err()
        );
        assert!(parse_request_line(b"\xff\xfe\n").is_err());
        assert!(parse_request_line(b"[]\n").is_err());
    }

    #[test]
    fn encodes_and_parses_replies() {
        let ok_line = encode_reply(&ControlReply::ok(&VolumeJson {
            volume: 42,
            muted: false,
        }));
        assert!(ok_line.ends_with('\n'));
        let parsed_ok = parse_reply_line(ok_line.as_bytes()).unwrap();
        assert_eq!(
            parsed_ok,
            ControlReply::Ok(serde_json::json!({"volume": 42, "muted": false}))
        );

        let err_line = encode_reply(&ControlReply::err("track not found: 99"));
        assert!(err_line.ends_with('\n'));
        let parsed_err = parse_reply_line(err_line.as_bytes()).unwrap();
        assert_eq!(
            parsed_err,
            ControlReply::Err("track not found: 99".to_owned())
        );
    }

    #[test]
    fn client_returns_not_running_for_missing_socket() {
        let tmp = tempfile::tempdir().unwrap();
        let sock = tmp.path().join("control.sock");
        let err = send_command_to_path(&sock, &ControlCommand::Status).unwrap_err();
        assert_eq!(err, ClientError::NotRunning);
        let no_folder = tmp.path().join("missing").join("control.sock");
        let err = send_command_to_path(&no_folder, &ControlCommand::Status).unwrap_err();
        assert_eq!(err, ClientError::NotRunning);

        let long_sock = Path::new("/tmp").join("a".repeat(120)).join("control.sock");
        let long_err = send_command_to_path(&long_sock, &ControlCommand::Status).unwrap_err();
        match long_err {
            ClientError::Protocol(msg) => {
                assert!(msg.contains("byte limit"), "msg={msg}");
            }
            other => panic!("expected Protocol error for oversized socket path, got {other:?}"),
        }
    }
}
