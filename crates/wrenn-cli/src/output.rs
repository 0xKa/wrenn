//! Human-readable aligned table formatting and JSON serialization for CLI output.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use wrenn_core::{
    Album, AlbumId, Artist, ImportReport, Playlist, PlaylistEntry, ScanReport, Track,
    format_duration,
};

use crate::control::{PlaybackStateJson, QueueJson, StatusJson};

/// Result of `wrenn cover set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverSetJson {
    pub track_id: i64,
    pub path: String,
    /// Size of the embedded image in pixels.
    pub width: u32,
    pub height: u32,
    /// `"jpeg"` or `"png"`.
    pub format: String,
}

/// Result of `wrenn cover remove` and `wrenn cover restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverChangedJson {
    pub track_id: i64,
    pub path: String,
    /// Whether the song still shows a cover, such as an image in its folder.
    pub has_cover: bool,
}

/// Column alignment in human-readable tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

/// Writes an aligned table with 2-space column gaps and no trailing whitespace.
pub fn write_table(
    out: &mut dyn Write,
    headers: &[(&str, Align)],
    rows: &[Vec<String>],
) -> std::io::Result<()> {
    let cols = headers.len();
    let mut widths: Vec<usize> = headers.iter().map(|(h, _)| h.chars().count()).collect();
    for row in rows {
        for (c, cell) in row.iter().enumerate().take(cols) {
            widths[c] = widths[c].max(cell.chars().count());
        }
    }

    write_table_row(out, headers.iter().map(|(h, _)| *h), &widths, headers)?;
    for row in rows {
        write_table_row(out, row.iter().map(String::as_str), &widths, headers)?;
    }
    Ok(())
}

fn write_table_row<'a>(
    out: &mut dyn Write,
    cells: impl Iterator<Item = &'a str>,
    widths: &[usize],
    headers: &[(&str, Align)],
) -> std::io::Result<()> {
    let mut line = String::new();
    let last = widths.len().saturating_sub(1);
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            line.push_str("  ");
        }
        let width = widths[i];
        let len = cell.chars().count();
        let pad = width.saturating_sub(len);
        match headers[i].1 {
            Align::Left => {
                line.push_str(cell);
                if i < last {
                    for _ in 0..pad {
                        line.push(' ');
                    }
                }
            }
            Align::Right => {
                for _ in 0..pad {
                    line.push(' ');
                }
                line.push_str(cell);
            }
        }
    }
    writeln!(out, "{line}")
}

/// Writes a single pretty-printed JSON value with a trailing newline to `out`.
pub fn write_json<T: Serialize>(out: &mut dyn Write, value: &T) -> std::io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value).map_err(std::io::Error::other)?;
    writeln!(out)
}

#[derive(Serialize)]
struct ErrorJson<'a> {
    error: &'a str,
}

/// Writes an error message to `stderr` (as `{"error": "..."}` when `json` is true).
pub fn write_error(stderr: &mut dyn Write, message: &str, json: bool) {
    if json {
        if let Ok(encoded) = serde_json::to_string(&ErrorJson { error: message }) {
            let _ = writeln!(stderr, "{encoded}");
        } else {
            let _ = writeln!(stderr, "{{\"error\":\"internal formatting error\"}}");
        }
    } else {
        let _ = writeln!(stderr, "error: {message}");
    }
}

pub fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

// ---- JSON payload types (stable snake_case schema) -----------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackJson {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub album_id: Option<i64>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_ms: u64,
    pub path: String,
}

