//! Wrenn's portable `.wrenn` playlist format (v1), M3U8 import/export, and resilient track
//! matching across moved libraries, renames, and machines.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::{
    NewPlaylistEntry, Playlist, PlaylistEntry, PlaylistId, Track, TrackId, UNKNOWN_ARTIST,
    file_title,
};
use crate::search::fold_for_search;

/// Format identifier written to every `.wrenn` playlist file.
pub const WRENN_PLAYLIST_FORMAT: &str = "wrenn-playlist";

/// Current major version of the `.wrenn` playlist format.
pub const WRENN_PLAYLIST_VERSION: u32 = 1;

/// Number of leading bytes hashed for audio file fingerprints (64 KiB).
pub const FINGERPRINT_BYTES: usize = 64 * 1024;

/// Maximum duration tolerance (milliseconds) when matching tracks by metadata.
pub const METADATA_DURATION_TOLERANCE_MS: u64 = 2_000;

/// Upper bound applied to imported track durations (1 year in milliseconds) so crafted playlist
/// files cannot trigger integer overflows in total duration calculations.
pub const MAX_IMPORT_DURATION_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

/// Playlist file extensions recognized for import and drag-and-drop (case-insensitive).
pub const SUPPORTED_PLAYLIST_EXTENSIONS: &[&str] = &["wrenn", "m3u", "m3u8"];

/// Returns `true` if `path` has a supported playlist extension (`.wrenn`, `.m3u`, `.m3u8`).
pub fn is_supported_playlist_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SUPPORTED_PLAYLIST_EXTENSIONS
                .iter()
                .any(|&cand| ext.eq_ignore_ascii_case(cand))
        })
}

/// Top-level JSON document for Wrenn's `.wrenn` playlist format (version 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrennPlaylist {
    /// Format identifier (`"wrenn-playlist"`).
    pub format: String,
    /// Major format version (`1`).
    pub version: u32,
    /// Display name of the playlist.
    pub name: String,
    /// Creation timestamp in RFC 3339 UTC format (`YYYY-MM-DDTHH:MM:SSZ`).
    #[serde(default)]
    pub created: String,
    /// Last modification timestamp in RFC 3339 UTC format (`YYYY-MM-DDTHH:MM:SSZ`).
    #[serde(default)]
    pub updated: String,
    /// Ordered list of track snapshots.
    #[serde(default)]
    pub tracks: Vec<WrennTrack>,
}

/// One track entry inside a `.wrenn` playlist document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrennTrack {
    /// Absolute path at the time of export.
    #[serde(default)]
    pub path: String,
    /// Path relative to whichever configured music folder contained the track (using `/`
    /// separators for portability across operating systems).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
    /// Track title snapshot.
    #[serde(default)]
    pub title: String,
    /// Track artist snapshot.
    #[serde(default)]
    pub artist: String,
    /// Album title snapshot.
    #[serde(default)]
    pub album: String,
    /// Album artist snapshot, if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    /// Track number within the disc, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_no: Option<u32>,
    /// Track duration in milliseconds.
    #[serde(default)]
    pub duration_ms: u64,
    /// File size in bytes at the time of export, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Leading-64 KiB content fingerprint formatted as `"blake3:<lowercase hex>"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// MusicBrainz recording ID, if tagged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbid: Option<String>,
}

/// Counts of how many imported entries matched under each resolution rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchCounts {
    /// Rule 1: exact absolute path match.
    pub exact_path: usize,
    /// Rule 2: `relative_path` under a configured music folder or as a path suffix.
    pub relative_path: usize,
    /// Rule 3: MusicBrainz recording ID match.
    pub mbid: usize,
    /// Rule 4: BLAKE3 first-64 KiB content fingerprint match.
    pub fingerprint: usize,
    /// Rule 5: normalized artist + title (+ ±2 s duration, album tie-breaker) match.
    pub metadata: usize,
}

impl MatchCounts {
    /// Total number of matched entries across all rules.
    pub fn total(&self) -> usize {
        self.exact_path + self.relative_path + self.mbid + self.fingerprint + self.metadata
    }
}

/// Result returned when importing a `.wrenn` or M3U/M3U8 playlist into a [`Library`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// Newly created playlist ID in SQLite.
    pub playlist_id: PlaylistId,
    /// Imported playlist name.
    pub name: String,
    /// Number of entries resolved by each matching rule.
    pub matched_by: MatchCounts,
    /// Number of entries that could not be matched and were preserved as missing entries.
    pub missing: usize,
}

impl ImportReport {
    /// Total number of entries stored in the imported playlist (matched + missing).
    pub fn total_tracks(&self) -> usize {
        self.matched_by.total() + self.missing
    }
}

/// How file paths are written when exporting an M3U8 playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum M3uPathMode {
    /// Write absolute paths as stored in the library.
    Absolute,
    /// Write paths relative to `base_dir` (usually the directory containing the `.m3u8` file),
    /// falling back to the original path when a relative path cannot be computed.
    Relative {
        /// Base directory to compute relative paths against.
        base_dir: PathBuf,
    },
}

/// Parsed representation of an M3U/M3U8 playlist prior to library matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedM3u {
    /// Playlist name from `#PLAYLIST:` or the filename stem.
    pub name: String,
    /// Parsed entries in file order.
    pub entries: Vec<M3uEntry>,
}

/// One entry parsed from an M3U/M3U8 playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M3uEntry {
    /// Resolved path (after decoding `file://` URLs and resolving relative paths against the
    /// playlist file's parent directory, if known).
    pub path: PathBuf,
    /// Original relative path string if the entry in the M3U file was relative.
    pub relative_path: Option<String>,
    /// Title from `#EXTINF` (or empty if no `#EXTINF` line preceded this entry).
    pub title: String,
    /// Artist from `#EXTINF` (or empty if absent or unsplit).
    pub artist: String,
    /// Duration in milliseconds from `#EXTINF` (0 if missing or negative).
    pub duration_ms: u64,
}

#[derive(Deserialize)]
struct WrennEnvelope {
    format: Option<String>,
    version: Option<u32>,
}

/// Formats a Unix timestamp (seconds since 1970-01-01T00:00:00Z) as an RFC 3339 UTC string.
pub fn format_rfc3339_utc(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm: converts days since 1970-01-01 to `(year, month, day)`.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// Computes `"blake3:<hex>"` over the first [`FINGERPRINT_BYTES`] (64 KiB) of `path`.
pub fn fingerprint_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; FINGERPRINT_BYTES];
    let mut total = 0usize;
    while total < buf.len() {
        let n = file.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    let hash = blake3::hash(&buf[..total]);
    Ok(format!("blake3:{}", hash.to_hex()))
}

