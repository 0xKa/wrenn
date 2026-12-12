//! Incremental folder scanner, tag reader, and cover thumbnail cache.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use walkdir::WalkDir;

use crate::error::Result;
use crate::library::Library;
use crate::model::{
    CoverId, CoverInfo, FileState, NewTrack, UNKNOWN_ARTIST, fallback_album, fallback_title,
};

/// Audio file extensions recognized by the scanner (case-insensitive).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "opus", "ogg", "oga", "m4a", "mp4", "aac", "wav", "aiff", "ape", "wv",
];

const FOLDER_COVER_NAMES: &[&str] = &[
    "cover.jpg",
    "folder.jpg",
    "front.jpg",
    "cover.png",
    "folder.png",
];

const MAX_COVER_DIMENSION: u32 = 256;
const JPEG_QUALITY: u8 = 85;

/// Progress notification emitted during [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanProgress {
    /// Number of candidate audio files processed so far.
    pub scanned: usize,
    /// Total number of candidate audio files discovered across all roots.
    pub total: usize,
    /// Path of the file most recently processed, if any.
    pub current_path: Option<PathBuf>,
}

/// Summary statistics returned by [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    /// Number of newly indexed tracks.
    pub added: usize,
    /// Number of existing tracks whose metadata was refreshed.
    pub updated: usize,
    /// Number of tracks removed because their files no longer exist on disk.
    pub removed: usize,
    /// Number of tracks skipped because `(file_size, mtime)` did not change.
    pub unchanged: usize,
    /// Number of audio files that could not be read or parsed.
    pub failed: usize,
    /// Configured roots that were missing or not directories and were skipped without deleting
    /// their existing tracks.
    pub skipped_roots: Vec<PathBuf>,
    /// Wall-clock time taken by the scan.
    pub elapsed: Duration,
}