impl TrackJson {
    pub fn from_track(track: &Track, album_id: Option<AlbumId>) -> Self {
        Self {
            id: track.id.0,
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            album_artist: track.album_artist.clone(),
            album_id: album_id.map(|id| id.0),
            track_no: track.track_no,
            disc_no: track.disc_no,
            year: track.year,
            genre: track.genre.clone(),
            duration_ms: track.duration_ms,
            path: path_string(&track.path),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AlbumJson {
    pub id: i64,
    pub title: String,
    pub album_artist: String,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
}

impl From<&Album> for AlbumJson {
    fn from(album: &Album) -> Self {
        Self {
            id: album.id.0,
            title: album.title.clone(),
            album_artist: album.album_artist.clone(),
            year: album.year,
            track_count: album.track_count,
            duration_ms: album.total_duration_ms,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ArtistJson {
    pub name: String,
    pub album_count: u32,
    pub track_count: u32,
}

impl From<&Artist> for ArtistJson {
    fn from(artist: &Artist) -> Self {
        Self {
            name: artist.name.clone(),
            album_count: artist.album_count,
            track_count: artist.track_count,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlaylistJson {
    pub id: i64,
    pub name: String,
    pub track_count: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

impl From<&Playlist> for PlaylistJson {
    fn from(pl: &Playlist) -> Self {
        Self {
            id: pl.id.0,
            name: pl.name.clone(),
            track_count: pl.track_count,
            created_at: pl.created_at,
            updated_at: pl.updated_at,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlaylistEntryJson {
    /// 1-based position matching `wrenn playlist show`, `remove`, and `move`.
    pub position: usize,
    pub track_id: Option<i64>,
    pub missing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub path: String,
}

impl PlaylistEntryJson {
    pub fn from_entry(position: usize, entry: &PlaylistEntry) -> Self {
        Self {
            position,
            track_id: entry.track_id.map(|id| id.0),
            missing: entry.is_missing(),
            title: entry.title.clone(),
            artist: entry.artist.clone(),
            album: entry.album.clone(),
            duration_ms: entry.duration_ms,
            path: path_string(&entry.path),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlaylistDetailJson {
    pub id: i64,
    pub name: String,
    pub track_count: u32,
    pub created_at: i64,
    pub updated_at: i64,
    pub entries: Vec<PlaylistEntryJson>,
}

#[derive(Debug, Serialize)]
pub struct PlaylistDeletedJson {
    pub deleted: bool,
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct PlaylistAddJson {
    pub id: i64,
    pub name: String,
    pub added: usize,
    pub track_count: usize,
}

#[derive(Debug, Serialize)]
pub struct PlaylistRemoveJson {
    pub id: i64,
    pub name: String,
    pub removed_position: usize,
    pub track_count: usize,
}

#[derive(Debug, Serialize)]
pub struct PlaylistMoveJson {
    pub id: i64,
    pub name: String,
    pub from: usize,
    pub to: usize,
    pub track_count: usize,
}

#[derive(Debug, Serialize)]
pub struct MatchCountsJson {
    pub exact_path: usize,
    pub relative_path: usize,
    pub mbid: usize,
    pub fingerprint: usize,
    pub metadata: usize,
}

#[derive(Debug, Serialize)]
pub struct PlaylistImportJson {
    pub id: i64,
    pub name: String,
    pub total_tracks: usize,
    pub matched: usize,
    pub missing: usize,
    pub matched_by: MatchCountsJson,
}

impl From<&ImportReport> for PlaylistImportJson {
    fn from(report: &ImportReport) -> Self {
        Self {
            id: report.playlist_id.0,
            name: report.name.clone(),
            total_tracks: report.total_tracks(),
            matched: report.matched_by.total(),
            missing: report.missing,
            matched_by: MatchCountsJson {
                exact_path: report.matched_by.exact_path,
                relative_path: report.matched_by.relative_path,
                mbid: report.matched_by.mbid,
                fingerprint: report.matched_by.fingerprint,
                metadata: report.matched_by.metadata,
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlaylistExportJson {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub format: String,
}

#[derive(Debug, Serialize)]
pub struct ScanJson {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub skipped_roots: Vec<String>,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

impl From<&ScanReport> for ScanJson {
    fn from(report: &ScanReport) -> Self {
        Self {
            added: report.added,
            updated: report.updated,
            removed: report.removed,
            unchanged: report.unchanged,
            failed: report.failed,
            skipped_roots: report
                .skipped_roots
                .iter()
                .map(|p| path_string(p))
                .collect(),
            cancelled: report.cancelled,
            elapsed_ms: u64::try_from(report.elapsed.as_millis()).unwrap_or(u64::MAX),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FolderAddJson {
    pub path: String,
    pub already_configured: bool,
    pub scan: ScanJson,
}

#[derive(Debug, Serialize)]
pub struct FolderRemoveJson {
    pub path: String,
    pub removed_tracks: usize,
}

// ---- Human renderers -----------------------------------------------------------------------

pub fn write_tracks_human(out: &mut dyn Write, tracks: &[Track]) -> std::io::Result<()> {
    if tracks.is_empty() {
        return Ok(());
    }
    let headers = [
        ("ID", Align::Right),
        ("TITLE", Align::Left),
        ("ARTIST", Align::Left),
        ("ALBUM", Align::Left),
        ("DURATION", Align::Right),
    ];
    let rows: Vec<Vec<String>> = tracks
        .iter()
        .map(|t| {
            vec![
                t.id.to_string(),
                t.title.clone(),
                t.artist.clone(),
                t.album.clone(),
                format_duration(t.duration_ms),
            ]
        })
        .collect();
    write_table(out, &headers, &rows)
}

pub fn write_albums_human(out: &mut dyn Write, albums: &[Album]) -> std::io::Result<()> {
    if albums.is_empty() {
        return Ok(());
    }
    let headers = [
        ("ID", Align::Right),
        ("TITLE", Align::Left),
        ("ARTIST", Align::Left),
        ("YEAR", Align::Right),
        ("TRACKS", Align::Right),
        ("DURATION", Align::Right),
    ];
    let rows: Vec<Vec<String>> = albums
        .iter()
        .map(|a| {
            vec![
                a.id.to_string(),
                a.title.clone(),
                a.album_artist.clone(),
                a.year.map_or_else(|| "-".to_owned(), |y| y.to_string()),
                a.track_count.to_string(),
                format_duration(a.total_duration_ms),
            ]
        })
        .collect();
    write_table(out, &headers, &rows)
}

pub fn write_artists_human(out: &mut dyn Write, artists: &[Artist]) -> std::io::Result<()> {
    if artists.is_empty() {
        return Ok(());
    }
    let headers = [
        ("NAME", Align::Left),
        ("ALBUMS", Align::Right),
        ("TRACKS", Align::Right),
    ];
    let rows: Vec<Vec<String>> = artists
        .iter()
        .map(|a| {
            vec![
                a.name.clone(),
                a.album_count.to_string(),
                a.track_count.to_string(),
            ]
        })
        .collect();
    write_table(out, &headers, &rows)
}

pub fn write_playlists_human(out: &mut dyn Write, playlists: &[Playlist]) -> std::io::Result<()> {
    if playlists.is_empty() {
        return Ok(());
    }
    let headers = [
        ("ID", Align::Right),
        ("NAME", Align::Left),
        ("TRACKS", Align::Right),
    ];
    let rows: Vec<Vec<String>> = playlists
        .iter()
        .map(|p| vec![p.id.to_string(), p.name.clone(), p.track_count.to_string()])
        .collect();
    write_table(out, &headers, &rows)
}

pub fn write_playlist_show_human(
    out: &mut dyn Write,
    playlist: &Playlist,
    entries: &[PlaylistEntry],
) -> std::io::Result<()> {
    writeln!(
        out,
        "Playlist #{}: {} ({} {})",
        playlist.id,
        playlist.name,
        entries.len(),
        plural(entries.len(), "track", "tracks")
    )?;
    if entries.is_empty() {
        return Ok(());
    }
    let headers = [
        ("#", Align::Right),
        ("TRACK", Align::Right),
        ("TITLE", Align::Left),
        ("ARTIST", Align::Left),
        ("ALBUM", Align::Left),
        ("DURATION", Align::Right),
    ];
    let rows: Vec<Vec<String>> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            vec![
                (i + 1).to_string(),
                e.track_id
                    .map_or_else(|| "missing".to_owned(), |id| id.to_string()),
                e.title.clone(),
                e.artist.clone(),
                e.album.clone(),
                format_duration(e.duration_ms),
            ]
        })
        .collect();
    write_table(out, &headers, &rows)
}

pub fn write_status_human(out: &mut dyn Write, status: &StatusJson) -> std::io::Result<()> {
    writeln!(out, "State:    {}", status.state.as_str())?;
    if let Some(track) = &status.track {
        writeln!(
            out,
            "Track:    #{} {} — {}",
            track.id, track.title, track.artist
        )?;
        writeln!(out, "Album:    {}", track.album)?;
        writeln!(
            out,
            "Position: {} / {}",
            format_duration(status.position_ms),
            format_duration(status.duration_ms)
        )?;
    }
    if let Some(pos) = status.queue_position {
        writeln!(out, "Queue:    {pos}/{}", status.queue_length)?;
    } else {
        writeln!(out, "Queue:    {}", status.queue_length)?;
    }
    if status.muted {
        writeln!(out, "Volume:   {}% (muted)", status.volume)?;
    } else {
        writeln!(out, "Volume:   {}%", status.volume)?;
    }
    writeln!(
        out,
        "Shuffle:  {}  Repeat: {}",
        if status.shuffle { "on" } else { "off" },
        status.repeat.as_str()
    )?;
    if let Some(scan) = status.scanning {
        writeln!(out, "Scanning: {}/{}", scan.scanned, scan.total)?;
    }
    Ok(())
}

pub fn write_status_brief_human(out: &mut dyn Write, status: &StatusJson) -> std::io::Result<()> {
    let label = match status.state {
        PlaybackStateJson::Playing => "Playing",
        PlaybackStateJson::Paused => "Paused",
        PlaybackStateJson::Stopped => "Stopped",
    };
    if let Some(track) = &status.track {
        writeln!(
            out,
            "{label}: {} — {} ({} / {})",
            track.title,
            track.artist,
            format_duration(status.position_ms),
            format_duration(status.duration_ms)
        )
    } else {
        writeln!(out, "{label}")
    }
}

pub fn write_queue_human(out: &mut dyn Write, queue: &QueueJson) -> std::io::Result<()> {
    if queue.entries.is_empty() {
        writeln!(out, "Queue is empty.")?;
        return Ok(());
    }
    let headers = [
        ("", Align::Left),
        ("#", Align::Right),
        ("ID", Align::Right),
        ("TITLE", Align::Left),
        ("ARTIST", Align::Left),
        ("ALBUM", Align::Left),
        ("DURATION", Align::Right),
    ];
    let rows: Vec<Vec<String>> = queue
        .entries
        .iter()
        .map(|entry| {
            vec![
                if entry.current { ">" } else { "" }.to_owned(),
                entry.position.to_string(),
                entry.track.id.to_string(),
                entry.track.title.clone(),
                entry.track.artist.clone(),
                entry.track.album.clone(),
                format_duration(entry.track.duration_ms),
            ]
        })
        .collect();
    write_table(out, &headers, &rows)
}
