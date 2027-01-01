//! Wrenn's core: the music library, folder scanner, play queue, search index, and helpers.
//!
//! This crate has no UI, audio, or platform dependencies. Everything here must be testable with
//! plain `cargo test`.

#![forbid(unsafe_code)]

pub mod cover;
pub mod cover_colors;
pub mod duration;
pub mod error;
pub mod library;
pub mod model;
pub mod paths;
pub mod playlist_format;
pub mod previous_covers;
pub mod queue;
pub mod rename;
pub mod scanner;
pub mod search;

pub use cover::{
    CoverChange, CoverData, CoverFit, CoverRemoval, CoverRestoration, CoverSource,
    SUPPORTED_COVER_EXTENSIONS, is_supported_cover_path, preview_cover_removal,
    preview_cover_restoration, remove_embedded_cover, remove_track_cover, restore_cover,
    set_embedded_cover, set_track_cover, song_picture,
};
pub use cover_colors::{CoverColors, HueChroma, cover_colors};
pub use duration::format_duration;
pub use error::{Error, Result};
pub use library::Library;
pub use model::{
    Album, AlbumId, Artist, CoverId, CoverInfo, FileState, NewPlaylistEntry, NewTrack, Playlist,
    PlaylistEntry, PlaylistId, Track, TrackId, UNKNOWN_ALBUM, UNKNOWN_ARTIST, UNKNOWN_TITLE,
    file_title,
};
#[cfg(unix)]
pub use paths::{
    ControlSocketPath, MAX_UNIX_SOCKET_PATH_BYTES, current_uid, validate_unix_socket_path_len,
};
pub use paths::{
    DataPaths, clean_lexical_path, decode_cli_path_arg, parse_data_dir_arg, resolve_absolute_path,
};
pub use playlist_format::{
    FINGERPRINT_BYTES, ImportReport, M3uEntry, M3uPathMode, MAX_IMPORT_DURATION_MS, MatchCounts,
    ParsedM3u, SUPPORTED_PLAYLIST_EXTENSIONS, WRENN_PLAYLIST_FORMAT, WRENN_PLAYLIST_VERSION,
    WrennPlaylist, WrennTrack, build_wrenn_playlist, export_m3u8, export_m3u8_to_file,
    export_m3u8_with_tracks, export_playlist_file, export_wrenn_to_file, fingerprint_file,
    format_rfc3339_utc, import_m3u_file, import_m3u_str, import_playlist_file, import_wrenn_file,
    import_wrenn_str, is_supported_playlist_path, match_wrenn_tracks, parse_m3u, parse_wrenn,
    serialize_wrenn,
};
pub use previous_covers::{
    DEFAULT_PREVIOUS_COVER_DAYS, MAX_PREVIOUS_COVER_DAYS, PreviousCover, PreviousCoverId,
    PreviousCovers, delete_all_previous_covers, delete_expired_previous_covers,
    delete_previous_cover, ensure_previous_cover_thumbnails, unix_now,
};
pub use queue::{Queue, Repeat};
pub use rename::{SongRename, rename_song, renamed_path, undo_song_rename};
pub use scanner::{
    SUPPORTED_EXTENSIONS, ScanProgress, ScanReport, is_supported_audio_path, scan, scan_cancellable,
};
pub use search::{
    SearchIndex, TrackSortColumn, cmp_ignore_case, fold_for_search, sort_track_indices,
};