/// Builds a portable [`WrennPlaylist`] document from a playlist header, its entries, the current
/// library tracks, and configured music folders.
///
/// Fingerprints are computed lazily by reading up to 64 KiB of each audio file on disk; unreadable
/// or missing files simply omit `fingerprint` without failing the export.
pub fn build_wrenn_playlist(
    playlist: &Playlist,
    entries: &[PlaylistEntry],
    tracks: &[Track],
    music_folders: &[PathBuf],
) -> WrennPlaylist {
    let track_by_id: HashMap<TrackId, &Track> = tracks.iter().map(|t| (t.id, t)).collect();
    let mut wrenn_tracks = Vec::with_capacity(entries.len());

    for entry in entries {
        let linked = entry.track_id.and_then(|id| track_by_id.get(&id).copied());
        let path = linked.map_or(&entry.path, |t| &t.path);
        let relative_path = compute_relative_path(path, music_folders);
        let fingerprint = fingerprint_file(path).ok();

        let item = match linked {
            Some(tr) => WrennTrack {
                path: tr.path.to_string_lossy().into_owned(),
                relative_path,
                title: tr.tag_title.clone(),
                artist: tr.artist.clone(),
                album: tr.album.clone(),
                album_artist: Some(tr.album_artist.clone()),
                track_no: tr.track_no,
                duration_ms: tr.duration_ms,
                size: Some(tr.file_size),
                fingerprint,
                mbid: tr.mbid.clone(),
            },
            None => WrennTrack {
                path: entry.path.to_string_lossy().into_owned(),
                relative_path,
                title: entry.tag_title.clone(),
                artist: entry.artist.clone(),
                album: entry.album.clone(),
                album_artist: None,
                track_no: None,
                duration_ms: entry.duration_ms,
                size: fs::metadata(&entry.path).ok().map(|m| m.len()),
                fingerprint,
                mbid: None,
            },
        };
        wrenn_tracks.push(item);
    }

    WrennPlaylist {
        format: WRENN_PLAYLIST_FORMAT.to_owned(),
        version: WRENN_PLAYLIST_VERSION,
        name: playlist.name.clone(),
        created: format_rfc3339_utc(playlist.created_at),
        updated: format_rfc3339_utc(playlist.updated_at),
        tracks: wrenn_tracks,
    }
}

/// Serializes a [`WrennPlaylist`] to pretty-printed UTF-8 JSON with a trailing newline.
pub fn serialize_wrenn(doc: &WrennPlaylist) -> Result<String> {
    let mut json =
        serde_json::to_string_pretty(doc).map_err(|e| Error::InvalidPlaylist(e.to_string()))?;
    json.push('\n');
    Ok(json)
}

/// Parses and validates a `.wrenn` JSON document.
///
/// Unknown fields are ignored for forward compatibility. Any document declaring a `version` higher
/// than [`WRENN_PLAYLIST_VERSION`] returns [`Error::UnsupportedPlaylistVersion`].
pub fn parse_wrenn(json: &str) -> Result<WrennPlaylist> {
    let trimmed = json.strip_prefix('\u{FEFF}').unwrap_or(json);
    let envelope: WrennEnvelope = serde_json::from_str(trimmed)
        .map_err(|e| Error::InvalidPlaylist(format!("malformed JSON: {e}")))?;

    match envelope.format.as_deref() {
        Some(WRENN_PLAYLIST_FORMAT) => {}
        Some(other) => {
            return Err(Error::InvalidPlaylist(format!(
                "expected format \"{WRENN_PLAYLIST_FORMAT}\", found \"{other}\""
            )));
        }
        None => {
            return Err(Error::InvalidPlaylist(
                "missing required \"format\" field".to_owned(),
            ));
        }
    }

    let version = envelope
        .version
        .ok_or_else(|| Error::InvalidPlaylist("missing required \"version\" field".to_owned()))?;
    if version == 0 {
        return Err(Error::InvalidPlaylist(
            "playlist version must be at least 1".to_owned(),
        ));
    }
    if version > WRENN_PLAYLIST_VERSION {
        return Err(Error::UnsupportedPlaylistVersion {
            found: version,
            supported: WRENN_PLAYLIST_VERSION,
        });
    }

    let mut doc: WrennPlaylist = serde_json::from_str(trimmed)
        .map_err(|e| Error::InvalidPlaylist(format!("invalid v1 playlist payload: {e}")))?;
    for track in &mut doc.tracks {
        track.duration_ms = track.duration_ms.min(MAX_IMPORT_DURATION_MS);
    }
    Ok(doc)
}

/// Exports a playlist from `lib` to a `.wrenn` file at `dest`.
pub fn export_wrenn_to_file(
    lib: &Library,
    playlist_id: PlaylistId,
    dest: &Path,
) -> Result<WrennPlaylist> {
    let playlist = find_playlist(lib, playlist_id)?;
    let entries = lib.playlist_entries(playlist_id)?;
    let tracks = lib.all_tracks()?;
    let folders = lib.music_folders()?;
    let doc = build_wrenn_playlist(&playlist, &entries, &tracks, &folders);
    let json = serialize_wrenn(&doc)?;
    write_text_file(dest, &json)?;
    Ok(doc)
}

/// Formats `entries` as an `#EXTM3U` UTF-8 playlist string using stored entry snapshots.
pub fn export_m3u8(entries: &[PlaylistEntry], path_mode: &M3uPathMode) -> String {
    export_m3u8_with_tracks(entries, &[], path_mode)
}

/// Formats `entries` as an `#EXTM3U` UTF-8 playlist string, refreshing `#EXTINF` metadata and
/// file paths from linked `tracks` when available (falling back to entry snapshots for missing
/// entries).
pub fn export_m3u8_with_tracks(
    entries: &[PlaylistEntry],
    tracks: &[Track],
    path_mode: &M3uPathMode,
) -> String {
    let track_by_id: HashMap<TrackId, &Track> = tracks.iter().map(|t| (t.id, t)).collect();
    let mut out = String::from("#EXTM3U\n");
    for entry in entries {
        let linked = entry.track_id.and_then(|id| track_by_id.get(&id).copied());
        let duration_ms = linked.map_or(entry.duration_ms, |t| t.duration_ms);
        let artist = linked.map_or(entry.artist.as_str(), |t| t.artist.as_str());
        let title = linked.map_or(entry.tag_title.as_str(), |t| t.tag_title.as_str());
        let path = linked.map_or(entry.path.as_path(), |t| t.path.as_path());

        let secs = duration_ms.saturating_add(500) / 1_000;
        if artist.trim().is_empty() {
            out.push_str(&format!("#EXTINF:{secs},{}\n", sanitize_m3u_text(title)));
        } else {
            out.push_str(&format!(
                "#EXTINF:{secs},{} - {}\n",
                sanitize_m3u_text(artist),
                sanitize_m3u_text(title),
            ));
        }

        let written_path = match path_mode {
            M3uPathMode::Absolute => path.to_string_lossy().into_owned(),
            M3uPathMode::Relative { base_dir } => diff_paths(path, base_dir)
                .map(|rel| path_to_forward_slashes(&rel))
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        };
        out.push_str(&written_path);
        out.push('\n');
    }
    out
}

