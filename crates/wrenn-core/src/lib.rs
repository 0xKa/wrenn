//! Wrenn's core: the music library, folder scanner, play queue, search index, and helpers.
//!
//! This crate has no UI, audio, or platform dependencies. Everything here must be testable with
//! plain `cargo test`.

#![forbid(unsafe_code)]

pub mod duration;
pub mod error;
pub mod library;
pub mod model;
pub mod queue;
pub mod scanner;
pub mod search;

pub use duration::format_duration;
pub use error::{Error, Result};
pub use library::Library;
pub use model::{
    Album, AlbumId, Artist, CoverId, CoverInfo, FileState, NewPlaylistEntry, NewTrack, Playlist,
    PlaylistEntry, PlaylistId, Track, TrackId, UNKNOWN_ALBUM, UNKNOWN_ARTIST, UNKNOWN_TITLE,
};
pub use queue::{Queue, Repeat};
pub use scanner::{SUPPORTED_EXTENSIONS, ScanProgress, ScanReport, is_supported_audio_path, scan};
pub use search::{SearchIndex, fold_for_search};
