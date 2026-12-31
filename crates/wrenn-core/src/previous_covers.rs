//! The covers Wrenn replaced or removed, kept for a while so they can be restored.
//!
//! One record per song (by path) says how to undo its last cover change: which pictures to take
//! out of the file and which to put back. The pictures to put back are stored at full quality,
//! named by their hash, so songs that shared a cover share the stored file too.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lofty::picture::{MimeType, Picture, PictureType};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::error::{Error, Result};
use crate::library::{Library, path_to_str};
use crate::model::{CoverId, Track, TrackId, entry_title};
use crate::paths::DataPaths;
use crate::scanner::SharedCoverCache;

/// How long previous covers are kept unless the user chooses otherwise.
pub const DEFAULT_PREVIOUS_COVER_DAYS: u32 = 30;
/// The longest time that can be chosen.
pub const MAX_PREVIOUS_COVER_DAYS: u32 = 3650;

const DAYS_KEY: &str = "previous_cover_days";
const DAY_SECS: i64 = 24 * 60 * 60;
const TEMP_PREFIX: &str = ".tmp-";

pub(crate) const MIGRATION: &str = r#"
CREATE TABLE previous_covers (
    -- Never reused, so an Undo made for one change can't undo a later one.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT NOT NULL,
    changed_at INTEGER NOT NULL,
    -- The cover shown before the change.
    cover_id TEXT,
    -- Hash of the embedded cover after the change, to notice changes made by other apps.
    embedded_after TEXT
);

CREATE TABLE previous_cover_pictures (
    previous_id INTEGER NOT NULL REFERENCES previous_covers(id) ON DELETE CASCADE,
    -- 1: put back when restoring. 0: added by the change, taken out when restoring.
    put_back INTEGER NOT NULL,
    position INTEGER NOT NULL,
    hash TEXT NOT NULL,
    size INTEGER NOT NULL,
    picture_type INTEGER NOT NULL,
    mime TEXT,
    description TEXT,
    PRIMARY KEY (previous_id, put_back, position)
);

CREATE INDEX idx_previous_cover_pictures_hash ON previous_cover_pictures(hash);
"#;

/// Identifies one cover change that can be undone. A later change to the same song has another id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PreviousCoverId(pub i64);

/// The cover a song had before its last cover change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousCover {
    /// The change this belongs to.
    pub id: PreviousCoverId,
    /// The song, or `None` when no song at `path` is in the library anymore.
    pub track: Option<TrackId>,
    /// The song's file.
    pub path: PathBuf,
    /// The song's name: its file's, without the extension.
    pub title: String,
    /// Artist, as it is now or as it was when the cover changed if the song is gone.
    pub artist: String,
    /// Album, like `artist`.
    pub album: String,
    /// When the cover was changed, in Unix seconds.
    pub changed_at: i64,
    /// The previous cover, or `None` if the song had none.
    pub cover: Option<CoverId>,
    /// Size of the pictures stored for this song. 0 when it had no cover of its own.
    pub stored_bytes: u64,
    /// Hash of the embedded cover the change left, or `None` if it left none.
    pub embedded_after: Option<String>,
}

impl PreviousCover {
    /// Whole days until this is deleted, rounded up. 0 means it's due.
    pub fn days_left(&self, now: i64, keep_days: u32) -> u32 {
        let left = self
            .changed_at
            .saturating_add(i64::from(keep_days) * DAY_SECS)
            .saturating_sub(now);
        let days = (left.max(0) as u64).div_ceil(DAY_SECS as u64);
        // A clock that was set back must not promise more than the setting does.
        u32::try_from(days).unwrap_or(keep_days).min(keep_days)
    }
}

/// Every previous cover, and what they take on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviousCovers {
    /// One per song, the latest change first.
    pub items: Vec<PreviousCover>,
    /// Size of the stored pictures. Songs that share a picture count it once.
    pub total_bytes: u64,
}

/// The current time in Unix seconds.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Keeps other Wrenn processes, such as the CLI beside the open app, from changing or deleting
/// covers until the returned file is dropped. A change saves the old cover and then swaps the song,
/// and nobody may get in between: the saved cover could be the only copy.
pub(crate) fn lock_covers(paths: &DataPaths) -> Result<File> {
    // Beside the folder, which is only there once something was saved.
    let path = paths.previous_covers_dir.with_extension("lock");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.lock() {
        // Not every filesystem has locks. Covers still work there, one process at a time.
        Err(err) if err.kind() != ErrorKind::Unsupported => Err(err.into()),
        _ => Ok(file),
    }
}

/// What identifies an embedded picture: its type and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PictureId {
    pub(crate) picture_type: PictureType,
    pub(crate) hash: String,
}