/// Exports a playlist from `lib` to an `.m3u8` file at `dest`, refreshing linked track metadata
/// from the library.
pub fn export_m3u8_to_file(
    lib: &Library,
    playlist_id: PlaylistId,
    dest: &Path,
    relative_paths: bool,
) -> Result<()> {
    let entries = lib.playlist_entries(playlist_id)?;
    let tracks = lib.all_tracks()?;
    let mode = if relative_paths {
        let base_dir = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        M3uPathMode::Relative { base_dir }
    } else {
        M3uPathMode::Absolute
    };
    let text = export_m3u8_with_tracks(&entries, &tracks, &mode);
    write_text_file(dest, &text)?;
    Ok(())
}

/// Exports a playlist to `dest`, choosing M3U8 when the extension is `.m3u` or `.m3u8` and
/// `.wrenn` otherwise.
pub fn export_playlist_file(lib: &Library, playlist_id: PlaylistId, dest: &Path) -> Result<()> {
    let is_m3u = dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
    if is_m3u {
        export_m3u8_to_file(lib, playlist_id, dest, false)
    } else {
        export_wrenn_to_file(lib, playlist_id, dest)?;
        Ok(())
    }
}

/// Parses an `.m3u` or `.m3u8` playlist text, resolving relative paths against `playlist_path`'s
/// parent directory when provided, decoding `file://` URLs, and ignoring comments.
pub fn parse_m3u(content: &str, playlist_path: Option<&Path>) -> ParsedM3u {
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let base_dir = playlist_path
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty());

    let mut playlist_name: Option<String> = None;
    let mut entries = Vec::new();
    let mut pending_extinf: Option<(u64, String, String)> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            if let Some(extinf) = strip_ascii_prefix_ignore_case(rest, "EXTINF:") {
                pending_extinf = Some(parse_extinf(extinf));
            } else if let Some(name) = strip_ascii_prefix_ignore_case(rest, "PLAYLIST:") {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    playlist_name = Some(trimmed.to_owned());
                }
            }
            continue;
        }

        let (duration_ms, artist, title) = pending_extinf.take().unwrap_or_default();
        let (path, relative_path) = resolve_m3u_path(line, base_dir);
        entries.push(M3uEntry {
            path,
            relative_path,
            title,
            artist,
            duration_ms,
        });
    }

    let name = playlist_name
        .or_else(|| {
            playlist_path
                .and_then(Path::file_stem)
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Imported playlist".to_owned());

    ParsedM3u { name, entries }
}

/// Matches a slice of [`WrennTrack`]s against `tracks` and `music_folders` using Wrenn's 5-step
/// resolution hierarchy, preserving unmatched entries as missing [`NewPlaylistEntry`] snapshots.
pub fn match_wrenn_tracks(
    entries: &[WrennTrack],
    tracks: &[Track],
    music_folders: &[PathBuf],
) -> (Vec<NewPlaylistEntry>, MatchCounts, usize) {
    let mut matcher = LibraryMatcher::new(tracks, music_folders);
    let mut resolved = Vec::with_capacity(entries.len());
    let mut counts = MatchCounts::default();
    let mut missing = 0usize;

    for entry in entries {
        match matcher.match_wrenn_track(entry) {
            Some((track_idx, rule)) => {
                match rule {
                    MatchRule::ExactPath => counts.exact_path += 1,
                    MatchRule::RelativePath => counts.relative_path += 1,
                    MatchRule::Mbid => counts.mbid += 1,
                    MatchRule::Fingerprint => counts.fingerprint += 1,
                    MatchRule::Metadata => counts.metadata += 1,
                }
                resolved.push(NewPlaylistEntry::from_track(&tracks[track_idx]));
            }
            None => {
                missing += 1;
                let path = PathBuf::from(&entry.path);
                let title = if entry.title.trim().is_empty() {
                    file_title(&path)
                } else {
                    entry.title.clone()
                };
                let artist = if entry.artist.trim().is_empty() {
                    UNKNOWN_ARTIST.to_owned()
                } else {
                    entry.artist.clone()
                };
                resolved.push(NewPlaylistEntry {
                    track_id: None,
                    path,
                    title,
                    artist,
                    album: entry.album.clone(),
                    duration_ms: entry.duration_ms.min(MAX_IMPORT_DURATION_MS),
                });
            }
        }
    }

    (resolved, counts, missing)
}

/// Imports a `.wrenn` JSON string into `lib`, creating a new playlist and matching its tracks.
pub fn import_wrenn_str(lib: &mut Library, json: &str) -> Result<ImportReport> {
    let doc = parse_wrenn(json)?;
    let name = if doc.name.trim().is_empty() {
        "Imported playlist".to_owned()
    } else {
        doc.name.trim().to_owned()
    };

    let tracks = lib.all_tracks()?;
    let folders = lib.music_folders()?;
    let (entries, matched_by, missing) = match_wrenn_tracks(&doc.tracks, &tracks, &folders);

    let playlist = lib.create_playlist(&name)?;
    lib.set_playlist_entries(playlist.id, &entries)?;

    Ok(ImportReport {
        playlist_id: playlist.id,
        name: playlist.name,
        matched_by,
        missing,
    })
}

/// Reads and imports a `.wrenn` playlist file from `path` into `lib`.
pub fn import_wrenn_file(lib: &mut Library, path: &Path) -> Result<ImportReport> {
    let json = fs::read_to_string(path)?;
    import_wrenn_str(lib, &json)
}

/// Imports an M3U/M3U8 string into `lib`, resolving relative paths against `playlist_path`'s
/// directory when provided.
pub fn import_m3u_str(
    lib: &mut Library,
    content: &str,
    playlist_path: Option<&Path>,
) -> Result<ImportReport> {
    let parsed = parse_m3u(content, playlist_path);
    let tracks = lib.all_tracks()?;
    let folders = lib.music_folders()?;
    let mut matcher = LibraryMatcher::new(&tracks, &folders);

    let mut entries = Vec::with_capacity(parsed.entries.len());
    let mut counts = MatchCounts::default();
    let mut missing = 0usize;

    for item in &parsed.entries {
        match matcher.match_m3u_entry(item) {
            Some((track_idx, rule)) => {
                match rule {
                    MatchRule::ExactPath => counts.exact_path += 1,
                    MatchRule::RelativePath => counts.relative_path += 1,
                    MatchRule::Mbid => counts.mbid += 1,
                    MatchRule::Fingerprint => counts.fingerprint += 1,
                    MatchRule::Metadata => counts.metadata += 1,
                }
                entries.push(NewPlaylistEntry::from_track(&tracks[track_idx]));
            }
            None => {
                missing += 1;
                let title = if item.title.trim().is_empty() {
                    file_title(&item.path)
                } else {
                    item.title.clone()
                };
                let artist = if item.artist.trim().is_empty() {
                    UNKNOWN_ARTIST.to_owned()
                } else {
                    item.artist.clone()
                };
                entries.push(NewPlaylistEntry {
                    track_id: None,
                    path: item.path.clone(),
                    title,
                    artist,
                    album: String::new(),
                    duration_ms: item.duration_ms.min(MAX_IMPORT_DURATION_MS),
                });
            }
        }
    }

    let playlist = lib.create_playlist(&parsed.name)?;
    lib.set_playlist_entries(playlist.id, &entries)?;

    Ok(ImportReport {
        playlist_id: playlist.id,
        name: playlist.name,
        matched_by: counts,
        missing,
    })
}

/// Reads and imports an `.m3u` or `.m3u8` file from `path` into `lib`.
pub fn import_m3u_file(lib: &mut Library, path: &Path) -> Result<ImportReport> {
    let content = fs::read_to_string(path)?;
    import_m3u_str(lib, &content, Some(path))
}

/// Imports a `.wrenn`, `.m3u`, or `.m3u8` playlist file into `lib`, dispatching by extension.
pub fn import_playlist_file(lib: &mut Library, path: &Path) -> Result<ImportReport> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("wrenn") => import_wrenn_file(lib, path),
        Some("m3u" | "m3u8") => import_m3u_file(lib, path),
        _ => Err(Error::InvalidPlaylist(format!(
            "unsupported playlist file extension: {}",
            path.display()
        ))),
    }
}