/// Returns `true` if `path` has a supported audio file extension (case-insensitive).
pub fn is_supported_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SUPPORTED_EXTENSIONS
                .iter()
                .any(|&candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

/// Incrementally scans `roots`, updating `lib` and writing cover thumbnails under `covers_dir`.
///
/// Files whose `(file_size, mtime)` match the last scan are skipped without re-reading tags.
/// Unreadable or corrupt audio files are skipped and counted in [`ScanReport::failed`]. Tracks
/// previously indexed under an accessible root that are no longer present on disk are removed.
///
/// If a root is missing or not a directory (for example, an unmounted drive), that root is skipped
/// without deleting its existing tracks, reported in [`ScanReport::skipped_roots`], and the
/// remaining roots are still scanned.
pub fn scan(
    roots: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    mut progress: impl FnMut(ScanProgress),
) -> Result<ScanReport> {
    let started = Instant::now();
    fs::create_dir_all(covers_dir)?;

    let mut accessible_roots = Vec::with_capacity(roots.len());
    let mut skipped_roots = Vec::new();
    for root in roots {
        match fs::metadata(root) {
            Ok(meta) if meta.is_dir() => accessible_roots.push(root),
            _ => skipped_roots.push(root.clone()),
        }
    }

    let mut existing_states: HashMap<PathBuf, FileState> = HashMap::new();
    for root in &accessible_roots {
        existing_states.extend(lib.track_states_under(root)?);
    }

    // Collect candidate files up front so progress reports an accurate total.
    let mut candidates = Vec::new();
    let mut seen_candidates = HashSet::new();
    let mut failed = 0usize;

    for root in &accessible_roots {
        for entry in WalkDir::new(root).follow_links(false) {
            let Ok(entry) = entry else {
                failed += 1;
                continue;
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.into_path();
            if !is_supported_audio_path(&path) {
                continue;
            }
            if seen_candidates.insert(path.clone()) {
                candidates.push(path);
            }
        }
    }
    candidates.sort();

    let total = candidates.len();
    let mut added = 0usize;
    let mut updated = 0usize;
    let mut unchanged = 0usize;

    let mut to_upsert = Vec::new();
    let mut cover_cache = CoverCache::new(covers_dir);

    for (idx, path) in candidates.into_iter().enumerate() {
        let state = match read_file_state(&path) {
            Ok(state) => state,
            Err(_) => {
                failed += 1;
                progress(ScanProgress {
                    scanned: idx + 1,
                    total,
                    current_path: Some(path),
                });
                continue;
            }
        };

        let existing = existing_states.get(&path).copied();
        if existing == Some(state) {
            unchanged += 1;
            progress(ScanProgress {
                scanned: idx + 1,
                total,
                current_path: Some(path),
            });
            continue;
        }

        if path.to_str().is_none() {
            failed += 1;
            progress(ScanProgress {
                scanned: idx + 1,
                total,
                current_path: Some(path),
            });
            continue;
        }

        match read_track(&path, state, &mut cover_cache) {
            Ok(track) => {
                if existing.is_some() {
                    updated += 1;
                } else {
                    added += 1;
                }
                to_upsert.push(track);
            }
            Err(_) => {
                failed += 1;
            }
        }

        progress(ScanProgress {
            scanned: idx + 1,
            total,
            current_path: Some(path),
        });
    }

    let covers = cover_cache.into_recorded_covers();
    lib.upsert_covers_and_tracks(&covers, &to_upsert)?;

    let mut removed = 0usize;
    for root in &accessible_roots {
        removed += lib.remove_missing_under(root, &seen_candidates)?;
    }

    Ok(ScanReport {
        added,
        updated,
        removed,
        unchanged,
        failed,
        skipped_roots,
        elapsed: started.elapsed(),
    })
}

fn read_file_state(path: &Path) -> std::io::Result<FileState> {
    let meta = fs::metadata(path)?;
    let modified = meta.modified()?;
    Ok(FileState {
        file_size: meta.len(),
        mtime: system_time_to_nanos(modified),
    })
}

fn system_time_to_nanos(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
        Err(err) => {
            let d = err.duration();
            i64::try_from(d.as_nanos()).map(|n| -n).unwrap_or(i64::MIN)
        }
    }
}

fn read_track(
    path: &Path,
    state: FileState,
    covers: &mut CoverCache<'_>,
) -> std::result::Result<NewTrack, String> {
    let probe = Probe::open(path)
        .map_err(|e| e.to_string())?
        .guess_file_type()
        .map_err(|e| e.to_string())?;
    let tagged = probe.read().map_err(|e| e.to_string())?;

    let duration_ms = u64::try_from(tagged.properties().duration().as_millis()).unwrap_or(u64::MAX);
    // Reject files that parsed without any recognizable audio properties or tags (e.g. garbage
    // bytes with an `.mp3` extension).
    if duration_ms == 0 && tagged.tags().is_empty() && tagged.properties().sample_rate().is_none() {
        return Err("unrecognized or corrupt audio stream".to_owned());
    }

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let title = tag
        .and_then(|t| non_empty(t.title().as_deref()))
        .unwrap_or_else(|| fallback_title(path));

    let artist = tag
        .and_then(|t| non_empty(t.artist().as_deref()))
        .unwrap_or_else(|| UNKNOWN_ARTIST.to_owned());

    let album = tag
        .and_then(|t| non_empty(t.album().as_deref()))
        .unwrap_or_else(|| fallback_album(path));

    let album_artist = tag
        .and_then(|t| non_empty(t.get_string(ItemKey::AlbumArtist)))
        .unwrap_or_else(|| artist.clone());

    let track_no = tag.and_then(Accessor::track);
    let disc_no = tag.and_then(Accessor::disk);
    let year = tag.and_then(extract_year);
    let genre = tag.and_then(|t| non_empty(t.genre().as_deref()));
    let mbid = tag
        .and_then(|t| non_empty(t.get_string(ItemKey::MusicBrainzRecordingId)))
        .or_else(|| {
            tagged
                .tags()
                .iter()
                .find_map(|t| non_empty(t.get_string(ItemKey::MusicBrainzRecordingId)))
        });

    let cover = if let Some(pic) = find_embedded_cover(&tagged) {
        covers.store_bytes(pic.data())
    } else if let Some(parent) = path.parent() {
        covers.folder_cover(parent)
    } else {
        None
    };

    Ok(NewTrack {
        path: path.to_path_buf(),
        title,
        artist,
        album,
        album_artist,
        track_no,
        disc_no,
        year,
        genre,
        duration_ms,
        file_size: state.file_size,
        mtime: state.mtime,
        cover,
        mbid,
    })
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn extract_year(tag: &Tag) -> Option<i32> {
    if let Some(ts) = tag.date()
        && ts.year > 0
    {
        return Some(i32::from(ts.year));
    }
    for key in [
        ItemKey::RecordingDate,
        ItemKey::ReleaseDate,
        ItemKey::OriginalReleaseDate,
        ItemKey::Year,
    ] {
        if let Some(raw) = tag.get_string(key)
            && let Some(year) = parse_leading_year(raw)
        {
            return Some(year);
        }
    }
    None
}

fn parse_leading_year(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.len() < 4 {
        return None;
    }
    let prefix = trimmed.get(..4)?;
    if !prefix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = prefix.parse().ok()?;
    (year > 0).then_some(year)
}

fn find_embedded_cover(tagged: &TaggedFile) -> Option<&Picture> {
    let tags: Vec<&Tag> = match tagged.primary_tag() {
        Some(primary) => std::iter::once(primary)
            .chain(tagged.tags().iter().filter(|t| !std::ptr::eq(*t, primary)))
            .collect(),
        None => tagged.tags().iter().collect(),
    };

    for tag in &tags {
        if let Some(pic) = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
        {
            return Some(pic);
        }
    }
    for tag in &tags {
        if let Some(pic) = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::Other)
        {
            return Some(pic);
        }
    }
    tags.iter().find_map(|tag| tag.pictures().first())
}

struct CoverCache<'a> {
    covers_dir: &'a Path,
    by_hash: HashMap<CoverId, CoverInfo>,
    by_folder: HashMap<PathBuf, Option<CoverId>>,
}