impl PictureId {
    pub(crate) fn of(picture: &Picture) -> Self {
        Self {
            picture_type: picture.pic_type(),
            hash: hash(picture.data()),
        }
    }
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// How to undo a cover change that is about to be made.
pub(crate) struct UndoRecord<'a> {
    pub(crate) track: &'a Track,
    pub(crate) cover: Option<CoverId>,
    pub(crate) embedded_after: Option<String>,
    pub(crate) put_back: Vec<Picture>,
    pub(crate) take_out: Vec<PictureId>,
}

/// A record read back in full, to restore a cover or to reinstate the record itself.
pub(crate) struct SavedRecord {
    pub(crate) id: PreviousCoverId,
    path: String,
    title: String,
    artist: String,
    album: String,
    changed_at: i64,
    cover: Option<String>,
    pub(crate) embedded_after: Option<String>,
    put_back: Vec<SavedPicture>,
    take_out: Vec<SavedPicture>,
}

struct SavedPicture {
    hash: String,
    size: i64,
    picture_type: u8,
    mime: Option<String>,
    description: Option<String>,
}

impl SavedRecord {
    pub(crate) fn take_out(&self) -> Vec<PictureId> {
        self.take_out
            .iter()
            .map(|p| PictureId {
                picture_type: PictureType::from_u8(p.picture_type),
                hash: p.hash.clone(),
            })
            .collect()
    }

    /// Reads the stored pictures, checking that they are still what was saved.
    pub(crate) fn put_back(&self, dir: &Path) -> Result<Vec<Picture>> {
        self.put_back
            .iter()
            .map(|p| {
                let bytes = fs::read(dir.join(&p.hash))
                    .ok()
                    .filter(|bytes| hash(bytes) == p.hash)
                    .ok_or_else(|| {
                        Error::CoverWrite("the saved cover is missing or damaged".to_owned())
                    })?;
                let mut picture =
                    Picture::unchecked(bytes).pic_type(PictureType::from_u8(p.picture_type));
                if let Some(mime) = &p.mime {
                    picture = picture.mime_type(MimeType::from_str(mime));
                }
                if let Some(description) = &p.description {
                    picture = picture.description(description.clone());
                }
                Ok(picture.build())
            })
            .collect()
    }
}

impl Library {
    /// How many days previous covers are kept.
    pub fn previous_cover_days(&self) -> Result<u32> {
        // A value that makes no sense must not delete covers early, so it means the default.
        Ok(self
            .get_setting(DAYS_KEY)?
            .and_then(|v| v.parse().ok())
            .filter(|days| (1..=MAX_PREVIOUS_COVER_DAYS).contains(days))
            .unwrap_or(DEFAULT_PREVIOUS_COVER_DAYS))
    }

    /// Changes how many days previous covers are kept. Nothing is deleted before the next
    /// [`delete_expired_previous_covers`].
    pub fn set_previous_cover_days(&mut self, days: u32) -> Result<()> {
        let days = days.clamp(1, MAX_PREVIOUS_COVER_DAYS);
        self.set_setting(DAYS_KEY, &days.to_string())
    }