// ---- Matching Engine -----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MatchRule {
    ExactPath,
    RelativePath,
    Mbid,
    Fingerprint,
    Metadata,
}

pub(crate) struct LibraryMatcher<'a> {
    tracks: &'a [Track],
    music_folders: &'a [PathBuf],
    by_path: HashMap<&'a Path, usize>,
    by_mbid: HashMap<String, usize>,
    by_size: HashMap<u64, Vec<usize>>,
    folded_meta: Vec<(String, String, String)>,
    fingerprint_cache: HashMap<usize, Option<String>>,
}

impl<'a> LibraryMatcher<'a> {
    pub(crate) fn new(tracks: &'a [Track], music_folders: &'a [PathBuf]) -> Self {
        let mut by_path = HashMap::with_capacity(tracks.len());
        let mut by_mbid = HashMap::new();
        let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut folded_meta = Vec::with_capacity(tracks.len());

        for (i, tr) in tracks.iter().enumerate() {
            by_path.insert(tr.path.as_path(), i);
            if let Some(mbid) = tr.mbid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                by_mbid.entry(mbid.to_ascii_lowercase()).or_insert(i);
            }
            by_size.entry(tr.file_size).or_default().push(i);
            folded_meta.push((
                fold_for_search(&tr.artist),
                fold_for_search(&tr.tag_title),
                fold_for_search(&tr.album),
            ));
        }

