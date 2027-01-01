//! Incremental folder scanner, tag reader, and cover thumbnail cache.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use lofty::ape::ApeTag;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag, TagType};
use walkdir::WalkDir;

use crate::cover::{ape_picture, flatten};
use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::{
    CoverId, CoverInfo, FileState, NewTrack, UNKNOWN_ARTIST, fallback_album, file_title,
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

/// Picture types looked up in APE tags.
pub(crate) const APE_PICTURE_TYPES: &[PictureType] = &[
    PictureType::CoverFront,
    PictureType::Other,
    PictureType::CoverBack,
    PictureType::Leaflet,
    PictureType::Media,
    PictureType::LeadArtist,
    PictureType::Artist,
    PictureType::Band,
    PictureType::Illustration,
];

const MAX_COVER_DIMENSION: u32 = 256;
const JPEG_QUALITY: u8 = 85;

/// Minimum number of files requiring tag reads before spawning parallel scanner workers.
const PARALLEL_THRESHOLD: usize = 16;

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
    /// `true` when the scan was stopped early via a cancellation flag before writing to SQLite.
    pub cancelled: bool,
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

/// Returns the bounded worker thread count used for cold/incremental tag reading: roughly half
/// the available hardware threads (at least 1) so background scans leave the desktop responsive.
fn scanner_worker_count(work_len: usize) -> usize {
    if work_len < PARALLEL_THRESHOLD {
        return 1;
    }
    let cores = thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2);
    (cores / 2).max(1).min(work_len)
}

struct WorkItem {
    order: usize,
    path: PathBuf,
    state: FileState,
    is_update: bool,
}

struct WorkOutput {
    order: usize,
    path: PathBuf,
    is_update: bool,
    result: std::result::Result<NewTrack, String>,
}

/// Incrementally scans `roots`, updating `lib` and writing cover thumbnails under `covers_dir`.
///
/// Files whose `(file_size, mtime)` match the last scan are skipped without re-reading tags or
/// spawning worker threads. Files that need tag reading and cover thumbnailing are processed in
/// parallel across roughly half the machine's CPU cores, then written to SQLite (upserts,
/// missing-file removals, and playlist relinking) in a single transaction. Unreadable or corrupt
/// audio files are skipped and counted in [`ScanReport::failed`]. Tracks previously indexed under
/// an accessible root (and not under a skipped nested root) that are no longer present on disk are
/// removed.
///
/// If a root is missing or not a directory (for example, an unmounted drive), that root is skipped
/// without deleting its existing tracks (even if a parent directory is also configured), reported
/// in [`ScanReport::skipped_roots`], and the remaining roots are still scanned.
pub fn scan(
    roots: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    progress: impl FnMut(ScanProgress),
) -> Result<ScanReport> {
    let never_cancel = AtomicBool::new(false);
    scan_cancellable(roots, lib, covers_dir, &never_cancel, progress)
}