    /// Lists every previous cover.
    pub fn previous_covers(&self) -> Result<PreviousCovers> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.id, t.id, p.path, p.title, COALESCE(t.artist, p.artist),
                    COALESCE(t.album, p.album), p.changed_at, p.cover_id, p.embedded_after,
                    (SELECT COALESCE(SUM(size), 0) FROM previous_cover_pictures
                     WHERE previous_id = p.id AND put_back = 1)
             FROM previous_covers p LEFT JOIN tracks t ON t.path = p.path
             ORDER BY p.changed_at DESC, p.id DESC",
        )?;
        let items = stmt
            .query_map([], |row| {
                let path = PathBuf::from(row.get::<_, String>(2)?);
                Ok(PreviousCover {
                    id: PreviousCoverId(row.get(0)?),
                    track: row.get::<_, Option<i64>>(1)?.map(TrackId),
                    title: entry_title(&path, &row.get::<_, String>(3)?),
                    path,
                    artist: row.get(4)?,
                    album: row.get(5)?,
                    changed_at: row.get(6)?,
                    cover: row.get::<_, Option<String>>(7)?.map(CoverId),
                    embedded_after: row.get(8)?,
                    stored_bytes: u64::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let total: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(size), 0) FROM
                 (SELECT DISTINCT hash, size FROM previous_cover_pictures WHERE put_back = 1)",
            [],
            |row| row.get(0),
        )?;
        Ok(PreviousCovers {
            items,
            total_bytes: u64::try_from(total).unwrap_or(0),
        })
    }

    /// The previous cover of one song, if there is one.
    pub fn previous_cover(&self, track: TrackId) -> Result<Option<PreviousCover>> {
        Ok(self
            .previous_covers()?
            .items
            .into_iter()
            .find(|p| p.track == Some(track)))
    }

    pub(crate) fn previous_record_at(&self, path: &Path) -> Result<Option<SavedRecord>> {
        let id = self
            .conn
            .query_row(
                "SELECT id FROM previous_covers WHERE path = ?1",
                params![path_to_str(path)?],
                |row| row.get(0),
            )
            .optional()?;
        id.map_or(Ok(None), |id| self.previous_record(PreviousCoverId(id)))
    }

    pub(crate) fn previous_record(&self, id: PreviousCoverId) -> Result<Option<SavedRecord>> {
        let record = self
            .conn
            .query_row(
                "SELECT path, title, artist, album, changed_at, cover_id, embedded_after
                 FROM previous_covers WHERE id = ?1",
                params![id.0],
                |row| {
                    Ok(SavedRecord {
                        id,
                        path: row.get(0)?,
                        title: row.get(1)?,
                        artist: row.get(2)?,
                        album: row.get(3)?,
                        changed_at: row.get(4)?,
                        cover: row.get(5)?,
                        embedded_after: row.get(6)?,
                        put_back: Vec::new(),
                        take_out: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut record) = record else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT put_back, hash, size, picture_type, mime, description
             FROM previous_cover_pictures WHERE previous_id = ?1 ORDER BY position",
        )?;
        let mut rows = stmt.query(params![id.0])?;
        while let Some(row) = rows.next()? {
            let picture = SavedPicture {
                hash: row.get(1)?,
                size: row.get(2)?,
                picture_type: row.get(3)?,
                mime: row.get(4)?,
                description: row.get(5)?,
            };
            if row.get(0)? {
                record.put_back.push(picture);
            } else {
                record.take_out.push(picture);
            }
        }
        Ok(Some(record))
    }

    /// Saves the pictures and the record, replacing the song's earlier one. Both are on disk when
    /// this returns, so the song can be changed.
    pub(crate) fn save_previous_cover(
        &mut self,
        dir: &Path,
        record: &UndoRecord<'_>,
    ) -> Result<PreviousCoverId> {
        let path = path_to_str(&record.track.path)?.to_owned();
        // The library normally tolerates losing the last commit in a power cut. Here that would
        // lose the only copy of the old cover, because the song is changed right after.
        self.conn.pragma_update(None, "synchronous", "FULL")?;
        let saved = (|| {
            // Holding the write lock keeps another Wrenn process from clearing the new files as
            // unused before the record that uses them is there.
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            for picture in &record.put_back {
                store_picture(dir, picture.data())?;
            }
            tx.execute("DELETE FROM previous_covers WHERE path = ?1", [&path])?;
            tx.execute(
                "INSERT INTO previous_covers
                     (path, title, artist, album, changed_at, cover_id, embedded_after)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    path,
                    record.track.title,
                    record.track.artist,
                    record.track.album,
                    unix_now(),
                    record.cover.as_ref().map(CoverId::as_str),
                    record.embedded_after,
                ],
            )?;
            let id = PreviousCoverId(tx.last_insert_rowid());
            let put_back: Vec<_> = record
                .put_back
                .iter()
                .map(|p| SavedPicture {
                    hash: hash(p.data()),
                    size: p.data().len() as i64,
                    picture_type: p.pic_type().as_u8(),
                    mime: p.mime_type().map(|m| m.as_str().to_owned()),
                    description: p.description().map(str::to_owned),
                })
                .collect();
            let take_out: Vec<_> = record
                .take_out
                .iter()
                .map(|p| SavedPicture {
                    hash: p.hash.clone(),
                    size: 0,
                    picture_type: p.picture_type.as_u8(),
                    mime: None,
                    description: None,
                })
                .collect();
            insert_pictures(&tx, id, &put_back, &take_out)?;
            tx.commit()?;
            Ok(id)
        })();
        // Only slower if this fails, while an error would hide that the record was saved.
        let _ = self.conn.pragma_update(None, "synchronous", "NORMAL");
        saved
    }

    /// Takes back [`Self::save_previous_cover`] after the song couldn't be changed.
    pub(crate) fn reinstate_previous_cover(
        &mut self,
        dir: &Path,
        failed: PreviousCoverId,
        earlier: Option<&SavedRecord>,
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM previous_covers WHERE id = ?1", [failed.0])?;
        if let Some(r) = earlier {
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO previous_covers
                     (id, path, title, artist, album, changed_at, cover_id, embedded_after)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    r.id.0,
                    r.path,
                    r.title,
                    r.artist,
                    r.album,
                    r.changed_at,
                    r.cover,
                    r.embedded_after,
                ],
            )?;
            if inserted > 0 {
                insert_pictures(&tx, r.id, &r.put_back, &r.take_out)?;
            }
        }
        delete_unused_files(&tx, dir)?;
        tx.commit()?;
        Ok(())
    }

    /// Runs `delete` and then deletes the picture files no record needs anymore. The caller holds
    /// [`lock_covers`].
    pub(crate) fn clean_previous_covers(
        &mut self,
        dir: &Path,
        delete: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<usize>,
    ) -> Result<usize> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let deleted = delete(&tx)?;
        delete_unused_files(&tx, dir)?;
        tx.commit()?;
        Ok(deleted)
    }
}