        Self {
            tracks,
            music_folders,
            by_path,
            by_mbid,
            by_size,
            folded_meta,
            fingerprint_cache: HashMap::new(),
        }
    }

    pub(crate) fn match_wrenn_track(&mut self, entry: &WrennTrack) -> Option<(usize, MatchRule)> {
        // Rule 1: exact absolute path.
        if !entry.path.is_empty() {
            let p = Path::new(&entry.path);
            if let Some(&idx) = self.by_path.get(p) {
                return Some((idx, MatchRule::ExactPath));
            }
        }

        // Rule 2: relative_path directly under any configured music folder.
        if let Some(rel_raw) = entry.relative_path.as_deref()
            && let Some(idx) = self.match_relative_path_under_folders(rel_raw)
        {
            return Some((idx, MatchRule::RelativePath));
        }

        // Rule 3: MusicBrainz recording ID.
        if let Some(mbid) = entry
            .mbid
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(&idx) = self.by_mbid.get(&mbid.to_ascii_lowercase())
        {
            return Some((idx, MatchRule::Mbid));
        }

        // Rule 4: fingerprint (compare same-size library tracks first so it is cheap).
        if let Some(fp) = entry
            .fingerprint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(idx) = self.match_fingerprint(fp, entry.size, entry.duration_ms)
        {
            return Some((idx, MatchRule::Fingerprint));
        }

        // Rule 5a: conservative component-aligned path suffix (>= 2 components, no metadata
        // contradiction). Runs after MBID and fingerprint so common names never preempt them.
        if let Some(rel_raw) = entry.relative_path.as_deref()
            && let Some(idx) = self.match_relative_path_suffix(
                rel_raw,
                &entry.artist,
                &entry.title,
                entry.duration_ms,
            )
        {
            return Some((idx, MatchRule::RelativePath));
        }

        // Rule 5b: normalized artist + title, duration within ±2 s, album tie-breaker.
        if let Some(idx) =
            self.match_metadata(&entry.artist, &entry.title, &entry.album, entry.duration_ms)
        {
            return Some((idx, MatchRule::Metadata));
        }

        None
    }

    fn match_m3u_entry(&mut self, entry: &M3uEntry) -> Option<(usize, MatchRule)> {
        // Rule 1: exact resolved path.
        if let Some(&idx) = self.by_path.get(entry.path.as_path()) {
            return Some((idx, MatchRule::ExactPath));
        }

        // Rule 2: relative path directly under configured folders.
        if let Some(rel_raw) = entry.relative_path.as_deref()
            && let Some(idx) = self.match_relative_path_under_folders(rel_raw)
        {
            return Some((idx, MatchRule::RelativePath));
        }

        // Rule 5a: conservative path suffix (>= 2 components, no metadata contradiction).
        if let Some(rel_raw) = entry.relative_path.as_deref()
            && let Some(idx) = self.match_relative_path_suffix(
                rel_raw,
                &entry.artist,
                &entry.title,
                entry.duration_ms,
            )
        {
            return Some((idx, MatchRule::RelativePath));
        }

        // Rule 5b: EXTINF artist + title (+ duration within ±2 s if known).
        if let Some(idx) = self.match_metadata(&entry.artist, &entry.title, "", entry.duration_ms) {
            return Some((idx, MatchRule::Metadata));
        }

        None
    }

    fn match_relative_path_under_folders(&self, rel_raw: &str) -> Option<usize> {
        let rel = normalize_relative_path(rel_raw)?;
        for folder in self.music_folders {
            let candidate = folder.join(&rel);
            if let Some(&idx) = self.by_path.get(candidate.as_path()) {
                return Some(idx);
            }
        }
        None
    }

    fn match_relative_path_suffix(
        &self,
        rel_raw: &str,
        artist: &str,
        title: &str,
        duration_ms: u64,
    ) -> Option<usize> {
        let rel = normalize_relative_path(rel_raw)?;
        // Reject single-component names like `01.flac` to avoid linking unrelated tracks.
        if rel.components().count() < 2 {
            return None;
        }

        let f_artist = fold_for_search(artist.trim());
        let f_title = fold_for_search(title.trim());
        let f_unknown = fold_for_search(UNKNOWN_ARTIST);

        let mut suffix_hits: Vec<usize> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, tr)| {
                if !tr.path.ends_with(&rel) {
                    return false;
                }
                // Reject candidates that contradict entry metadata when present.
                if !f_title.is_empty() && self.folded_meta[*i].1 != f_title {
                    return false;
                }
                if !f_artist.is_empty()
                    && f_artist != f_unknown
                    && !self.folded_meta[*i].0.is_empty()
                    && self.folded_meta[*i].0 != f_unknown
                    && self.folded_meta[*i].0 != f_artist
                {
                    return false;
                }
                if duration_ms > 0
                    && tr.duration_ms > 0
                    && tr.duration_ms.abs_diff(duration_ms) > METADATA_DURATION_TOLERANCE_MS
                {
                    return false;
                }
                true
            })
            .map(|(i, _)| i)
            .collect();

        if suffix_hits.is_empty() {
            return None;
        }
        if suffix_hits.len() == 1 {
            return Some(suffix_hits[0]);
        }

        // Prefer a track matching metadata or closest duration when multiple suffixes survive.
        suffix_hits.sort_by_key(|&i| {
            let meta_score = usize::from(
                !f_artist.is_empty()
                    && !f_title.is_empty()
                    && self.folded_meta[i].0 == f_artist
                    && self.folded_meta[i].1 == f_title,
            );
            let dur_diff = if duration_ms > 0 {
                self.tracks[i].duration_ms.abs_diff(duration_ms)
            } else {
                0
            };
            (std::cmp::Reverse(meta_score), dur_diff, self.tracks[i].id.0)
        });
        Some(suffix_hits[0])
    }

    fn match_fingerprint(
        &mut self,
        target_fp: &str,
        expected_size: Option<u64>,
        duration_ms: u64,
    ) -> Option<usize> {
        let needle = target_fp.to_ascii_lowercase();

        // First: compare against library tracks with the exact same file size (cheap).
        if let Some(size) = expected_size
            && let Some(same_size) = self.by_size.get(&size).cloned()
        {
            for idx in same_size {
                if self.track_fingerprint(idx).as_deref() == Some(needle.as_str()) {
                    return Some(idx);
                }
            }
        }

        // Secondary: if size was omitted, or no same-size track matched, try tracks with matching
        // duration (±2 s) when duration is known; otherwise (only when size was omitted) scan all.
        if duration_ms > 0 {
            let mut dur_candidates = Vec::new();
            for (i, tr) in self.tracks.iter().enumerate() {
                if expected_size == Some(tr.file_size) {
                    continue;
                }
                if tr.duration_ms.abs_diff(duration_ms) <= METADATA_DURATION_TOLERANCE_MS {
                    dur_candidates.push(i);
                }
            }
            for idx in dur_candidates {
                if self.track_fingerprint(idx).as_deref() == Some(needle.as_str()) {
                    return Some(idx);
                }
            }
        } else if expected_size.is_none() {
            for idx in 0..self.tracks.len() {
                if self.track_fingerprint(idx).as_deref() == Some(needle.as_str()) {
                    return Some(idx);
                }
            }
        }

        None
    }

    fn track_fingerprint(&mut self, idx: usize) -> Option<String> {
        if let Some(cached) = self.fingerprint_cache.get(&idx) {
            return cached.clone();
        }
        let fp = fingerprint_file(&self.tracks[idx].path)
            .ok()
            .map(|s| s.to_ascii_lowercase());
        self.fingerprint_cache.insert(idx, fp.clone());
        fp
    }

    fn match_metadata(
        &self,
        artist: &str,
        title: &str,
        album: &str,
        duration_ms: u64,
    ) -> Option<usize> {
        let f_artist = fold_for_search(artist.trim());
        let f_title = fold_for_search(title.trim());
        if f_artist.is_empty() || f_title.is_empty() {
            return None;
        }
        let f_album = fold_for_search(album.trim());

        let mut best: Option<(usize, bool, u64)> = None;
        for (idx, (t_artist, t_title, t_album)) in self.folded_meta.iter().enumerate() {
            if t_artist != &f_artist || t_title != &f_title {
                continue;
            }
            let dur_diff = self.tracks[idx].duration_ms.abs_diff(duration_ms);
            if duration_ms > 0 && dur_diff > METADATA_DURATION_TOLERANCE_MS {
                continue;
            }
            let album_match = !f_album.is_empty() && t_album == &f_album;
            let better = match best {
                None => true,
                Some((_, best_album, best_diff)) => {
                    (album_match && !best_album)
                        || (album_match == best_album && dur_diff < best_diff)
                }
            };
            if better {
                best = Some((idx, album_match, dur_diff));
            }
        }

        best.map(|(idx, _, _)| idx)
    }
}

// ---- Path & M3U Helpers --------------------------------------------------------------------

fn find_playlist(lib: &Library, id: PlaylistId) -> Result<Playlist> {
    lib.playlists()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(Error::PlaylistNotFound(id))
}

fn write_text_file(dest: &Path, content: &str) -> Result<()> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(dest, content.as_bytes())?;
    Ok(())
}

pub(crate) fn compute_relative_path(path: &Path, music_folders: &[PathBuf]) -> Option<String> {
    // Prefer the deepest matching music folder if folders are nested.
    let mut best: Option<&Path> = None;
    for folder in music_folders {
        if let Ok(rel) = path.strip_prefix(folder)
            && !rel.as_os_str().is_empty()
            && best.is_none_or(|prev| prev.components().count() > rel.components().count())
        {
            best = Some(rel);
        }
    }
    best.map(path_to_forward_slashes)
}

fn path_to_forward_slashes(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(os) => parts.push(os.to_string_lossy().into_owned()),
            Component::ParentDir => parts.push("..".to_owned()),
            Component::CurDir => {}
            Component::RootDir => parts.push(String::new()),
            Component::Prefix(p) => parts.push(p.as_os_str().to_string_lossy().into_owned()),
        }
    }
    parts.join("/")
}

