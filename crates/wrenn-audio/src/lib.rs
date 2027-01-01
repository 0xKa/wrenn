//! Audio playback abstraction and libmpv backend for Wrenn.
//!
//! Callers drive playback through the object-safe [`Player`] trait (non-blocking commands) and
//! receive state updates through a [`PlayerEvent`] callback invoked on the backend thread.

#![forbid(unsafe_code)]

pub mod error;
mod level;
mod loudness;
pub mod mpv;

use std::path::{Path, PathBuf};

pub use error::{Error, Result};
pub use loudness::{LOUDNESS_PARTS, measure_loudness};
pub use mpv::{MpvConfig, MpvPlayer};

/// Callback invoked from the player thread whenever a [`PlayerEvent`] occurs.
pub type EventCallback = Box<dyn Fn(PlayerEvent) + Send>;

/// Events emitted by a [`Player`] backend to notify the application of playback changes.
///
/// Every track/playback-lifecycle event carries the `generation` ID passed to the [`Player::load`]
/// call that started the playback chain (and stays constant across gapless
/// [`PlayerEvent::TrackAdvanced`] transitions), so callers can drop stale events from superseded
/// loads or stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    /// The file has loaded and its duration is known.
    Loaded {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
        /// Path of the loaded audio file.
        path: PathBuf,
        /// Duration of the audio file in milliseconds.
        duration_ms: u64,
    },
    /// Current playback position in milliseconds.
    ///
    /// Throttled to at most ~5 updates per second while playing, plus an immediate update after a
    /// seek finishes.
    Position {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
        /// Current playback position in milliseconds.
        position_ms: u64,
    },
    /// Playback is active.
    Playing {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
    },
    /// Playback is paused.
    Paused {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
    },
    /// The backend advanced gaplessly to the preloaded next track.
    ///
    /// The application should advance its queue and call [`Player::set_next`] with the following
    /// track.
    TrackAdvanced {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
        /// Path of the track that is now playing.
        path: PathBuf,
    },
    /// The current track reached the end naturally and no next track was preloaded.
    Ended {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
    },
    /// A track could not be opened or decoded.
    ///
    /// The backend stops playback without auto-advancing to any preloaded next track; the caller
    /// decides whether to skip or stop. Subsequent [`Player::load`] calls recover cleanly.
    Error {
        /// Generation ID of the [`Player::load`] call this event belongs to.
        generation: u64,
        /// Path of the file associated with the error, if known.
        path: PathBuf,
        /// `true` when the failure happened while advancing gaplessly to the preloaded next track
        /// (without a preceding [`PlayerEvent::TrackAdvanced`]).
        next_track: bool,
        /// Human-readable error description.
        message: String,
    },
    /// Playback volume echo (`0..=100`).
    Volume(u8),
    /// Mute state echo.
    Muted(bool),
}

impl PlayerEvent {
    /// Returns the [`Player::load`] generation ID associated with this event, or `None` for
    /// mixer-only events ([`PlayerEvent::Volume`], [`PlayerEvent::Muted`]).
    pub fn generation(&self) -> Option<u64> {
        match *self {
            Self::Loaded { generation, .. }
            | Self::Position { generation, .. }
            | Self::Playing { generation }
            | Self::Paused { generation }
            | Self::TrackAdvanced { generation, .. }
            | Self::Ended { generation }
            | Self::Error { generation, .. } => Some(generation),
            Self::Volume(_) | Self::Muted(_) => None,
        }
    }
}

/// Object-safe, non-blocking command interface for an audio playback backend.
///
/// Implementations own any audio I/O on a dedicated background thread so callers (such as the UI
/// thread) never block on disk or audio operations.
pub trait Player: Send {
    /// Loads `path` immediately, replacing any currently playing or preloaded track.
    ///
    /// `generation` is an opaque monotonically increasing tag echoed on all playback events
    /// produced by this load (and any gapless [`PlayerEvent::TrackAdvanced`] transitions from it)
    /// until the next `load` or [`Player::stop`].
    ///
    /// When `start_paused` is `true`, the track loads in the paused state without starting audio
    /// output until [`Player::play`] or [`Player::toggle`] is called.
    ///
    /// `level` (`0..=100`) is this track's own volume, on top of [`Player::set_volume`]. It belongs
    /// to the track's audio, so it never leaks into the track before or after it.
    fn load(&self, path: &Path, start_paused: bool, generation: u64, level: u8);

    /// Sets or clears the next track to preload for gapless playback after the current track, with
    /// its level (see [`Player::load`]).
    fn set_next(&self, next: Option<(&Path, u8)>);

    /// Changes the level of the track at `path`, if it is the current one. Playback may have moved on
    /// to the next track before the caller heard of it, and that one has its own level. A change is
    /// heard at once.
    fn set_level(&self, path: &Path, level: u8);

    /// The file at `from` is now at `to`. A track that is playing plays on, and `to` is what
    /// [`Player::set_level`] and later events call it. For the next track, call
    /// [`Player::set_next`] again.
    fn renamed(&self, from: &Path, to: &Path);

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

    /// Sets the volume of the whole output (`0..=100`; values above `100` are clamped to `100`).
    /// It is heard at once, also in what is left of a previous track.
    fn set_volume(&self, volume: u8);

    /// Sets whether audio output is muted.
    fn set_muted(&self, muted: bool);
}