fn insert_pictures(
    tx: &Transaction<'_>,
    id: PreviousCoverId,
    put_back: &[SavedPicture],
    take_out: &[SavedPicture],
) -> Result<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO previous_cover_pictures
             (previous_id, put_back, position, hash, size, picture_type, mime, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (role, pictures) in [(true, put_back), (false, take_out)] {
        for (position, p) in pictures.iter().enumerate() {
            stmt.execute(params![
                id.0,
                role,
                position as i64,
                p.hash,
                p.size,
                p.picture_type,
                p.mime,
                p.description,
            ])?;
        }
    }
    Ok(())
}

/// Writes `bytes` to a file named by their hash and makes sure they reach the disk.
fn store_picture(dir: &Path, bytes: &[u8]) -> Result<()> {
    let name = hash(bytes);
    let dest = dir.join(&name);
    if fs::read(&dest).is_ok_and(|stored| stored == bytes) {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{TEMP_PREFIX}{name}"));
    let written = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, &dest)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written?;
    // The new name reaches the disk with the directory. Not all filesystems support this.
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn delete_unused_files(tx: &Transaction<'_>, dir: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        // Nothing was ever saved.
        return Ok(());
    };
    let used: HashSet<String> = tx
        .prepare_cached("SELECT DISTINCT hash FROM previous_cover_pictures WHERE put_back = 1")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // Leave anything Wrenn didn't put here alone.
        let is_picture = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
        if (is_picture && !used.contains(name)) || name.starts_with(TEMP_PREFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Deletes one previous cover. Does nothing if it's already gone.
pub fn delete_previous_cover(
    lib: &mut Library,
    paths: &DataPaths,
    id: PreviousCoverId,
) -> Result<()> {
    let _lock = lock_covers(paths)?;
    lib.clean_previous_covers(&paths.previous_covers_dir, |tx| {
        tx.execute("DELETE FROM previous_covers WHERE id = ?1", [id.0])
    })?;
    Ok(())
}

/// Deletes every previous cover that has stored pictures, and returns how many there were.
/// Songs that had no cover of their own keep their record, which holds no picture.
pub fn delete_all_previous_covers(lib: &mut Library, paths: &DataPaths) -> Result<usize> {
    let _lock = lock_covers(paths)?;
    lib.clean_previous_covers(&paths.previous_covers_dir, |tx| {
        tx.execute(
            "DELETE FROM previous_covers WHERE id IN
                 (SELECT previous_id FROM previous_cover_pictures WHERE put_back = 1)",
            [],
        )
    })
}

/// Deletes the previous covers that were kept for the chosen number of days, given the current
/// time in Unix seconds, and returns how many there were.
pub fn delete_expired_previous_covers(
    lib: &mut Library,
    paths: &DataPaths,
    now: i64,
) -> Result<usize> {
    let _lock = lock_covers(paths)?;
    let keep_secs = i64::from(lib.previous_cover_days()?) * DAY_SECS;
    lib.clean_previous_covers(&paths.previous_covers_dir, |tx| {
        tx.execute(
            "DELETE FROM previous_covers WHERE changed_at <= ?1",
            [now.saturating_sub(keep_secs)],
        )
    })
}

/// Makes the thumbnails of previous covers again if the thumbnail cache was cleared.
pub fn ensure_previous_cover_thumbnails(covers: &PreviousCovers, paths: &DataPaths) {
    let missing: HashMap<&CoverId, &PreviousCover> = covers
        .items
        .iter()
        .filter_map(|p| Some((p.cover.as_ref()?, p)))
        .filter(|(id, _)| !paths.covers_dir.join(format!("{id}.jpg")).is_file())
        .collect();
    if missing.is_empty() || fs::create_dir_all(&paths.covers_dir).is_err() {
        return;
    }
    let cache = SharedCoverCache::new(&paths.covers_dir);
    for (id, previous) in missing {
        // Thumbnails are named by the hash of the full picture, and so are the stored ones. A
        // cover that isn't stored was the folder's image.
        if let Ok(bytes) = fs::read(paths.previous_covers_dir.join(id.as_str())) {
            cache.store_bytes(&bytes);
        } else if let Some(dir) = previous.path.parent() {
            cache.folder_cover(dir);
        }
    }
}