/// Normalizes a relative path string from a `.wrenn` or M3U entry into a safe component `PathBuf`
/// without leading slashes or `..` segments, preserving spaces in directory and file names.
fn normalize_relative_path(raw: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for seg in raw.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Computes a relative path from `base` to `target` without touching the filesystem.
fn diff_paths(target: &Path, base: &Path) -> Option<PathBuf> {
    if target.is_absolute() != base.is_absolute() {
        return None;
    }
    let target_clean = clean_path(target);
    let base_clean = clean_path(base);
    let t_comps: Vec<Component<'_>> = target_clean.components().collect();
    let b_comps: Vec<Component<'_>> = base_clean.components().collect();

    let mut common = 0usize;
    while common < t_comps.len() && common < b_comps.len() && t_comps[common] == b_comps[common] {
        common += 1;
    }

    if common == 0 && target.is_absolute() {
        return None;
    }

    let mut rel = PathBuf::new();
    for _ in common..b_comps.len() {
        rel.push("..");
    }
    for comp in &t_comps[common..] {
        rel.push(comp.as_os_str());
    }
    if rel.as_os_str().is_empty() {
        rel.push(".");
    }
    Some(rel)
}

/// Lexically resolves `.` and `..` components without requiring the path to exist on disk.
fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut normal_depth = 0usize;
    let is_abs = path.is_absolute();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if normal_depth > 0 {
                    out.pop();
                    normal_depth -= 1;
                } else if !is_abs {
                    out.push("..");
                }
            }
            Component::RootDir => out.push(comp.as_os_str()),
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::Normal(os) => {
                out.push(os);
                normal_depth += 1;
            }
        }
    }
    out
}

