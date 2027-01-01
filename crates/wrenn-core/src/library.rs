//! SQLite-backed music library store.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::error::{Error, Result};
use crate::model::{
    Album, AlbumId, Artist, CoverId, CoverInfo, FileState, NewPlaylistEntry, NewTrack, Playlist,
    PlaylistEntry, PlaylistId, Track, TrackId, entry_title, file_title,
};
use crate::playlist_format::{LibraryMatcher, WrennTrack, compute_relative_path};
use crate::previous_covers;

const MUSIC_FOLDERS_KEY: &str = "music_folders";

const MIGRATION_V1: &str = r#"
CREATE TABLE covers (
    id TEXT PRIMARY KEY,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL
);

CREATE TABLE albums (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    album_artist TEXT NOT NULL,
    UNIQUE(title, album_artist)
);

CREATE TABLE tracks (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT NOT NULL,
    album_artist TEXT NOT NULL,
    album_id INTEGER NOT NULL REFERENCES albums(id),
    track_no INTEGER,
    disc_no INTEGER,
    year INTEGER,
    genre TEXT,
    duration_ms INTEGER NOT NULL,
    file_size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    cover_id TEXT REFERENCES covers(id) ON DELETE SET NULL
);

CREATE INDEX idx_tracks_album_id ON tracks(album_id);
CREATE INDEX idx_tracks_artist ON tracks(artist);
CREATE INDEX idx_tracks_album_artist ON tracks(album_artist);

CREATE TABLE playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlist_entries (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
    path TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, position)
);

CREATE INDEX idx_playlist_entries_track_id ON playlist_entries(track_id);
CREATE INDEX idx_playlist_entries_path ON playlist_entries(path);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const MIGRATION_V2: &str = r#"
ALTER TABLE tracks ADD COLUMN mbid TEXT;
CREATE INDEX idx_tracks_mbid ON tracks(mbid);
"#;

/// Keyed by path and not tied to `tracks`, so a song's volume is still there after its folder was
/// removed and added again, or its drive was unplugged during a scan.
const MIGRATION_V4: &str = r#"
CREATE TABLE song_volumes (
    path TEXT PRIMARY KEY,
    volume INTEGER NOT NULL
) WITHOUT ROWID;
"#;

/// How loud a song is along the way. `mtime` is that of the file that was measured, so a changed file
/// is measured again.
const MIGRATION_V5: &str = r#"
CREATE TABLE loudness (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    mtime INTEGER NOT NULL,
    parts BLOB NOT NULL
);
"#;

/// Ordered list of SQLite schema migrations. The 1-based index matches `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[
    MIGRATION_V1,
    MIGRATION_V2,
    previous_covers::MIGRATION,
    MIGRATION_V4,
    MIGRATION_V5,
];

/// Persistent SQLite library holding tracks, albums, covers, playlists, and settings.
pub struct Library {
    pub(crate) conn: Connection,
}