/// Like [`scan`], but cooperatively checks `cancel` between directory entries, files, and worker
/// chunks so an in-progress scan stops promptly on shutdown without writing partial state to
/// SQLite.
pub fn scan_cancellable(
    roots: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(ScanProgress),
) -> Result<ScanReport> {
    let started = Instant::now();
    fs::create_dir_all(covers_dir)?;

    let mut accessible_roots: Vec<&Path> = Vec::with_capacity(roots.len());
    let mut skipped_roots = Vec::new();
    for root in roots {
        match fs::metadata(root) {
            Ok(meta) if meta.is_dir() => accessible_roots.push(root.as_path()),
            _ => skipped_roots.push(root.clone()),
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(cancelled_report(skipped_roots, 0, 0, started.elapsed()));
    }

    let mut existing_states: HashMap<PathBuf, FileState> = HashMap::new();
    for &root in &accessible_roots {
        existing_states.extend(lib.track_states_under(root)?);
    }

    // Collect candidate files up front so progress reports an accurate total.
    let mut candidates = Vec::new();
    let mut seen_candidates = HashSet::new();
    let mut failed = 0usize;

    for &root in &accessible_roots {
        if cancel.load(Ordering::Relaxed) {
            return Ok(cancelled_report(
                skipped_roots,
                0,
                failed,
                started.elapsed(),
            ));
        }
        for entry in WalkDir::new(root).follow_links(false) {
            if cancel.load(Ordering::Relaxed) {
                return Ok(cancelled_report(
                    skipped_roots,
                    0,
                    failed,
                    started.elapsed(),
                ));
            }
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
    let mut scanned = 0usize;

    // Phase 1: fast stat-only check. Unchanged files never touch lofty, image decoding, or worker
    // threads.
    let mut work_items = Vec::new();
    for (order, path) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(cancelled_report(
                skipped_roots,
                unchanged,
                failed,
                started.elapsed(),
            ));
        }
        let state = match read_file_state(&path) {
            Ok(state) => state,
            Err(_) => {
                failed += 1;
                scanned += 1;
                progress(ScanProgress {
                    scanned,
                    total,
                    current_path: Some(path),
                });
                continue;
            }
        };

        let existing = existing_states.get(&path).copied();
        if existing == Some(state) {
            unchanged += 1;
            scanned += 1;
            progress(ScanProgress {
                scanned,
                total,
                current_path: Some(path),
            });
            continue;
        }

        if path.to_str().is_none() {
            failed += 1;
            scanned += 1;
            progress(ScanProgress {
                scanned,
                total,
                current_path: Some(path),
            });
            continue;
        }

        work_items.push(WorkItem {
            order,
            path,
            state,
            is_update: existing.is_some(),
        });
    }

    // Phase 2: tag reading and cover thumbnailing (parallelized across ~half the cores when large).
    let cover_cache = SharedCoverCache::new(covers_dir);
    let mut indexed: Vec<(usize, NewTrack)> = Vec::with_capacity(work_items.len());

    let workers = scanner_worker_count(work_items.len());
    if workers <= 1 {
        for item in work_items {
            if cancel.load(Ordering::Relaxed) {
                return Ok(cancelled_report(
                    skipped_roots,
                    unchanged,
                    failed,
                    started.elapsed(),
                ));
            }
            let res = read_track(&item.path, item.state, &cover_cache);
            match res {
                Ok(track) => {
                    if item.is_update {
                        updated += 1;
                    } else {
                        added += 1;
                    }
                    indexed.push((item.order, track));
                }
                Err(_) => {
                    failed += 1;
                }
            }
            scanned += 1;
            progress(ScanProgress {
                scanned,
                total,
                current_path: Some(item.path),
            });
        }
    } else {
        // Dispatch in directory-local chunks so each worker processes whole albums independently
        // instead of colliding on the same album's cover lock/OnceLock.
        let chunk_size = (work_items.len() / (workers * 4)).clamp(16, 64);
        let next_chunk = AtomicUsize::new(0);
        let work_slice: &[WorkItem] = &work_items;
        let covers_ref = &cover_cache;
        let (tx, rx) = mpsc::channel::<WorkOutput>();

        thread::scope(|scope| {
            for worker_id in 0..workers {
                let worker_tx = tx.clone();
                let next_ref = &next_chunk;
                let _ = thread::Builder::new()
                    .name(format!("wrenn-scan-{worker_id}"))
                    .spawn_scoped(scope, move || {
                        loop {
                            if cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let start = next_ref.fetch_add(chunk_size, Ordering::Relaxed);
                            if start >= work_slice.len() {
                                break;
                            }
                            let end = (start + chunk_size).min(work_slice.len());
                            for item in &work_slice[start..end] {
                                if cancel.load(Ordering::Relaxed) {
                                    break;
                                }
                                let result = read_track(&item.path, item.state, covers_ref);
                                let _ = worker_tx.send(WorkOutput {
                                    order: item.order,
                                    path: item.path.clone(),
                                    is_update: item.is_update,
                                    result,
                                });
                            }
                        }
                    });
            }
            drop(tx);

            while let Ok(out) = rx.recv() {
                match out.result {
                    Ok(track) => {
                        if out.is_update {
                            updated += 1;
                        } else {
                            added += 1;
                        }
                        indexed.push((out.order, track));
                    }
                    Err(_) => {
                        failed += 1;
                    }
                }
                scanned += 1;
                progress(ScanProgress {
                    scanned,
                    total,
                    current_path: Some(out.path),
                });
            }
        });

        // Restore deterministic path order before batch SQLite insertion.
        indexed.sort_unstable_by_key(|(order, _)| *order);
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(cancelled_report(
            skipped_roots,
            unchanged,
            failed,
            started.elapsed(),
        ));
    }

    // Phase 3: single-transaction SQLite upsert + missing-file cleanup (excluding skipped nested
    // roots) + playlist relinking.
    let to_upsert: Vec<NewTrack> = indexed.into_iter().map(|(_, track)| track).collect();
    let covers = cover_cache.into_recorded_covers();
    let (_, removed) = lib.commit_scan(
        &covers,
        &to_upsert,
        &accessible_roots,
        &skipped_roots,
        &seen_candidates,
    )?;

    Ok(ScanReport {
        added,
        updated,
        removed,
        unchanged,
        failed,
        skipped_roots,
        cancelled: false,
        elapsed: started.elapsed(),
    })
}

fn cancelled_report(
    skipped_roots: Vec<PathBuf>,
    unchanged: usize,
    failed: usize,
    elapsed: Duration,
) -> ScanReport {
    ScanReport {
        added: 0,
        updated: 0,
        removed: 0,
        unchanged,
        failed,
        skipped_roots,
        cancelled: true,
        elapsed,
    }
}

pub(crate) fn read_file_state(path: &Path) -> std::io::Result<FileState> {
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

/// Reads one audio file again and stores the result, after Wrenn itself changed the file.
pub(crate) fn reindex_file(path: &Path, lib: &mut Library, covers_dir: &Path) -> Result<()> {
    fs::create_dir_all(covers_dir)?;
    let covers = SharedCoverCache::new(covers_dir);
    let track = read_track(path, read_file_state(path)?, &covers).map_err(Error::CoverWrite)?;
    lib.upsert_covers_and_tracks(&covers.into_recorded_covers(), &[track])?;
    Ok(())
}

pub(crate) fn read_tagged(path: &Path) -> std::result::Result<TaggedFile, String> {
    Probe::open(path)
        .map_err(|e| e.to_string())?
        .guess_file_type()
        .map_err(|e| e.to_string())?
        .read()
        .map_err(|e| e.to_string())
}

fn read_track(
    path: &Path,
    state: FileState,
    covers: &SharedCoverCache<'_>,
) -> std::result::Result<NewTrack, String> {
    let tagged = read_tagged(path)?;

    // Reject files that parsed without any recognizable audio properties or tags (e.g. garbage
    // bytes with an `.mp3` extension).
    if tagged.properties().duration().as_millis() == 0
        && tagged.tags().is_empty()
        && tagged.properties().sample_rate().is_none()
    {
        return Err("unrecognized or corrupt audio stream".to_owned());
    }

    let cover = if let Some(pic) = pick_cover(&embedded_pictures(&tagged)) {
        covers.store_bytes(pic.data())
    } else if let Some(parent) = path.parent() {
        covers.folder_cover(parent)
    } else {
        None
    };

    Ok(track_from_tagged(path, state, &tagged, cover))
}

/// Resolves a file's tags, with fallbacks for missing ones, into a library track.
pub(crate) fn track_from_tagged(
    path: &Path,
    state: FileState,
    tagged: &TaggedFile,
    cover: Option<CoverId>,
) -> NewTrack {
    let duration_ms = u64::try_from(tagged.properties().duration().as_millis()).unwrap_or(u64::MAX);

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let title = tag
        .and_then(|t| non_empty(t.title().as_deref()))
        .unwrap_or_else(|| file_title(path));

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

    NewTrack {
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
    }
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

/// Every picture embedded in the file, grouped by tag with the format's main tag first.
pub(crate) fn embedded_pictures(tagged: &TaggedFile) -> Vec<Vec<Cow<'_, Picture>>> {
    let primary = tagged.primary_tag();
    let others = tagged
        .tags()
        .iter()
        .filter(|t| !primary.is_some_and(|p| std::ptr::eq(*t, p)));
    primary
        .into_iter()
        .chain(others)
        .map(|tag| {
            if tag.tag_type() == TagType::Ape {
                // lofty doesn't turn APE pictures into `Tag::pictures`.
                let ape = ApeTag::from(tag.clone());
                APE_PICTURE_TYPES
                    .iter()
                    .filter_map(|t| ape_picture(&ape, *t))
                    .map(Cow::Owned)
                    .collect()
            } else {
                tag.pictures().iter().map(Cow::Borrowed).collect()
            }
        })
        .collect()
}

/// Picks the cover among [`embedded_pictures`]: a front cover, then an untyped picture, then any.
pub(crate) fn pick_cover<'a>(pictures: &'a [Vec<Cow<'_, Picture>>]) -> Option<&'a Picture> {
    pick_cover_by(pictures, |p| p.pic_type()).map(Cow::as_ref)
}

/// The rule of [`pick_cover`] for any list of things that have a picture type.
pub(crate) fn pick_cover_by<T>(
    pictures: &[Vec<T>],
    picture_type: impl Fn(&T) -> PictureType,
) -> Option<&T> {
    let of_type = |t| pictures.iter().flatten().find(|p| picture_type(p) == t);
    of_type(PictureType::CoverFront)
        .or_else(|| of_type(PictureType::Other))
        .or_else(|| pictures.iter().flatten().next())
}

/// Thread-safe, deduplicating cover cache shared across parallel scanner workers.
///
/// Each unique cover hash (and each album folder lookup) is initialized at most once via
/// `OnceLock`, so distinct covers decode/resize/encode in parallel while tracks sharing the same
/// artwork never duplicate work or race on temp files.
pub(crate) struct SharedCoverCache<'a> {
    covers_dir: &'a Path,
    by_hash: Mutex<HashMap<CoverId, Arc<OnceLock<Option<CoverInfo>>>>>,
    by_folder: Mutex<HashMap<PathBuf, Arc<OnceLock<Option<CoverId>>>>>,
    tmp_seq: AtomicU64,
}

impl<'a> SharedCoverCache<'a> {
    pub(crate) fn new(covers_dir: &'a Path) -> Self {
        Self {
            covers_dir,
            by_hash: Mutex::new(HashMap::new()),
            by_folder: Mutex::new(HashMap::new()),
            tmp_seq: AtomicU64::new(1),
        }
    }

    pub(crate) fn folder_cover(&self, dir: &Path) -> Option<CoverId> {
        let slot = {
            let mut map = self.by_folder.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(dir) {
                Arc::clone(existing)
            } else {
                let fresh = Arc::new(OnceLock::new());
                map.insert(dir.to_path_buf(), Arc::clone(&fresh));
                fresh
            }
        };
        slot.get_or_init(|| {
            find_folder_cover_file(dir)
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| self.store_bytes(&bytes))
        })
        .clone()
    }

    pub(crate) fn store_bytes(&self, bytes: &[u8]) -> Option<CoverId> {
        let hash = blake3::hash(bytes).to_hex().to_string();
        let id = CoverId(hash);
        let slot = {
            let mut map = self.by_hash.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(map.entry(id.clone()).or_default())
        };
        let info = slot.get_or_init(|| self.decode_and_write_cover(&id, bytes));
        info.as_ref().map(|c| c.id.clone())
    }

    fn decode_and_write_cover(&self, id: &CoverId, bytes: &[u8]) -> Option<CoverInfo> {
        let dest = self.covers_dir.join(format!("{}.jpg", id.as_str()));
        if dest.is_file()
            && let Ok((width, height)) = image::image_dimensions(&dest)
        {
            return Some(CoverInfo {
                id: id.clone(),
                width,
                height,
            });
        }

        let img = image::load_from_memory(bytes).ok()?;
        let thumb = if img.width() > MAX_COVER_DIMENSION || img.height() > MAX_COVER_DIMENSION {
            img.thumbnail(MAX_COVER_DIMENSION, MAX_COVER_DIMENSION)
        } else {
            img
        };
        let rgb = flatten(&thumb);
        let (width, height) = (rgb.width(), rgb.height());

        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self.covers_dir.join(format!(".{}.{seq}.tmp", id.as_str()));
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

        Some(CoverInfo {
            id: id.clone(),
            width,
            height,
        })
    }

    fn into_recorded_covers(self) -> Vec<CoverInfo> {
        let map = self.by_hash.into_inner().unwrap_or_else(|e| e.into_inner());
        let mut covers: Vec<CoverInfo> = map
            .into_values()
            .filter_map(|slot| slot.get().and_then(Clone::clone))
            .collect();
        covers.sort_by(|a, b| a.id.cmp(&b.id));
        covers
    }
}

pub(crate) fn find_folder_cover_file(dir: &Path) -> Option<PathBuf> {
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

    #[test]
    fn worker_count_stays_inline_for_small_batches_and_bounded_for_large() {
        assert_eq!(scanner_worker_count(0), 1);
        assert_eq!(scanner_worker_count(10), 1);
        let large = scanner_worker_count(1_000);
        let cores = thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(2);
        assert!(large >= 1);
        assert!(large <= (cores / 2).max(1));
    }
}
