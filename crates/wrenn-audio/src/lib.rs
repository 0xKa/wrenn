//! Audio playback abstraction and libmpv backend for Wrenn.
//!
//! Callers drive playback through the object-safe [`Player`] trait (non-blocking commands) and
//! receive state updates through a [`PlayerEvent`] callback invoked on the backend thread.

#![forbid(unsafe_code)]

pub mod error;
pub mod mpv;

use std::path::{Path, PathBuf};

pub use error::{Error, Result};
pub use mpv::{MpvConfig, MpvPlayer};

/// Callback invoked from the player thread whenever a [`PlayerEvent`] occurs.
pub type EventCallback = Box<dyn Fn(PlayerEvent) + Send>;

/// Events emitted by a [`Player`] backend to notify the application of playback changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    /// The file has loaded and its duration is known.
    Loaded {
        /// Path of the loaded audio file.
        path: PathBuf,
        /// Duration of the audio file in milliseconds.
        duration_ms: u64,
    },
    /// Current playback position in milliseconds.
    ///
    /// Throttled to at most ~5 updates per second while playing, plus an immediate update after a
    /// seek finishes.
    Position(u64),
    /// Playback is active.
    Playing,
    /// Playback is paused.
    Paused,
    /// The backend advanced gaplessly to the preloaded next track.
    ///
    /// The application should advance its queue and call [`Player::set_next`] with the following
    /// track.
    TrackAdvanced {
        /// Path of the track that is now playing.
        path: PathBuf,
    },
    /// The current track reached the end naturally and no next track was preloaded.
    Ended,
    /// A file could not be opened or decoded, or a playback command failed.
    ///
    /// The player remains usable after an error; subsequent [`Player::load`] calls recover cleanly.
    Error {
        /// Path of the file associated with the error, if known.
        path: PathBuf,
        /// Human-readable error description.
        message: String,
    },
    /// Playback volume echo (`0..=100`).
    Volume(u8),
    /// Mute state echo.
    Muted(bool),
}

/// Object-safe, non-blocking command interface for an audio playback backend.
///
/// Implementations own any audio I/O on a dedicated background thread so callers (such as the UI
/// thread) never block on disk or audio operations.
pub trait Player: Send {
    /// Loads `path` immediately, replacing any currently playing or preloaded track.
    ///
    /// When `start_paused` is `true`, the track loads in the paused state without starting audio
    /// output until [`Player::play`] or [`Player::toggle`] is called.
    fn load(&self, path: &Path, start_paused: bool);

    /// Sets or clears the next track to preload for gapless playback after the current track.
    fn set_next(&self, path: Option<&Path>);

    /// Resumes playback if paused.
    fn play(&self);

    /// Pauses playback if playing.
    fn pause(&self);

    /// Toggles between playing and paused.
    fn toggle(&self);

    /// Stops playback and clears the current and preloaded tracks.
    fn stop(&self);

    /// Seeks to an absolute position in milliseconds within the current track.
    fn seek(&self, position_ms: u64);

    /// Sets the playback volume (`0..=100`; values above `100` are clamped to `100`).
    fn set_volume(&self, volume: u8);

    /// Sets whether audio output is muted.
    fn set_muted(&self, muted: bool);
}
