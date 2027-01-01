//! Core data model types for tracks, albums, artists, covers, and playlists.

use std::fmt;
use std::path::{Path, PathBuf};

/// Fallback title when both tags and file stem are unavailable.
pub const UNKNOWN_TITLE: &str = "Unknown title";
/// Fallback artist when the artist tag is missing or empty.
pub const UNKNOWN_ARTIST: &str = "Unknown artist";
/// Fallback album when both tags and parent directory name are unavailable.
pub const UNKNOWN_ALBUM: &str = "Unknown album";

/// Stable identifier for a track in the library database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId(pub i64);

impl fmt::Display for TrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier for an album in the library database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AlbumId(pub i64);

impl fmt::Display for AlbumId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier for a playlist in the library database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlaylistId(pub i64);

impl fmt::Display for PlaylistId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Content-addressed identifier (lowercase hex hash) for a deduplicated cover image.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CoverId(pub String);

impl CoverId {
    /// Returns the hex hash string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CoverId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An indexed audio track stored in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// Database primary key.
    pub id: TrackId,
    /// Path to the audio file on disk.
    pub path: PathBuf,
    /// The name Wrenn shows: the file's, without its extension. See [`file_title`].
    pub title: String,
    /// Title stored in the file (falls back to file stem). Playlists use it to find the song on
    /// another computer, where the file may have another name.
    pub tag_title: String,
    /// Track artist (falls back to [`UNKNOWN_ARTIST`]).
    pub artist: String,
    /// Album title (falls back to parent folder name).
    pub album: String,
    /// Album artist (falls back to `artist`).
    pub album_artist: String,
    /// Track number within the disc, if tagged.
    pub track_no: Option<u32>,
    /// Disc number, if tagged.
    pub disc_no: Option<u32>,
    /// Release year, if tagged.
    pub year: Option<i32>,
    /// Genre name, if tagged.
    pub genre: Option<String>,
    /// Audio duration in milliseconds.
    pub duration_ms: u64,
    /// File size in bytes at the time of the last scan.
    pub file_size: u64,
    /// File modification timestamp in nanoseconds since the Unix epoch.
    pub mtime: i64,
    /// Content hash of the track's cover thumbnail, if any.
    pub cover: Option<CoverId>,
    /// MusicBrainz recording ID, if tagged.
    pub mbid: Option<String>,
}

/// Track metadata ready to be inserted or updated in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTrack {
    /// Path to the audio file on disk.
    pub path: PathBuf,
    /// Title stored in the file (falls back to file stem).
    pub title: String,
    /// Track artist (falls back to [`UNKNOWN_ARTIST`]).
    pub artist: String,
    /// Album title (falls back to parent folder name).
    pub album: String,
    /// Album artist (falls back to `artist`).
    pub album_artist: String,
    /// Track number within the disc, if tagged.
    pub track_no: Option<u32>,
    /// Disc number, if tagged.
    pub disc_no: Option<u32>,
    /// Release year, if tagged.
    pub year: Option<i32>,
    /// Genre name, if tagged.
    pub genre: Option<String>,
    /// Audio duration in milliseconds.
    pub duration_ms: u64,
    /// File size in bytes.
    pub file_size: u64,
    /// File modification timestamp in nanoseconds since the Unix epoch.
    pub mtime: i64,
    /// Content hash of the track's cover thumbnail, if any.
    pub cover: Option<CoverId>,
    /// MusicBrainz recording ID, if tagged.
    pub mbid: Option<String>,
}

/// The name of a song: that of its file, without the extension.
pub fn file_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| UNKNOWN_TITLE.to_owned())
}

/// [`file_title`] for a playlist entry. Its path may come from another computer or be missing, in
/// which case it is called by its `stored` title.
pub(crate) fn entry_title(path: &Path, stored: &str) -> String {
    let raw = path.to_str().unwrap_or_default();
    let bytes = raw.as_bytes();
    let windows = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let name = match raw.rsplit_once('\\') {
        Some((_, name)) if windows => Path::new(name),
        _ => path,
    };
    if name.file_name().is_some() {
        file_title(name)
    } else {
        stored.to_owned()
    }
}