impl<'a> CoverCache<'a> {
    fn new(covers_dir: &'a Path) -> Self {
        Self {
            covers_dir,
            by_hash: HashMap::new(),
            by_folder: HashMap::new(),
        }
    }

    fn folder_cover(&mut self, dir: &Path) -> Option<CoverId> {
        if let Some(cached) = self.by_folder.get(dir) {
            return cached.clone();
        }
        let found = find_folder_cover_file(dir)
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| self.store_bytes(&bytes));
        self.by_folder.insert(dir.to_path_buf(), found.clone());
        found
    }

    fn store_bytes(&mut self, bytes: &[u8]) -> Option<CoverId> {
        let hash = blake3::hash(bytes).to_hex().to_string();
        let id = CoverId(hash);
        if self.by_hash.contains_key(&id) {
            return Some(id);
        }

        let dest = self.covers_dir.join(format!("{}.jpg", id.as_str()));
        if dest.is_file()
            && let Ok((width, height)) = image::image_dimensions(&dest)
        {
            self.by_hash.insert(
                id.clone(),
                CoverInfo {
                    id: id.clone(),
                    width,
                    height,
                },
            );
            return Some(id);
        }

        let img = image::load_from_memory(bytes).ok()?;
        let thumb = if img.width() > MAX_COVER_DIMENSION || img.height() > MAX_COVER_DIMENSION {
            img.thumbnail(MAX_COVER_DIMENSION, MAX_COVER_DIMENSION)
        } else {
            img
        };
        let rgb = thumb.to_rgb8();
        let (width, height) = (rgb.width(), rgb.height());

        let tmp_path = self.covers_dir.join(format!(".{}.tmp", id.as_str()));
        let write_result = (|| -> std::result::Result<(), Box<dyn std::error::Error>> {
            let file = File::create(&tmp_path)?;
            let mut writer = BufWriter::new(file);
            let mut encoder = JpegEncoder::new_with_quality(&mut writer, JPEG_QUALITY);
            encoder.encode_image(&rgb)?;
            drop(writer);
            fs::rename(&tmp_path, &dest)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
            return None;
        }

        self.by_hash.insert(
            id.clone(),
            CoverInfo {
                id: id.clone(),
                width,
                height,
            },
        );
        Some(id)
    }

    fn into_recorded_covers(self) -> Vec<CoverInfo> {
        self.by_hash.into_values().collect()
    }
}

fn find_folder_cover_file(dir: &Path) -> Option<PathBuf> {
    for name in FOLDER_COVER_NAMES {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // Case-insensitive fallback (e.g. `Cover.jpg` on case-sensitive Linux filesystems).
    let entries: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();

    for name in FOLDER_COVER_NAMES {
        if let Some(found) = entries.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        }) {
            return Some(found.clone());
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_all_supported_extensions_case_insensitively() {
        for ext in SUPPORTED_EXTENSIONS {
            assert!(is_supported_audio_path(Path::new(&format!("song.{ext}"))));
            assert!(is_supported_audio_path(Path::new(&format!(
                "song.{}",
                ext.to_ascii_uppercase()
            ))));
        }
        assert!(!is_supported_audio_path(Path::new("cover.jpg")));
        assert!(!is_supported_audio_path(Path::new("notes.txt")));
        assert!(!is_supported_audio_path(Path::new("no_extension")));
    }
}
