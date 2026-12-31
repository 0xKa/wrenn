//! Error types for `wrenn-core`.

use std::path::PathBuf;

use crate::model::{PlaylistId, TrackId};

/// Errors returned by `wrenn-core` operations.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A SQLite operation failed.
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    /// A filesystem or I/O operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// The database file was created by a newer version of Wrenn.
    #[error("database schema version {found} is newer than supported version {supported}")]
    UnsupportedSchemaVersion {
        /// Schema version stored in the database.
        found: u32,
        /// Highest schema version this build understands.
        supported: u32,
    },

    /// A path could not be represented as UTF-8 for storage.
    #[error("path is not valid UTF-8: {}", .0.display())]
    InvalidPath(PathBuf),

    /// A setting stored in the database could not be parsed.
    #[error("corrupt setting '{key}': {reason}")]
    InvalidSetting {
        /// Setting key.
        key: String,
        /// Explanation of the parse failure.
        reason: String,
    },

    /// A playlist with the requested identifier does not exist.
    #[error("playlist not found: {0}")]
    PlaylistNotFound(PlaylistId),

    /// A track with the requested identifier does not exist.
    #[error("track not found: {0}")]
    TrackNotFound(TrackId),

    /// An image can't be used as a cover.
    #[error("{0}")]
    CoverImage(String),

    /// An audio file's embedded cover can't be changed. The file is unchanged.
    #[error("{0}")]
    CoverWrite(String),

    /// The audio file has no embedded cover to remove.
    #[error("this song has no cover of its own to remove")]
    NoEmbeddedCover,

    /// The song's last cover change isn't saved (anymore), so it can't be undone.
    #[error("there is no previous cover to restore for this song")]
    NoPreviousCover,

    /// The song's cover isn't the one Wrenn put there, so restoring would overwrite it.
    #[error("another app changed this song's cover, so it was left as it is")]
    CoverChangedElsewhere,

    /// A song can't be renamed. Its file is unchanged.
    #[error("{0}")]
    Rename(String),

    /// A position or index was outside the valid range.
    #[error("index {index} out of bounds for length {len}")]
    IndexOutOfBounds {
        /// The requested index.
        index: usize,
        /// The current collection length.
        len: usize,
    },

    /// A `.wrenn` playlist file could not be parsed or had an invalid format header.
    #[error("invalid playlist file: {0}")]
    InvalidPlaylist(String),

    /// A `.wrenn` playlist file declares a higher format version than this build supports.
    #[error("playlist format version {found} is newer than supported version {supported}")]
    UnsupportedPlaylistVersion {
        /// Version number found in the playlist file.
        found: u32,
        /// Highest `.wrenn` playlist version this build supports.
        supported: u32,
    },
}

/// Convenience result alias using [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