fn sanitize_m3u_text(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

fn parse_extinf(rest: &str) -> (u64, String, String) {
    let (dur_part, display_part) = match rest.split_once(',') {
        Some((d, t)) => (d.trim(), t.trim()),
        None => (rest.trim(), ""),
    };
    let dur_token = dur_part.split_whitespace().next().unwrap_or("");
    let duration_ms = match dur_token.parse::<f64>() {
        Ok(secs) if secs.is_finite() && secs > 0.0 => {
            let ms = (secs * 1_000.0).round();
            if ms >= MAX_IMPORT_DURATION_MS as f64 {
                MAX_IMPORT_DURATION_MS
            } else {
                ms as u64
            }
        }
        _ => 0,
    };

    let (artist, title) = if let Some((a, t)) = display_part.split_once(" - ") {
        (a.trim().to_owned(), t.trim().to_owned())
    } else {
        (String::new(), display_part.to_owned())
    };
    (duration_ms, artist, title)
}

fn resolve_m3u_path(raw: &str, base_dir: Option<&Path>) -> (PathBuf, Option<String>) {
    if let Some(url_rest) = strip_ascii_prefix_ignore_case(raw, "file://") {
        let path_part =
            if let Some(after_localhost) = strip_ascii_prefix_ignore_case(url_rest, "localhost/") {
                format!("/{after_localhost}")
            } else {
                url_rest.to_owned()
            };
        let decoded = percent_decode(&path_part);
        return (clean_path(Path::new(&decoded)), None);
    }

    // Normalize backslashes for relative paths written on Windows.
    let candidate = if !raw.starts_with('/') && raw.contains('\\') && !looks_like_windows_drive(raw)
    {
        raw.replace('\\', "/")
    } else {
        raw.to_owned()
    };

    let p = Path::new(&candidate);
    if p.is_absolute() || looks_like_windows_drive(&candidate) {
        (clean_path(p), None)
    } else {
        let resolved = match base_dir {
            Some(dir) => clean_path(&dir.join(p)),
            None => clean_path(p),
        };
        (resolved, Some(candidate))
    }
}

fn looks_like_windows_drive(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NewTrack;

    fn sample_new_track(
        path: &str,
        title: &str,
        artist: &str,
        album: &str,
        duration_ms: u64,
        mbid: Option<&str>,
    ) -> NewTrack {
        NewTrack {
            path: PathBuf::from(path),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            album_artist: artist.to_owned(),
            track_no: Some(3),
            disc_no: Some(1),
            year: Some(2024),
            genre: Some("Indie".to_owned()),
            duration_ms,
            file_size: 123_456,
            mtime: 1_700_000_000_000_000_000,
            cover: None,
            mbid: mbid.map(str::to_owned),
        }
    }

    #[test]
    fn formats_rfc3339_utc_timestamps() {
        assert_eq!(format_rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        // 2024-02-29T12:34:56Z (leap day)
        assert_eq!(format_rfc3339_utc(1_709_210_096), "2024-02-29T12:34:56Z");
    }

    #[test]
    fn rejects_future_version_even_with_unknown_fields() {
        let future = r#"{
            "format": "wrenn-playlist",
            "version": 2,
            "name": "Future",
            "brand_new_field": 42,
            "tracks": [{"completely_different": true}]
        }"#;
        let err = parse_wrenn(future).unwrap_err();
        assert!(matches!(
            err,
            Error::UnsupportedPlaylistVersion {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn ignores_unknown_fields_in_v1() {
        let json = r#"{
            "format": "wrenn-playlist",
            "version": 1,
            "name": "Late night",
            "created": "2026-12-13T01:00:00Z",
            "updated": "2026-12-13T01:00:00Z",
            "future_top_field": "ignored",
            "tracks": [
                {
                    "path": "/music/a.flac",
                    "title": "Song",
                    "artist": "Band",
                    "album": "LP",
                    "duration_ms": 200000,
                    "extra_track_field": [1, 2, 3]
                }
            ]
        }"#;
        let parsed = parse_wrenn(json).unwrap();
        assert_eq!(parsed.name, "Late night");
        assert_eq!(parsed.tracks.len(), 1);
        assert_eq!(parsed.tracks[0].title, "Song");
    }

    #[test]
    fn matches_by_mbid_and_metadata_with_diacritics_and_album_tiebreak() {
        let mut lib = Library::open_in_memory().unwrap();
        let t_mbid = sample_new_track(
            "/new/location/xyz.flac",
            "Completely Retagged Title",
            "Other Artist",
            "Other Album",
            190_000,
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
        );
        let t_album_a = sample_new_track(
            "/lib/bjork/debut/cafe.flac",
            "Café",
            "Björk",
            "Debut",
            210_000,
            None,
        );
        let t_album_b = sample_new_track(
            "/lib/bjork/live/cafe.flac",
            "Café",
            "Björk",
            "Live Tape",
            210_000,
            None,
        );
        let ids = lib.upsert_tracks(&[t_mbid, t_album_a, t_album_b]).unwrap();

        let json = r#"{
            "format": "wrenn-playlist",
            "version": 1,
            "name": "Mixed Matches",
            "created": "2026-12-13T01:00:00Z",
            "updated": "2026-12-13T01:00:00Z",
            "tracks": [
                {
                    "path": "/old/missing.flac",
                    "title": "Old Title",
                    "artist": "Old Artist",
                    "album": "Old Album",
                    "duration_ms": 190000,
                    "mbid": "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"
                },
                {
                    "path": "/other/cafe.mp3",
                    "title": "cafe",
                    "artist": "BJORK",
                    "album": "Live Tape",
                    "duration_ms": 211500
                },
                {
                    "path": "/gone/never.flac",
                    "title": "Ghost Track",
                    "artist": "Nobody",
                    "album": "Nowhere",
                    "duration_ms": 123000
                }
            ]
        }"#;

        let report = import_wrenn_str(&mut lib, json).unwrap();
        assert_eq!(report.matched_by.mbid, 1);
        assert_eq!(report.matched_by.metadata, 1);
        assert_eq!(report.missing, 1);

        let entries = lib.playlist_entries(report.playlist_id).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].track_id, Some(ids[0]));
        // Tie-broken to "Live Tape" (ids[2]) rather than "Debut" (ids[1]).
        assert_eq!(entries[1].track_id, Some(ids[2]));
        assert!(entries[2].is_missing());
        assert_eq!(entries[2].tag_title, "Ghost Track");
    }

    #[test]
    fn parses_m3u8_with_relative_paths_file_urls_crlf_and_comments() {
        let m3u = "\u{FEFF}#EXTM3U\r\n\
                   #PLAYLIST:Road Trip\r\n\
                   # a comment line\r\n\
                   #EXTINF:245,The Lanterns - Paper Boats\r\n\
                   ../music/The Lanterns/01 - Paper Boats.flac\r\n\
                   #EXTINF:180,Björk - Café\r\n\
                   file:///mnt/audio/Bj%C3%B6rk/Caf%C3%A9.mp3\r\n\
                   #EXTINF:-1,Just Title\r\n\
                   sub/missing.ogg\r\n";

        let parsed = parse_m3u(m3u, Some(Path::new("/home/user/playlists/road.m3u8")));
        assert_eq!(parsed.name, "Road Trip");
        assert_eq!(parsed.entries.len(), 3);

        assert_eq!(
            parsed.entries[0].path,
            PathBuf::from("/home/user/music/The Lanterns/01 - Paper Boats.flac")
        );
        assert_eq!(parsed.entries[0].artist, "The Lanterns");
        assert_eq!(parsed.entries[0].title, "Paper Boats");
        assert_eq!(parsed.entries[0].duration_ms, 245_000);

        assert_eq!(
            parsed.entries[1].path,
            PathBuf::from("/mnt/audio/Björk/Café.mp3")
        );
        assert_eq!(parsed.entries[1].artist, "Björk");
        assert_eq!(parsed.entries[1].title, "Café");
        assert_eq!(parsed.entries[1].duration_ms, 180_000);

        assert_eq!(
            parsed.entries[2].path,
            PathBuf::from("/home/user/playlists/sub/missing.ogg")
        );
        assert_eq!(parsed.entries[2].artist, "");
        assert_eq!(parsed.entries[2].title, "Just Title");
        assert_eq!(parsed.entries[2].duration_ms, 0);
    }

    #[test]
    fn exports_m3u8_absolute_and_relative() {
        let entries = vec![PlaylistEntry {
            position: 0,
            track_id: Some(TrackId(1)),
            path: PathBuf::from("/home/user/Music/Harbor/01 - Paper Boats.flac"),
            title: "Paper Boats".to_owned(),
            tag_title: "Paper Boats".to_owned(),
            artist: "The Lanterns".to_owned(),
            album: "Harbor".to_owned(),
            duration_ms: 227_400,
        }];

        let abs = export_m3u8(&entries, &M3uPathMode::Absolute);
        assert_eq!(
            abs,
            "#EXTM3U\n#EXTINF:227,The Lanterns - Paper Boats\n/home/user/Music/Harbor/01 - Paper Boats.flac\n"
        );

        let rel = export_m3u8(
            &entries,
            &M3uPathMode::Relative {
                base_dir: PathBuf::from("/home/user/Playlists"),
            },
        );
        assert_eq!(
            rel,
            "#EXTM3U\n#EXTINF:227,The Lanterns - Paper Boats\n../Music/Harbor/01 - Paper Boats.flac\n"
        );
    }

    #[test]
    fn suffix_matching_rejects_single_component_and_contradicting_metadata() {
        let mut lib = Library::open_in_memory().unwrap();
        let unrelated_single = sample_new_track(
            "/music/OtherArtist/OtherAlbum/01.flac",
            "Totally Different",
            "Other Artist",
            "Other Album",
            300_000,
            None,
        );
        let unrelated_disc = sample_new_track(
            "/music/BandB/BoxSet/Disc 1/01.flac",
            "Wrong Song",
            "Band B",
            "BoxSet",
            300_000,
            None,
        );
        let valid_suffix = sample_new_track(
            "/new-root/Archive/MyAlbum/01.flac",
            "Paper Boats",
            "The Lanterns",
            "MyAlbum",
            200_000,
            None,
        );
        let ids = lib
            .upsert_tracks(&[unrelated_single, unrelated_disc, valid_suffix])
            .unwrap();

        let json = r#"{
            "format": "wrenn-playlist",
            "version": 1,
            "name": "Suffix safety",
            "tracks": [
                {
                    "path": "/old/01.flac",
                    "relative_path": "01.flac",
                    "title": "Opening",
                    "artist": "Some Band",
                    "album": "Some Album",
                    "duration_ms": 180000
                },
                {
                    "path": "/old/Disc 1/01.flac",
                    "relative_path": "Disc 1/01.flac",
                    "title": "Right Song",
                    "artist": "Band A",
                    "album": "Another Box",
                    "duration_ms": 180000
                },
                {
                    "path": "/old/Disc 1/01.flac",
                    "relative_path": "Disc 1/01.flac",
                    "title": "Wrong Song",
                    "artist": "Band B",
                    "album": "BoxSet",
                    "duration_ms": 120000
                },
                {
                    "path": "/old/MyAlbum/01.flac",
                    "relative_path": "MyAlbum/01.flac",
                    "title": "Paper Boats",
                    "artist": "The Lanterns",
                    "album": "MyAlbum",
                    "duration_ms": 200500
                }
            ]
        }"#;

        let report = import_wrenn_str(&mut lib, json).unwrap();
        assert_eq!(report.matched_by.relative_path, 1);
        assert_eq!(report.missing, 3);
        let entries = lib.playlist_entries(report.playlist_id).unwrap();
        assert!(
            entries[0].is_missing(),
            "single component suffix must not match"
        );
        assert!(
            entries[1].is_missing(),
            "title contradiction must reject suffix"
        );
        assert!(
            entries[2].is_missing(),
            "duration contradiction must reject suffix"
        );
        assert_eq!(entries[3].track_id, Some(ids[2]));
    }

    #[test]
    fn mbid_and_fingerprint_preempt_loose_suffix_matching() {
        let tmp = tempfile::tempdir().unwrap();
        let file_a = tmp.path().join("other/Disc 1/01.flac");
        let file_b = tmp.path().join("real/moved-name.flac");
        fs::create_dir_all(file_a.parent().unwrap()).unwrap();
        fs::create_dir_all(file_b.parent().unwrap()).unwrap();
        fs::write(&file_a, b"different-audio-bytes").unwrap();
        fs::write(&file_b, b"real-audio-bytes-unique-payload").unwrap();
        let fp_b = fingerprint_file(&file_b).unwrap();
        let size_b = fs::metadata(&file_b).unwrap().len();

        let mut lib = Library::open_in_memory().unwrap();
        let decoy = sample_new_track(
            file_a.to_str().unwrap(),
            "Shared Title",
            "Shared Artist",
            "Shared Album",
            200_000,
            None,
        );
        let mut real_mbid = sample_new_track(
            "/moved/by-mbid.flac",
            "Retagged Title",
            "Other Artist",
            "Other Album",
            200_000,
            Some("11111111-2222-3333-4444-555555555555"),
        );
        real_mbid.file_size = 999;
        let mut real_fp = sample_new_track(
            file_b.to_str().unwrap(),
            "Retagged FP",
            "Other Artist",
            "Other Album",
            200_000,
            None,
        );
        real_fp.file_size = size_b;
        let ids = lib.upsert_tracks(&[decoy, real_mbid, real_fp]).unwrap();

        let json = format!(
            r#"{{
                "format": "wrenn-playlist",
                "version": 1,
                "name": "Priority",
                "tracks": [
                    {{
                        "path": "/gone/Disc 1/01.flac",
                        "relative_path": "Disc 1/01.flac",
                        "title": "Shared Title",
                        "artist": "Shared Artist",
                        "album": "Shared Album",
                        "duration_ms": 200000,
                        "mbid": "11111111-2222-3333-4444-555555555555"
                    }},
                    {{
                        "path": "/gone/Disc 1/01.flac",
                        "relative_path": "Disc 1/01.flac",
                        "title": "Shared Title",
                        "artist": "Shared Artist",
                        "album": "Shared Album",
                        "duration_ms": 200000,
                        "size": {size_b},
                        "fingerprint": "{fp_b}"
                    }}
                ]
            }}"#
        );

        let report = import_wrenn_str(&mut lib, &json).unwrap();
        assert_eq!(report.matched_by.mbid, 1);
        assert_eq!(report.matched_by.fingerprint, 1);
        assert_eq!(report.matched_by.relative_path, 0);
        let entries = lib.playlist_entries(report.playlist_id).unwrap();
        assert_eq!(entries[0].track_id, Some(ids[1]));
        assert_eq!(entries[1].track_id, Some(ids[2]));
    }

    #[test]
    fn normalize_relative_path_preserves_spaces_in_segments() {
        assert_eq!(
            normalize_relative_path("Album /01.flac"),
            Some(PathBuf::from("Album /01.flac"))
        );
        assert_eq!(
            normalize_relative_path(" Artist / Album / 01.flac"),
            Some(PathBuf::from(" Artist / Album / 01.flac"))
        );
        assert_eq!(normalize_relative_path("../escape/01.flac"), None);

        let mut lib = Library::open_in_memory().unwrap();
        let root = PathBuf::from("/music");
        lib.add_folder(&root).unwrap();
        let tr = sample_new_track(
            "/music/Album /01.flac",
            "Spaced",
            "Artist",
            "Album ",
            150_000,
            None,
        );
        let ids = lib.upsert_tracks(&[tr]).unwrap();

        let json = r#"{
            "format": "wrenn-playlist",
            "version": 1,
            "name": "Spaces",
            "tracks": [
                {
                    "path": "/old/Album /01.flac",
                    "relative_path": "Album /01.flac",
                    "title": "Spaced",
                    "artist": "Artist",
                    "album": "Album ",
                    "duration_ms": 150000
                }
            ]
        }"#;
        let report = import_wrenn_str(&mut lib, json).unwrap();
        assert_eq!(report.matched_by.relative_path, 1);
        assert_eq!(
            lib.playlist_entries(report.playlist_id).unwrap()[0].track_id,
            Some(ids[0])
        );
    }

    #[test]
    fn clamps_absurd_durations_on_wrenn_and_m3u_import() {
        let wrenn_json = r#"{
            "format": "wrenn-playlist",
            "version": 1,
            "name": "Huge",
            "tracks": [
                {
                    "path": "/gone/a.flac",
                    "title": "A",
                    "artist": "Art",
                    "album": "Alb",
                    "duration_ms": 18446744073709551615
                }
            ]
        }"#;
        let parsed_wrenn = parse_wrenn(wrenn_json).unwrap();
        assert_eq!(parsed_wrenn.tracks[0].duration_ms, MAX_IMPORT_DURATION_MS);

        let m3u = "#EXTM3U\n#EXTINF:1e30,Art - A\n/gone/a.flac\n";
        let parsed_m3u = parse_m3u(m3u, None);
        assert_eq!(parsed_m3u.entries[0].duration_ms, MAX_IMPORT_DURATION_MS);
    }

    #[test]
    fn export_m3u8_to_file_refreshes_linked_track_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let mut lib = Library::open_in_memory().unwrap();
        let initial = sample_new_track(
            "/music/01.flac",
            "Old Title",
            "Old Artist",
            "Old Album",
            120_000,
            None,
        );
        let ids = lib.upsert_tracks(&[initial]).unwrap();
        let track = lib.track(ids[0]).unwrap().unwrap();

        let pl = lib.create_playlist("Fresh").unwrap();
        lib.set_playlist_entries(
            pl.id,
            &[
                NewPlaylistEntry::from_track(&track),
                NewPlaylistEntry {
                    track_id: None,
                    path: PathBuf::from("/gone/ghost.flac"),
                    title: "Ghost".to_owned(),
                    artist: "Phantom".to_owned(),
                    album: "Lost".to_owned(),
                    duration_ms: 95_000,
                },
            ],
        )
        .unwrap();

        // Retag the track in the library; playlist_entries still has the old snapshot.
        let updated = sample_new_track(
            "/music/01.flac",
            "New Title",
            "New Artist",
            "New Album",
            245_000,
            None,
        );
        lib.upsert_tracks(&[updated]).unwrap();

        let dest = tmp.path().join("fresh.m3u8");
        export_m3u8_to_file(&lib, pl.id, &dest, false).unwrap();
        let text = fs::read_to_string(&dest).unwrap();
        assert_eq!(
            text,
            "#EXTM3U\n#EXTINF:245,New Artist - New Title\n/music/01.flac\n#EXTINF:95,Phantom - Ghost\n/gone/ghost.flac\n"
        );
    }
}