/// Fallback album name derived from the file's parent directory name.
pub fn fallback_album(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| UNKNOWN_ALBUM.to_owned())
}

/// An album aggregated from tracks sharing `(album, album_artist)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    /// Stable album identifier.
    pub id: AlbumId,
    /// Album title.
    pub title: String,
    /// Album artist.
    pub album_artist: String,
    /// Earliest tagged release year among the album's tracks, if any.
    pub year: Option<i32>,
    /// Number of tracks in the album.
    pub track_count: u32,
    /// Combined duration of all tracks in the album, in milliseconds.
    pub total_duration_ms: u64,
    /// Representative cover thumbnail for the album, if any track has one.
    pub cover: Option<CoverId>,
}

/// An artist summary aggregated across the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    /// Artist name.
    pub name: String,
    /// Number of distinct albums featuring this artist.
    pub album_count: u32,
    /// Number of tracks by this artist.
    pub track_count: u32,
}

/// A saved playlist header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// Stable playlist identifier.
    pub id: PlaylistId,
    /// Display name.
    pub name: String,
    /// Creation timestamp in seconds since the Unix epoch.
    pub created_at: i64,
    /// Last modification timestamp in seconds since the Unix epoch.
    pub updated_at: i64,
    /// Number of entries currently in the playlist.
    pub track_count: u32,
}

/// A single entry in a playlist.
///
/// Entries keep a snapshot of their metadata and path so they remain readable even if the
/// underlying track file is deleted from the library (`track_id == None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistEntry {
    /// Zero-based position in the playlist.
    pub position: u32,
    /// Linked library track, or `None` if the track is missing from the library.
    pub track_id: Option<TrackId>,
    /// Stored path to the track file.
    pub path: PathBuf,
    /// The name Wrenn shows: the file's, without its extension.
    pub title: String,
    /// Stored track title. See [`Track::tag_title`].
    pub tag_title: String,
    /// Stored track artist.
    pub artist: String,
    /// Stored album title.
    pub album: String,
    /// Stored duration in milliseconds.
    pub duration_ms: u64,
}

impl PlaylistEntry {
    /// Returns `true` when the entry no longer points to an indexed library track.
    pub fn is_missing(&self) -> bool {
        self.track_id.is_none()
    }
}

/// Input payload for adding or setting entries in a playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPlaylistEntry {
    /// Linked library track, or `None` for an unresolved/missing entry.
    pub track_id: Option<TrackId>,
    /// Path to the track file.
    pub path: PathBuf,
    /// Snapshot of the title stored in the file.
    pub title: String,
    /// Track artist snapshot.
    pub artist: String,
    /// Album title snapshot.
    pub album: String,
    /// Duration snapshot in milliseconds.
    pub duration_ms: u64,
}

impl NewPlaylistEntry {
    /// Creates a playlist entry snapshot from an indexed [`Track`].
    pub fn from_track(track: &Track) -> Self {
        Self {
            track_id: Some(track.id),
            path: track.path.clone(),
            title: track.tag_title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_ms: track.duration_ms,
        }
    }
}

/// Cached file identity used by the scanner to detect changes without re-reading tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileState {
    /// File size in bytes.
    pub file_size: u64,
    /// File modification timestamp in nanoseconds since the Unix epoch.
    pub mtime: i64,
}

/// Cover metadata stored in the `covers` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverInfo {
    /// Content hash identifier.
    pub id: CoverId,
    /// Thumbnail width in pixels.
    pub width: u32,
    /// Thumbnail height in pixels.
    pub height: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_called_what_its_file_is() {
        assert_eq!(file_title(Path::new("/m/01 - Hello.mp3")), "01 - Hello");
        assert_eq!(file_title(Path::new("/m/Vol. 2.flac")), "Vol. 2");
        let entry = |path: &str| entry_title(Path::new(path), "Stored");
        assert_eq!(entry("/m/01 - Hello.mp3"), "01 - Hello");
        assert_eq!(entry(r"C:\Music\01 - Hello.mp3"), "01 - Hello");
        #[cfg(not(windows))]
        assert_eq!(entry(r"/m/back\slash.mp3"), r"back\slash");
        assert_eq!(entry(""), "Stored");
    }
}