impl Library {
    /// Opens or creates a SQLite library database at `path`, running any pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Runs `read` without creating, upgrading or locking the database, for the few settings that
    /// must be known before the window opens. `None` if the database can't be opened.
    pub fn peek<T>(path: impl AsRef<Path>, read: impl FnOnce(&Library) -> T) -> Option<T> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        conn.busy_timeout(Duration::from_millis(50)).ok()?;
        Some(read(&Library { conn }))
    }

    /// Opens an in-memory SQLite library database, primarily for tests.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;",
        )?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    /// Returns the current `PRAGMA user_version` of the database.
    pub fn schema_version(&self) -> Result<u32> {
        let version: u32 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    /// Records a cover thumbnail in the `covers` table if it does not already exist.
    pub fn upsert_cover(&mut self, cover: &CoverInfo) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO covers (id, width, height) VALUES (?1, ?2, ?3)",
            params![
                cover.id.as_str(),
                i64::from(cover.width),
                i64::from(cover.height)
            ],
        )?;
        Ok(())
    }

    /// Upserts a batch of tracks in a single transaction, returning their stable [`TrackId`]s
    /// in the same order as the input slice.
    ///
    /// Existing tracks with matching paths keep their [`TrackId`]. Unlinked playlist entries
    /// matching an upserted track's path are re-linked automatically.
    pub fn upsert_tracks(&mut self, tracks: &[NewTrack]) -> Result<Vec<TrackId>> {
        self.upsert_covers_and_tracks(&[], tracks)
    }

    /// Upserts covers and tracks together in a single transaction, then relinks any unlinked
    /// playlist entries.
    pub fn upsert_covers_and_tracks(
        &mut self,
        covers: &[CoverInfo],
        tracks: &[NewTrack],
    ) -> Result<Vec<TrackId>> {
        if covers.is_empty() && tracks.is_empty() {
            return Ok(Vec::new());
        }

        let tx = self.conn.transaction()?;
        let ids = upsert_covers_and_tracks_in_tx(&tx, covers, tracks)?;
        if !tracks.is_empty() {
            // Updating an existing track's album may leave its previous album empty.
            tx.execute(
                "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks)",
                [],
            )?;
            relink_missing_entries_in_tx(&tx, &HashMap::new())?;
        }

        tx.commit()?;
        Ok(ids)
    }

    /// Commits a scan's upserts, missing-file removals (under `accessible_roots` while never
    /// deleting tracks under any `skipped_roots`), and playlist entry relinking in a single SQLite
    /// transaction.
    ///
    /// Running relinking *after* both upserts and removals in the same transaction ensures files
    /// that were moved or renamed inside a music folder keep their playlist entries linked instead
    /// of being left `MISSING`.
    pub fn commit_scan(
        &mut self,
        covers: &[CoverInfo],
        tracks: &[NewTrack],
        accessible_roots: &[&Path],
        skipped_roots: &[PathBuf],
        existing_paths: &HashSet<PathBuf>,
    ) -> Result<(Vec<TrackId>, usize)> {
        let to_remove =
            self.find_missing_tracks_with_mbid(accessible_roots, skipped_roots, existing_paths)?;

        if covers.is_empty() && tracks.is_empty() && to_remove.is_empty() {
            return Ok((Vec::new(), 0));
        }

        let tx = self.conn.transaction()?;

        // Capture MBIDs for playlist entries currently pointing at tracks about to be deleted so
        // moved/renamed & retagged files with matching MBIDs still relink in step 3.
        let mut entry_mbids: HashMap<(i64, i64), String> = HashMap::new();
        let removed_mbids: HashMap<i64, &str> = to_remove
            .iter()
            .filter_map(|(id, mbid)| mbid.as_deref().map(|m| (*id, m)))
            .collect();
        if !removed_mbids.is_empty() {
            let mut stmt = tx.prepare_cached(
                "SELECT playlist_id, position, track_id
                 FROM playlist_entries
                 WHERE track_id IS NOT NULL",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let pl_id: i64 = row.get(0)?;
                let pos: i64 = row.get(1)?;
                let tid: i64 = row.get(2)?;
                if let Some(&mbid) = removed_mbids.get(&tid) {
                    entry_mbids.insert((pl_id, pos), mbid.to_owned());
                }
            }
        }

        let ids = upsert_covers_and_tracks_in_tx(&tx, covers, tracks)?;

        if !to_remove.is_empty() {
            let mut delete_track = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
            for (id, _) in &to_remove {
                delete_track.execute(params![id])?;
            }
        }

        if !tracks.is_empty() || !to_remove.is_empty() {
            tx.execute(
                "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks)",
                [],
            )?;
            relink_missing_entries_in_tx(&tx, &entry_mbids)?;
        }

        tx.commit()?;
        Ok((ids, to_remove.len()))
    }

    fn find_missing_tracks_with_mbid(
        &self,
        accessible_roots: &[&Path],
        skipped_roots: &[PathBuf],
        existing_paths: &HashSet<PathBuf>,
    ) -> Result<Vec<(i64, Option<String>)>> {
        if accessible_roots.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, path, mbid FROM tracks")?;
        let mut rows = stmt.query([])?;
        let mut removed = Vec::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let path_str: String = row.get(1)?;
            let path = Path::new(&path_str);
            let under_accessible = accessible_roots.iter().any(|root| path.starts_with(root));
            let under_skipped = skipped_roots.iter().any(|root| path.starts_with(root));
            if under_accessible && !under_skipped && !existing_paths.contains(path) {
                let mbid: Option<String> = row.get(2)?;
                removed.push((id, mbid));
            }
        }
        Ok(removed)
    }

    /// Returns a map from path to cached `(file_size, mtime)` for all tracks stored under `root`.
    pub fn track_states_under(&self, root: &Path) -> Result<HashMap<PathBuf, FileState>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT path, file_size, mtime FROM tracks")?;
        let mut rows = stmt.query([])?;
        let mut map = HashMap::new();
        while let Some(row) = rows.next()? {
            let path_str: String = row.get(0)?;
            let path = PathBuf::from(path_str);
            if path.starts_with(root) {
                let file_size = i64_to_u64(row.get(1)?);
                let mtime: i64 = row.get(2)?;
                map.insert(path, FileState { file_size, mtime });
            }
        }
        Ok(map)
    }

    /// Removes tracks stored under `root` whose paths are absent from `existing_paths`.
    ///
    /// Returns the number of removed tracks. Playlist entries referencing removed tracks keep
    /// their stored metadata with `track_id` cleared to `None`.
    pub fn remove_missing_under(
        &mut self,
        root: &Path,
        existing_paths: &HashSet<PathBuf>,
    ) -> Result<usize> {
        self.remove_missing_under_excluding(root, existing_paths, &[])
    }

    /// Removes tracks stored under `root` whose paths are absent from `existing_paths`, while
    /// never removing tracks stored under any directory in `excluded_roots` (for example, an
    /// unmounted nested music folder).
    pub fn remove_missing_under_excluding(
        &mut self,
        root: &Path,
        existing_paths: &HashSet<PathBuf>,
        excluded_roots: &[PathBuf],
    ) -> Result<usize> {
        let to_remove =
            self.find_missing_tracks_with_mbid(&[root], excluded_roots, existing_paths)?;
        if to_remove.is_empty() {
            return Ok(0);
        }

        let tx = self.conn.transaction()?;
        {
            let mut delete_track = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
            for (id, _) in &to_remove {
                delete_track.execute(params![id])?;
            }
        }
        tx.execute(
            "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks)",
            [],
        )?;
        tx.commit()?;
        Ok(to_remove.len())
    }

    /// Returns all tracks in the library in a single query.
    ///
    /// Ordered by album artist, album, disc number, track number, title, and id.
    pub fn all_tracks(&self) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, path, title, artist, album, album_artist,
                    track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
             FROM tracks
             ORDER BY album_artist COLLATE NOCASE,
                      album COLLATE NOCASE,
                      COALESCE(disc_no, 0),
                      COALESCE(track_no, 0),
                      title COLLATE NOCASE,
                      id",
        )?;
        let rows = stmt.query_map([], track_from_row)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row?);
        }
        Ok(tracks)
    }

    /// Looks up a single track by its [`TrackId`].
    pub fn track(&self, id: TrackId) -> Result<Option<Track>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, path, title, artist, album, album_artist,
                    track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
             FROM tracks
             WHERE id = ?1",
        )?;
        Ok(stmt.query_row(params![id.0], track_from_row).optional()?)
    }

    /// Returns all albums with aggregated year, track count, total duration, and cover.
    ///
    /// When an album's tracks have different covers, the most common one represents the album.
    pub fn albums(&self) -> Result<Vec<Album>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT a.id, a.title, a.album_artist,
                    MIN(t.year),
                    COUNT(t.id),
                    TOTAL(t.duration_ms),
                    (SELECT c.cover_id
                     FROM tracks c
                     WHERE c.album_id = a.id AND c.cover_id IS NOT NULL
                     GROUP BY c.cover_id
                     ORDER BY COUNT(*) DESC, MIN(c.id)
                     LIMIT 1)
             FROM albums a
             JOIN tracks t ON t.album_id = a.id
             GROUP BY a.id, a.title, a.album_artist
             ORDER BY a.title COLLATE NOCASE, a.album_artist COLLATE NOCASE, a.id",
        )?;
        let rows = stmt.query_map([], |row| {
            let cover: Option<String> = row.get(6)?;
            let total_ms: f64 = row.get(5)?;
            Ok(Album {
                id: AlbumId(row.get(0)?),
                title: row.get(1)?,
                album_artist: row.get(2)?,
                year: row.get(3)?,
                track_count: i64_to_u32(row.get(4)?),
                total_duration_ms: f64_to_u64_saturating(total_ms),
                cover: cover.map(CoverId),
            })
        })?;
        let mut albums = Vec::new();
        for row in rows {
            albums.push(row?);
        }
        Ok(albums)
    }

    /// Returns all artists with their distinct album count and track count.
    pub fn artists(&self) -> Result<Vec<Artist>> {
        // Unary `+artist` avoids scanning the non-covering `idx_tracks_artist` index (which
        // otherwise causes one random table lookup per track to fetch `album_id`).
        let mut stmt = self.conn.prepare_cached(
            "SELECT artist, COUNT(DISTINCT album_id), COUNT(*)
             FROM tracks
             GROUP BY +artist
             ORDER BY artist COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Artist {
                name: row.get(0)?,
                album_count: i64_to_u32(row.get(1)?),
                track_count: i64_to_u32(row.get(2)?),
            })
        })?;
        let mut artists = Vec::new();
        for row in rows {
            artists.push(row?);
        }
        Ok(artists)
    }

    /// Returns all tracks belonging to `album_id`, ordered by disc number, track number, and title.
    pub fn tracks_of_album(&self, album_id: AlbumId) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, path, title, artist, album, album_artist,
                    track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
             FROM tracks
             WHERE album_id = ?1
             ORDER BY COALESCE(disc_no, 0),
                      COALESCE(track_no, 0),
                      title COLLATE NOCASE,
                      id",
        )?;
        let rows = stmt.query_map(params![album_id.0], track_from_row)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row?);
        }
        Ok(tracks)
    }

    /// Returns all tracks whose `artist` matches `artist`, ordered by album, disc, and track number.
    pub fn tracks_of_artist(&self, artist: &str) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, path, title, artist, album, album_artist,
                    track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
             FROM tracks
             WHERE artist = ?1
             ORDER BY album COLLATE NOCASE,
                      COALESCE(disc_no, 0),
                      COALESCE(track_no, 0),
                      title COLLATE NOCASE,
                      id",
        )?;
        let rows = stmt.query_map(params![artist], track_from_row)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row?);
        }
        Ok(tracks)
    }

    /// Creates a new empty playlist with the given `name`.
    pub fn create_playlist(&mut self, name: &str) -> Result<Playlist> {
        let now = unix_now_secs();
        let id: i64 = self.conn.query_row(
            "INSERT INTO playlists (name, created_at, updated_at)
             VALUES (?1, ?2, ?3)
             RETURNING id",
            params![name, now, now],
            |row| row.get(0),
        )?;
        Ok(Playlist {
            id: PlaylistId(id),
            name: name.to_owned(),
            created_at: now,
            updated_at: now,
            track_count: 0,
        })
    }

    /// Renames an existing playlist.
    pub fn rename_playlist(&mut self, id: PlaylistId, new_name: &str) -> Result<()> {
        let now = unix_now_secs();
        let updated = self.conn.execute(
            "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_name, now, id.0],
        )?;
        if updated == 0 {
            return Err(Error::PlaylistNotFound(id));
        }
        Ok(())
    }

    /// Deletes a playlist and all of its entries.
    pub fn delete_playlist(&mut self, id: PlaylistId) -> Result<()> {
        let deleted = self
            .conn
            .execute("DELETE FROM playlists WHERE id = ?1", params![id.0])?;
        if deleted == 0 {
            return Err(Error::PlaylistNotFound(id));
        }
        Ok(())
    }

    /// Lists all playlists ordered by name.
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.id, p.name, p.created_at, p.updated_at, COUNT(e.position)
             FROM playlists p
             LEFT JOIN playlist_entries e ON e.playlist_id = p.id
             GROUP BY p.id, p.name, p.created_at, p.updated_at
             ORDER BY p.name COLLATE NOCASE, p.id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Playlist {
                id: PlaylistId(row.get(0)?),
                name: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                track_count: i64_to_u32(row.get(4)?),
            })
        })?;
        let mut playlists = Vec::new();
        for row in rows {
            playlists.push(row?);
        }
        Ok(playlists)
    }

    /// Returns all entries of a playlist in position order.
    pub fn playlist_entries(&self, id: PlaylistId) -> Result<Vec<PlaylistEntry>> {
        ensure_playlist_exists(&self.conn, id)?;
        load_playlist_entries(&self.conn, id)
    }

    /// Replaces all entries of a playlist in a single transaction.
    pub fn set_playlist_entries(
        &mut self,
        id: PlaylistId,
        entries: &[NewPlaylistEntry],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        ensure_playlist_exists(&tx, id)?;
        write_playlist_entries(&tx, id, entries)?;
        touch_playlist(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Appends entries to the end of a playlist in a single transaction.
    pub fn append_playlist_entries(
        &mut self,
        id: PlaylistId,
        entries: &[NewPlaylistEntry],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        ensure_playlist_exists(&tx, id)?;
        if !entries.is_empty() {
            let next_pos: i64 = tx.query_row(
                "SELECT COALESCE(MAX(position) + 1, 0)
                 FROM playlist_entries
                 WHERE playlist_id = ?1",
                params![id.0],
                |row| row.get(0),
            )?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO playlist_entries
                     (playlist_id, position, track_id, path, title, artist, album, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (offset, entry) in entries.iter().enumerate() {
                let path_str = path_to_str(&entry.path)?;
                let pos = next_pos + i64::try_from(offset).unwrap_or(i64::MAX);
                insert.execute(params![
                    id.0,
                    pos,
                    entry.track_id.map(|t| t.0),
                    path_str,
                    &entry.title,
                    &entry.artist,
                    &entry.album,
                    u64_to_i64(entry.duration_ms),
                ])?;
            }
            touch_playlist(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Removes the entry at `position` from a playlist and compacts remaining positions.
    pub fn remove_playlist_entry(&mut self, id: PlaylistId, position: usize) -> Result<()> {
        let tx = self.conn.transaction()?;
        ensure_playlist_exists(&tx, id)?;
        let mut entries = load_playlist_entries_as_new(&tx, id)?;
        if position >= entries.len() {
            return Err(Error::IndexOutOfBounds {
                index: position,
                len: entries.len(),
            });
        }
        entries.remove(position);
        write_playlist_entries(&tx, id, &entries)?;
        touch_playlist(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Moves a playlist entry from index `from` to index `to` and renumbers positions.
    pub fn move_playlist_entry(&mut self, id: PlaylistId, from: usize, to: usize) -> Result<()> {
        let tx = self.conn.transaction()?;
        ensure_playlist_exists(&tx, id)?;
        let mut entries = load_playlist_entries_as_new(&tx, id)?;
        let len = entries.len();
        if from >= len {
            return Err(Error::IndexOutOfBounds { index: from, len });
        }
        if to >= len {
            return Err(Error::IndexOutOfBounds { index: to, len });
        }
        if from != to {
            let item = entries.remove(from);
            entries.insert(to, item);
            write_playlist_entries(&tx, id, &entries)?;
            touch_playlist(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Reads an arbitrary setting value by `key`.
    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
        Ok(stmt.query_row(params![key], |row| row.get(0)).optional()?)
    }

    /// Writes an arbitrary setting value by `key`.
    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Returns the volume (`0..=100`) of every song that has its own.
    pub fn song_volumes(&self) -> Result<HashMap<PathBuf, u8>> {
        let mut stmt = self.conn.prepare("SELECT path, volume FROM song_volumes")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut volumes = HashMap::new();
        for row in rows {
            let (path, volume) = row?;
            volumes.insert(PathBuf::from(path), volume.clamp(0, 100) as u8);
        }
        Ok(volumes)
    }

    /// Gives the song at `path` its own volume, or takes it away again.
    pub fn set_song_volume(&mut self, path: &Path, volume: Option<u8>) -> Result<()> {
        let path = path_to_str(path)?;
        match volume {
            Some(volume) => self.conn.execute(
                "INSERT INTO song_volumes (path, volume) VALUES (?1, ?2)
                 ON CONFLICT(path) DO UPDATE SET volume = excluded.volume",
                params![path, volume.min(100)],
            )?,
            None => self
                .conn
                .execute("DELETE FROM song_volumes WHERE path = ?1", params![path])?,
        };
        Ok(())
    }

    /// How loud each part of a song is, if its file was measured and hasn't changed since.
    pub fn loudness(&self, track: TrackId) -> Result<Option<Vec<u8>>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT loudness.parts FROM loudness
             JOIN tracks ON tracks.id = loudness.track_id AND tracks.mtime = loudness.mtime
             WHERE loudness.track_id = ?1",
        )?;
        Ok(stmt
            .query_row(params![track.0], |row| row.get(0))
            .optional()?)
    }

    /// Remembers how loud each part of a song is. Does nothing if the song is gone.
    pub fn set_loudness(&mut self, track: TrackId, parts: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO loudness (track_id, mtime, parts)
             SELECT id, mtime, ?2 FROM tracks WHERE id = ?1",
            params![track.0, parts],
        )?;
        Ok(())
    }

    /// Returns the configured list of music folders.
    pub fn music_folders(&self) -> Result<Vec<PathBuf>> {
        let Some(raw) = self.get_setting(MUSIC_FOLDERS_KEY)? else {
            return Ok(Vec::new());
        };
        let strings: Vec<String> =
            serde_json::from_str(&raw).map_err(|err| Error::InvalidSetting {
                key: MUSIC_FOLDERS_KEY.to_owned(),
                reason: err.to_string(),
            })?;
        Ok(strings.into_iter().map(PathBuf::from).collect())
    }

    /// Replaces the configured list of music folders.
    pub fn set_music_folders(&mut self, folders: &[PathBuf]) -> Result<()> {
        let mut strings = Vec::with_capacity(folders.len());
        for folder in folders {
            strings.push(path_to_str(folder)?.to_owned());
        }
        let encoded = serde_json::to_string(&strings).map_err(|err| Error::InvalidSetting {
            key: MUSIC_FOLDERS_KEY.to_owned(),
            reason: err.to_string(),
        })?;
        self.set_setting(MUSIC_FOLDERS_KEY, &encoded)
    }

    /// Adds `root` to the configured music folders if it is not already present.
    ///
    /// Returns `true` if the folder was newly added, or `false` if it was already configured.
    pub fn add_folder(&mut self, root: &Path) -> Result<bool> {
        let mut folders = self.music_folders()?;
        if folders.iter().any(|existing| existing == root) {
            return Ok(false);
        }
        folders.push(root.to_path_buf());
        self.set_music_folders(&folders)?;
        Ok(true)
    }

    /// Removes `root` from the configured music folders and deletes tracks stored under `root`
    /// that are not covered by any remaining configured folder.
    ///
    /// Returns the number of removed tracks. Playlist entries referencing removed tracks keep
    /// their stored metadata with `track_id` cleared to `None`.
    pub fn remove_folder(&mut self, root: &Path) -> Result<usize> {
        let mut folders = self.music_folders()?;
        folders.retain(|existing| existing != root);

        let mut folder_strings = Vec::with_capacity(folders.len());
        for folder in &folders {
            folder_strings.push(path_to_str(folder)?.to_owned());
        }
        let encoded =
            serde_json::to_string(&folder_strings).map_err(|err| Error::InvalidSetting {
                key: MUSIC_FOLDERS_KEY.to_owned(),
                reason: err.to_string(),
            })?;

        let to_remove: Vec<i64> = {
            let mut stmt = self.conn.prepare_cached("SELECT id, path FROM tracks")?;
            let mut rows = stmt.query([])?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let path_str: String = row.get(1)?;
                let path = Path::new(&path_str);
                if path.starts_with(root) && !folders.iter().any(|kept| path.starts_with(kept)) {
                    ids.push(id);
                }
            }
            ids
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![MUSIC_FOLDERS_KEY, encoded],
        )?;
        if !to_remove.is_empty() {
            {
                let mut delete_track = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
                for id in &to_remove {
                    delete_track.execute(params![id])?;
                }
            }
            tx.execute(
                "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(to_remove.len())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let supported = MIGRATIONS.len() as u32;
    if version > supported {
        return Err(Error::UnsupportedSchemaVersion {
            found: version,
            supported,
        });
    }
    for (idx, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let next_version = (idx + 1) as u32;
        tx.pragma_update(None, "user_version", next_version)?;
        tx.commit()?;
    }
    Ok(())
}

fn track_from_row(row: &Row<'_>) -> rusqlite::Result<Track> {
    let path: String = row.get(1)?;
    let track_no: Option<i64> = row.get(6)?;
    let disc_no: Option<i64> = row.get(7)?;
    let cover: Option<String> = row.get(13)?;
    let mbid: Option<String> = row.get(14)?;

    Ok(Track {
        id: TrackId(row.get(0)?),
        title: file_title(Path::new(&path)),
        path: PathBuf::from(path),
        tag_title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        album_artist: row.get(5)?,
        track_no: track_no.and_then(|v| u32::try_from(v).ok()),
        disc_no: disc_no.and_then(|v| u32::try_from(v).ok()),
        year: row.get(8)?,
        genre: row.get(9)?,
        duration_ms: i64_to_u64(row.get(10)?),
        file_size: i64_to_u64(row.get(11)?),
        mtime: row.get(12)?,
        cover: cover.map(CoverId),
        mbid,
    })
}

fn upsert_covers_and_tracks_in_tx(
    conn: &Connection,
    covers: &[CoverInfo],
    tracks: &[NewTrack],
) -> Result<Vec<TrackId>> {
    if !covers.is_empty() {
        let mut insert_cover = conn.prepare_cached(
            "INSERT OR IGNORE INTO covers (id, width, height) VALUES (?1, ?2, ?3)",
        )?;
        for cover in covers {
            insert_cover.execute(params![
                cover.id.as_str(),
                i64::from(cover.width),
                i64::from(cover.height),
            ])?;
        }
    }

    let mut ids = Vec::with_capacity(tracks.len());
    if tracks.is_empty() {
        return Ok(ids);
    }

    let mut album_cache: HashMap<(String, String), i64> = HashMap::new();
    let mut insert_album = conn.prepare_cached(
        "INSERT INTO albums (title, album_artist)
         VALUES (?1, ?2)
         ON CONFLICT(title, album_artist) DO NOTHING",
    )?;
    let mut select_album =
        conn.prepare_cached("SELECT id FROM albums WHERE title = ?1 AND album_artist = ?2")?;
    let mut upsert_track = conn.prepare_cached(
        "INSERT INTO tracks (
             path, title, artist, album, album_artist, album_id,
             track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(path) DO UPDATE SET
             title = excluded.title,
             artist = excluded.artist,
             album = excluded.album,
             album_artist = excluded.album_artist,
             album_id = excluded.album_id,
             track_no = excluded.track_no,
             disc_no = excluded.disc_no,
             year = excluded.year,
             genre = excluded.genre,
             duration_ms = excluded.duration_ms,
             file_size = excluded.file_size,
             mtime = excluded.mtime,
             cover_id = excluded.cover_id,
             mbid = excluded.mbid
         RETURNING id",
    )?;

    for track in tracks {
        let path_str = path_to_str(&track.path)?;
        let album_key = (track.album.clone(), track.album_artist.clone());
        let album_id = if let Some(&id) = album_cache.get(&album_key) {
            id
        } else {
            insert_album.execute(params![&track.album, &track.album_artist])?;
            let id: i64 = select_album
                .query_row(params![&track.album, &track.album_artist], |row| row.get(0))?;
            album_cache.insert(album_key, id);
            id
        };

        let duration_ms = u64_to_i64(track.duration_ms);
        let file_size = u64_to_i64(track.file_size);
        let track_id: i64 = upsert_track.query_row(
            params![
                path_str,
                &track.title,
                &track.artist,
                &track.album,
                &track.album_artist,
                album_id,
                track.track_no.map(i64::from),
                track.disc_no.map(i64::from),
                track.year,
                track.genre.as_deref(),
                duration_ms,
                file_size,
                track.mtime,
                track.cover.as_ref().map(CoverId::as_str),
                track.mbid.as_deref(),
            ],
            |row| row.get(0),
        )?;

        ids.push(TrackId(track_id));
    }

    Ok(ids)
}

fn load_all_tracks_in_tx(conn: &Connection) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, path, title, artist, album, album_artist,
                track_no, disc_no, year, genre, duration_ms, file_size, mtime, cover_id, mbid
         FROM tracks
         ORDER BY id",
    )?;
    let rows = stmt.query_map([], track_from_row)?;
    let mut tracks = Vec::new();
    for row in rows {
        tracks.push(row?);
    }
    Ok(tracks)
}

fn load_music_folders_in_tx(conn: &Connection) -> Result<Vec<PathBuf>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![MUSIC_FOLDERS_KEY],
            |row| row.get(0),
        )
        .optional()?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let strings: Vec<String> = serde_json::from_str(&raw).map_err(|err| Error::InvalidSetting {
        key: MUSIC_FOLDERS_KEY.to_owned(),
        reason: err.to_string(),
    })?;
    Ok(strings.into_iter().map(PathBuf::from).collect())
}

fn trailing_two_components(path: &Path) -> Option<String> {
    let normal: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if normal.len() >= 2 {
        let len = normal.len();
        Some(format!("{}/{}", normal[len - 2], normal[len - 1]))
    } else {
        None
    }
}

fn relink_missing_entries_in_tx(
    conn: &Connection,
    entry_mbids: &HashMap<(i64, i64), String>,
) -> Result<()> {
    let missing: Vec<(i64, i64, String, String, String, String, u64)> = {
        let mut stmt = conn.prepare_cached(
            "SELECT playlist_id, position, path, title, artist, album, duration_ms
             FROM playlist_entries
             WHERE track_id IS NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                i64_to_u64(row.get(6)?),
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };
    if missing.is_empty() {
        return Ok(());
    }

    let all_tracks = load_all_tracks_in_tx(conn)?;
    if all_tracks.is_empty() {
        return Ok(());
    }
    let music_folders = load_music_folders_in_tx(conn)?;
    let mut matcher = LibraryMatcher::new(&all_tracks, &music_folders);

    let mut update = conn.prepare_cached(
        "UPDATE playlist_entries
         SET track_id = ?1, path = ?2, title = ?3, artist = ?4, album = ?5, duration_ms = ?6
         WHERE playlist_id = ?7 AND position = ?8 AND track_id IS NULL",
    )?;

    for (pl_id, pos, path_str, title, artist, album, duration_ms) in missing {
        let path = PathBuf::from(&path_str);
        let relative_path =
            compute_relative_path(&path, &music_folders).or_else(|| trailing_two_components(&path));
        let candidate = WrennTrack {
            path: path_str,
            relative_path,
            title,
            artist,
            album,
            album_artist: None,
            track_no: None,
            duration_ms,
            size: None,
            fingerprint: None,
            mbid: entry_mbids.get(&(pl_id, pos)).cloned(),
        };

        if let Some((idx, _)) = matcher.match_wrenn_track(&candidate) {
            let track = &all_tracks[idx];
            let matched_path = path_to_str(&track.path)?;
            update.execute(params![
                track.id.0,
                matched_path,
                &track.tag_title,
                &track.artist,
                &track.album,
                u64_to_i64(track.duration_ms),
                pl_id,
                pos,
            ])?;
        }
    }

    Ok(())
}

fn ensure_playlist_exists(conn: &Connection, id: PlaylistId) -> Result<()> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM playlists WHERE id = ?1",
            params![id.0],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(Error::PlaylistNotFound(id));
    }
    Ok(())
}

fn load_playlist_entries(conn: &Connection, id: PlaylistId) -> Result<Vec<PlaylistEntry>> {
    let mut stmt = conn.prepare_cached(
        "SELECT e.position, e.track_id, COALESCE(t.path, e.path), e.title, e.artist, e.album,
                e.duration_ms
         FROM playlist_entries e LEFT JOIN tracks t ON t.id = e.track_id
         WHERE e.playlist_id = ?1
         ORDER BY e.position",
    )?;
    let rows = stmt.query_map(params![id.0], |row| {
        let track_id: Option<i64> = row.get(1)?;
        let path = PathBuf::from(row.get::<_, String>(2)?);
        let tag_title: String = row.get(3)?;
        Ok(PlaylistEntry {
            position: i64_to_u32(row.get(0)?),
            track_id: track_id.map(TrackId),
            title: entry_title(&path, &tag_title),
            path,
            tag_title,
            artist: row.get(4)?,
            album: row.get(5)?,
            duration_ms: i64_to_u64(row.get(6)?),
        })
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }
    Ok(entries)
}

fn load_playlist_entries_as_new(
    conn: &Connection,
    id: PlaylistId,
) -> Result<Vec<NewPlaylistEntry>> {
    Ok(load_playlist_entries(conn, id)?
        .into_iter()
        .map(|e| NewPlaylistEntry {
            track_id: e.track_id,
            path: e.path,
            title: e.tag_title,
            artist: e.artist,
            album: e.album,
            duration_ms: e.duration_ms,
        })
        .collect())
}

fn write_playlist_entries(
    conn: &Connection,
    id: PlaylistId,
    entries: &[NewPlaylistEntry],
) -> Result<()> {
    conn.execute(
        "DELETE FROM playlist_entries WHERE playlist_id = ?1",
        params![id.0],
    )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO playlist_entries
             (playlist_id, position, track_id, path, title, artist, album, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (pos, entry) in entries.iter().enumerate() {
        let path_str = path_to_str(&entry.path)?;
        insert.execute(params![
            id.0,
            i64::try_from(pos).unwrap_or(i64::MAX),
            entry.track_id.map(|t| t.0),
            path_str,
            &entry.title,
            &entry.artist,
            &entry.album,
            u64_to_i64(entry.duration_ms),
        ])?;
    }
    Ok(())
}

fn touch_playlist(conn: &Connection, id: PlaylistId) -> Result<()> {
    conn.execute(
        "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
        params![unix_now_secs(), id.0],
    )?;
    Ok(())
}

pub(crate) fn path_to_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::InvalidPath(path.to_path_buf()))
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64_to_i64(d.as_secs()))
        .unwrap_or(0)
}

fn u64_to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn i64_to_u64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

fn i64_to_u32(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

fn f64_to_u64_saturating(v: f64) -> u64 {
    if !v.is_finite() || v <= 0.0 {
        0
    } else if v >= u64::MAX as f64 {
        u64::MAX
    } else {
        v as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(path: &str, title: &str, artist: &str, album: &str) -> NewTrack {
        NewTrack {
            path: PathBuf::from(path),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            album_artist: artist.to_owned(),
            track_no: Some(1),
            disc_no: Some(1),
            year: Some(2024),
            genre: Some("Indie".to_owned()),
            duration_ms: 180_000,
            file_size: 4096,
            mtime: 1_700_000_000_000_000_000,
            cover: None,
            mbid: None,
        }
    }

    #[test]
    fn opens_and_migrates_in_memory() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.schema_version().unwrap(), 5);
        assert!(lib.all_tracks().unwrap().is_empty());
        assert!(lib.albums().unwrap().is_empty());
        assert!(lib.artists().unwrap().is_empty());
        assert!(lib.playlists().unwrap().is_empty());
        assert!(lib.music_folders().unwrap().is_empty());
    }

    #[test]
    fn song_volumes_are_set_replaced_and_removed() {
        let mut lib = Library::open_in_memory().unwrap();
        assert!(lib.song_volumes().unwrap().is_empty());
        let (loud, quiet) = (Path::new("/music/loud.flac"), Path::new("/music/quiet.mp3"));
        lib.set_song_volume(loud, Some(60)).unwrap();
        lib.set_song_volume(loud, Some(40)).unwrap();
        lib.set_song_volume(quiet, Some(250)).unwrap();
        assert_eq!(
            lib.song_volumes().unwrap(),
            HashMap::from([(loud.to_owned(), 40), (quiet.to_owned(), 100)])
        );
        lib.set_song_volume(loud, None).unwrap();
        lib.set_song_volume(loud, None).unwrap();
        assert_eq!(
            lib.song_volumes().unwrap(),
            HashMap::from([(quiet.to_owned(), 100)])
        );
    }

    #[test]
    fn loudness_belongs_to_the_file_that_was_measured() {
        let mut lib = Library::open_in_memory().unwrap();
        let mut track = sample_track("/music/a.flac", "Paper Boats", "The Lanterns", "Harbor");
        let id = lib.upsert_tracks(&[track.clone()]).unwrap()[0];
        assert_eq!(lib.loudness(id).unwrap(), None);
        lib.set_loudness(id, &[1, 2]).unwrap();
        lib.set_loudness(id, &[7, 255]).unwrap();
        assert_eq!(lib.loudness(id).unwrap(), Some(vec![7, 255]));

        track.mtime += 1;
        lib.upsert_tracks(&[track]).unwrap();
        assert_eq!(lib.loudness(id).unwrap(), None, "the file changed");

        lib.set_loudness(id, &[3]).unwrap();
        lib.conn.execute("DELETE FROM tracks", []).unwrap();
        assert_eq!(lib.loudness(id).unwrap(), None);
        lib.set_loudness(id, &[3]).unwrap();
        let rows: u32 = lib
            .conn
            .query_row("SELECT COUNT(*) FROM loudness", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "nothing is kept for a song that is gone");
    }

    #[test]
    fn migrates_v1_database_to_v2_and_persists_mbid() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("library.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_V1).unwrap();
            conn.pragma_update(None, "user_version", 1u32).unwrap();
            conn.execute(
                "INSERT INTO albums (id, title, album_artist) VALUES (1, 'Harbor', 'The Lanterns')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO tracks (
                     id, path, title, artist, album, album_artist, album_id,
                     duration_ms, file_size, mtime
                 ) VALUES (1, '/music/a.flac', 'Paper Boats', 'The Lanterns', 'Harbor',
                           'The Lanterns', 1, 227000, 12345, 100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('music_folders', '[\"/music\"]')",
                [],
            )
            .unwrap();
        }

        let mut lib = Library::open(&db_path).unwrap();
        assert_eq!(lib.schema_version().unwrap(), 5);
        let tracks = lib.all_tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].tag_title, "Paper Boats");
        assert_eq!(tracks[0].mbid, None);
        assert_eq!(lib.music_folders().unwrap(), vec![PathBuf::from("/music")]);

        let mut updated = sample_track("/music/a.flac", "Paper Boats", "The Lanterns", "Harbor");
        updated.mbid = Some("11111111-2222-3333-4444-555555555555".to_owned());
        let ids = lib.upsert_tracks(&[updated]).unwrap();
        assert_eq!(ids[0], TrackId(1));
        assert_eq!(
            lib.track(TrackId(1)).unwrap().unwrap().mbid.as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );
    }

    #[test]
    fn rejects_newer_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("library.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "user_version", 999u32).unwrap();
        }
        let err = Library::open(&db_path).err().unwrap();
        assert!(matches!(
            err,
            Error::UnsupportedSchemaVersion {
                found: 999,
                supported: 5
            }
        ));
    }

    #[test]
    fn upserts_tracks_keeps_stable_ids_and_queries_albums_and_artists() {
        let mut lib = Library::open_in_memory().unwrap();
        let cover = CoverInfo {
            id: CoverId("abcdef".to_owned()),
            width: 256,
            height: 256,
        };

        let mut t1 = sample_track("/music/a/01.flac", "One", "Band A", "First");
        t1.track_no = Some(1);
        t1.duration_ms = 120_000;
        t1.cover = Some(cover.id.clone());

        let mut t2 = sample_track("/music/a/02.flac", "Two", "Band A", "First");
        t2.track_no = Some(2);
        t2.duration_ms = 200_000;

        let mut t3 = sample_track("/music/b/01.flac", "Solo", "Band B", "Second");
        t3.year = Some(2020);
        t3.duration_ms = 90_000;

        let ids = lib
            .upsert_covers_and_tracks(&[cover], &[t1.clone(), t2.clone(), t3.clone()])
            .unwrap();
        assert_eq!(ids.len(), 3);

        let albums = lib.albums().unwrap();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].title, "First");
        assert_eq!(albums[0].track_count, 2);
        assert_eq!(albums[0].total_duration_ms, 320_000);
        assert_eq!(albums[0].cover, Some(CoverId("abcdef".to_owned())));
        let first_album_id = albums[0].id;

        // Re-upserting t1 preserves both TrackId and AlbumId.
        let mut t1_updated = t1;
        t1_updated.title = "One (Remastered)".to_owned();
        let updated_ids = lib.upsert_tracks(&[t1_updated]).unwrap();
        assert_eq!(updated_ids[0], ids[0]);
        assert_eq!(lib.albums().unwrap()[0].id, first_album_id);
        assert_eq!(
            lib.track(ids[0]).unwrap().unwrap().tag_title,
            "One (Remastered)"
        );

        let album_tracks = lib.tracks_of_album(first_album_id).unwrap();
        assert_eq!(album_tracks.len(), 2);
        assert_eq!(album_tracks[0].tag_title, "One (Remastered)");
        assert_eq!(album_tracks[1].tag_title, "Two");

        let artists = lib.artists().unwrap();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].name, "Band A");
        assert_eq!(artists[0].album_count, 1);
        assert_eq!(artists[0].track_count, 2);
        assert_eq!(lib.tracks_of_artist("Band A").unwrap().len(), 2);
        assert_eq!(lib.tracks_of_artist("Band B").unwrap().len(), 1);
    }

    #[test]
    fn remove_missing_under_respects_path_boundaries_and_preserves_playlist_entries() {
        let mut lib = Library::open_in_memory().unwrap();
        let t1 = sample_track("/music/a.mp3", "A", "Art", "Alb");
        let t2 = sample_track("/music/b.mp3", "B", "Art", "Alb");
        let t3 = sample_track("/music2/c.mp3", "C", "Art", "Other");
        let ids = lib.upsert_tracks(&[t1.clone(), t2, t3]).unwrap();

        let pl = lib.create_playlist("Favs").unwrap();
        let track_a = lib.track(ids[0]).unwrap().unwrap();
        lib.set_playlist_entries(pl.id, &[NewPlaylistEntry::from_track(&track_a)])
            .unwrap();

        // Keep only /music/b.mp3 under /music; /music2/c.mp3 must NOT be touched.
        let keep = HashSet::from([PathBuf::from("/music/b.mp3")]);
        let removed = lib
            .remove_missing_under(Path::new("/music"), &keep)
            .unwrap();
        assert_eq!(removed, 1);
        assert_eq!(lib.all_tracks().unwrap().len(), 2);

        // Playlist entry survives with track_id = None and stored metadata intact.
        let entries = lib.playlist_entries(pl.id).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_missing());
        assert_eq!(entries[0].tag_title, "A");
        assert_eq!(entries[0].path, PathBuf::from("/music/a.mp3"));

        // Re-adding /music/a.mp3 re-links the playlist entry automatically.
        let new_ids = lib.upsert_tracks(&[t1]).unwrap();
        let entries = lib.playlist_entries(pl.id).unwrap();
        assert_eq!(entries[0].track_id, Some(new_ids[0]));
    }

    #[test]
    fn playlist_crud_and_reordering() {
        let mut lib = Library::open_in_memory().unwrap();
        let t1 = sample_track("/m/1.mp3", "One", "A", "Alb");
        let t2 = sample_track("/m/2.mp3", "Two", "A", "Alb");
        let t3 = sample_track("/m/3.mp3", "Three", "A", "Alb");
        let ids = lib.upsert_tracks(&[t1, t2, t3]).unwrap();
        let tracks: Vec<Track> = ids
            .iter()
            .map(|&id| lib.track(id).unwrap().unwrap())
            .collect();

        let pl = lib.create_playlist("Mix").unwrap();
        lib.rename_playlist(pl.id, "Road Trip").unwrap();
        assert_eq!(lib.playlists().unwrap()[0].name, "Road Trip");

        lib.set_playlist_entries(
            pl.id,
            &[
                NewPlaylistEntry::from_track(&tracks[0]),
                NewPlaylistEntry::from_track(&tracks[1]),
            ],
        )
        .unwrap();
        lib.append_playlist_entries(pl.id, &[NewPlaylistEntry::from_track(&tracks[2])])
            .unwrap();

        assert_eq!(lib.playlists().unwrap()[0].track_count, 3);

        // Move index 2 ("Three") to index 0 -> ["Three", "One", "Two"].
        lib.move_playlist_entry(pl.id, 2, 0).unwrap();
        let titles: Vec<String> = lib
            .playlist_entries(pl.id)
            .unwrap()
            .into_iter()
            .map(|e| e.tag_title)
            .collect();
        assert_eq!(titles, vec!["Three", "One", "Two"]);

        // Remove index 1 ("One") -> ["Three", "Two"] with positions 0, 1.
        lib.remove_playlist_entry(pl.id, 1).unwrap();
        let entries = lib.playlist_entries(pl.id).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].position, 0);
        assert_eq!(entries[0].tag_title, "Three");
        assert_eq!(entries[1].position, 1);
        assert_eq!(entries[1].tag_title, "Two");

        // Out-of-bounds returns an error.
        assert!(matches!(
            lib.remove_playlist_entry(pl.id, 9),
            Err(Error::IndexOutOfBounds { index: 9, len: 2 })
        ));
        assert!(matches!(
            lib.move_playlist_entry(pl.id, 0, 9),
            Err(Error::IndexOutOfBounds { index: 9, len: 2 })
        ));

        lib.delete_playlist(pl.id).unwrap();
        assert!(lib.playlists().unwrap().is_empty());
        assert!(matches!(
            lib.playlist_entries(pl.id),
            Err(Error::PlaylistNotFound(_))
        ));
    }

    #[test]
    fn music_folders_round_trip_with_special_characters() {
        let mut lib = Library::open_in_memory().unwrap();
        let folders = vec![
            PathBuf::from("/home/user/Music"),
            PathBuf::from("/mnt/drive/My \"Quoted\" \\ Library\nLine2"),
        ];
        lib.set_music_folders(&folders).unwrap();
        assert_eq!(lib.music_folders().unwrap(), folders);

        lib.set_music_folders(&[]).unwrap();
        assert!(lib.music_folders().unwrap().is_empty());
    }

    #[test]
    fn add_and_remove_folder_updates_settings_and_deletes_only_uncovered_tracks() {
        let mut lib = Library::open_in_memory().unwrap();
        let jazz = PathBuf::from("/music/jazz");
        let rock = PathBuf::from("/music/rock");

        assert!(lib.add_folder(&jazz).unwrap());
        assert!(!lib.add_folder(&jazz).unwrap());
        assert!(lib.add_folder(&rock).unwrap());
        assert_eq!(
            lib.music_folders().unwrap(),
            vec![jazz.clone(), rock.clone()]
        );

        let t1 = sample_track("/music/jazz/a.flac", "Blue", "Miles", "Kind");
        let t2 = sample_track("/music/rock/b.flac", "Stone", "Stones", "Exile");
        let t3 = sample_track("/music/jazz-extra/c.flac", "Extra", "Other", "Other");
        let ids = lib.upsert_tracks(&[t1, t2, t3]).unwrap();

        let pl = lib.create_playlist("Mix").unwrap();
        let jazz_track = lib.track(ids[0]).unwrap().unwrap();
        lib.set_playlist_entries(pl.id, &[NewPlaylistEntry::from_track(&jazz_track)])
            .unwrap();

        let removed = lib.remove_folder(&jazz).unwrap();
        assert_eq!(removed, 1);
        assert_eq!(lib.music_folders().unwrap(), vec![rock]);

        let remaining: Vec<String> = lib
            .all_tracks()
            .unwrap()
            .into_iter()
            .map(|t| t.tag_title)
            .collect();
        assert_eq!(remaining, vec!["Extra", "Stone"]);
        assert_eq!(lib.albums().unwrap().len(), 2);

        // Playlist entry preserves metadata with track_id cleared.
        let entries = lib.playlist_entries(pl.id).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_missing());
        assert_eq!(entries[0].tag_title, "Blue");
    }

    #[test]
    fn albums_saturates_huge_duration_sums_without_overflow() {
        let mut lib = Library::open_in_memory().unwrap();
        let mut t1 = sample_track("/music/a.flac", "A", "Art", "Huge");
        let mut t2 = sample_track("/music/b.flac", "B", "Art", "Huge");
        t1.duration_ms = i64::MAX as u64;
        t2.duration_ms = i64::MAX as u64;
        lib.upsert_tracks(&[t1, t2]).unwrap();

        let albums = lib.albums().unwrap();
        assert_eq!(albums.len(), 1);
        assert!(albums[0].total_duration_ms >= i64::MAX as u64);
    }
}
