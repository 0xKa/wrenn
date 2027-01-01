//! Execution of CLI commands against Wrenn's SQLite library.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use wrenn_core::{
    AlbumId, CoverFit, CoverSource, DataPaths, Error as CoreError, Library, M3uPathMode,
    NewPlaylistEntry, Playlist, PlaylistId, ScanReport, SearchIndex, Track, TrackId,
    build_wrenn_playlist, cmp_ignore_case, decode_cli_path_arg, delete_expired_previous_covers,
    export_m3u8_with_tracks, import_playlist_file, remove_track_cover, resolve_absolute_path,
    restore_cover, scan_cancellable, serialize_wrenn, set_track_cover, unix_now,
};

use crate::args::{Command, GlobalOptions, ParsedCli, SeekSpec, VolumeSpec};
use crate::control::{
    self, ClientError, ControlCommand, ForwardedFolderAddJson, ForwardedFolderRemoveJson,
    ForwardedScanJson, OpenJson, QueueClearJson, QueueJson, QueueMutateJson, QueueRemoveJson,
    QuitJson, RepeatJson, RepeatMode, ShowJson, ShuffleJson, ShuffleMode, StatusJson, VolumeJson,
};
use crate::output::{
    AlbumJson, ArtistJson, CoverChangedJson, CoverSetJson, FolderAddJson, FolderRemoveJson,
    PlaylistAddJson, PlaylistDeletedJson, PlaylistDetailJson, PlaylistEntryJson,
    PlaylistExportJson, PlaylistImportJson, PlaylistJson, PlaylistMoveJson, PlaylistRemoveJson,
    ScanJson, TrackJson, path_string, plural, write_albums_human, write_artists_human, write_json,
    write_playlist_show_human, write_playlists_human, write_queue_human, write_status_brief_human,
    write_status_human, write_tracks_human,
};
use crate::{EXIT_ERROR, EXIT_NOT_RUNNING, help};

/// Minimum interval between scan progress lines written to stderr.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Structured CLI execution error carrying the exit code.
#[derive(Debug)]
pub struct CliError {
    pub exit_code: i32,
    pub message: String,
}

impl CliError {
    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            exit_code: EXIT_ERROR,
            message: message.into(),
        }
    }
}

impl From<CoreError> for CliError {
    fn from(err: CoreError) -> Self {
        Self::runtime(err.to_string())
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        Self::runtime(err.to_string())
    }
}

impl From<ClientError> for CliError {
    fn from(err: ClientError) -> Self {
        match err {
            ClientError::NotRunning => Self {
                exit_code: EXIT_NOT_RUNNING,
                message: control::NOT_RUNNING_MESSAGE.to_owned(),
            },
            other => Self::runtime(other.to_string()),
        }
    }
}

/// Executes a parsed CLI command, writing primary output to `stdout` and progress to `stderr`.
pub fn execute(
    parsed: &ParsedCli,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<(), CliError> {
    let paths = resolve_data_paths(&parsed.global);
    let json = parsed.global.json;

    match &parsed.command {
        Command::Help(topic) => {
            write!(stdout, "{}", help::text(*topic))?;
            Ok(())
        }
        Command::Search { query, limit } => {
            let lib = Library::open(&paths.db_path)?;
            cmd_search(&lib, query, *limit, json, stdout)
        }
        Command::Tracks {
            album_id,
            artist,
            limit,
        } => {
            let lib = Library::open(&paths.db_path)?;
            cmd_tracks(&lib, *album_id, artist.as_deref(), *limit, json, stdout)
        }
        Command::Albums => {
            let lib = Library::open(&paths.db_path)?;
            cmd_albums(&lib, json, stdout)
        }
        Command::Artists => {
            let lib = Library::open(&paths.db_path)?;
            cmd_artists(&lib, json, stdout)
        }
        Command::Playlists => {
            let lib = Library::open(&paths.db_path)?;
            cmd_playlists(&lib, json, stdout)
        }
        Command::PlaylistShow { playlist } => {
            let lib = Library::open(&paths.db_path)?;
            cmd_playlist_show(&lib, playlist, json, stdout)
        }
        Command::PlaylistCreate { name } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_create(&mut lib, name, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistRename { playlist, new_name } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_rename(&mut lib, playlist, new_name, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistDelete { playlist } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_delete(&mut lib, playlist, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistAdd {
            playlist,
            track_ids,
        } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_add(&mut lib, playlist, track_ids, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistRemove { playlist, position } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_remove(&mut lib, playlist, *position, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistMove { playlist, from, to } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_move(&mut lib, playlist, *from, *to, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::CoverSet {
            track_id,
            image,
            fit,
        } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_cover_set(&mut lib, &paths, *track_id, image, *fit, json, stdout)?;
            finish_cover_change(&mut lib, &paths, parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::CoverRemove { track_id } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_cover_remove(&mut lib, &paths, *track_id, json, stdout)?;
            finish_cover_change(&mut lib, &paths, parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::CoverRestore { track_id } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_cover_restore(&mut lib, &paths, *track_id, json, stdout)?;
            finish_cover_change(&mut lib, &paths, parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistImport { file } => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_playlist_import(&mut lib, file, json, stdout)?;
            notify_library_changed(parsed.global.data_dir.as_deref());
            Ok(())
        }
        Command::PlaylistExport {
            playlist,
            file,
            force,
        } => {
            let lib = Library::open(&paths.db_path)?;
            cmd_playlist_export(&lib, playlist, file, *force, json, stdout)
        }
        Command::Folders => {
            let lib = Library::open(&paths.db_path)?;
            cmd_folders(&lib, json, stdout)
        }
        Command::FolderAdd { dir } => cmd_folder_add_or_forward(
            parsed.global.data_dir.as_deref(),
            &paths,
            dir,
            json,
            stdout,
            stderr,
            cancel,
        ),
        Command::FolderRemove { dir } => cmd_folder_remove_or_forward(
            parsed.global.data_dir.as_deref(),
            &paths,
            dir,
            json,
            stdout,
        ),
        Command::Scan => cmd_scan_or_forward(
            parsed.global.data_dir.as_deref(),
            &paths,
            json,
            stdout,
            stderr,
            cancel,
        ),
        Command::Status => cmd_status(parsed.global.data_dir.as_deref(), json, stdout),
        Command::Play {
            track_ids,
            album_id,
            playlist,
        } => cmd_play(
            parsed.global.data_dir.as_deref(),
            track_ids,
            *album_id,
            playlist.as_deref(),
            json,
            stdout,
        ),
        Command::Pause => cmd_transport(
            parsed.global.data_dir.as_deref(),
            ControlCommand::Pause,
            json,
            stdout,
        ),
        Command::Toggle => cmd_transport(
            parsed.global.data_dir.as_deref(),
            ControlCommand::Toggle,
            json,
            stdout,
        ),
        Command::Stop => cmd_transport(
            parsed.global.data_dir.as_deref(),
            ControlCommand::Stop,
            json,
            stdout,
        ),
        Command::Next => cmd_transport(
            parsed.global.data_dir.as_deref(),
            ControlCommand::Next,
            json,
            stdout,
        ),
        Command::Prev => cmd_transport(
            parsed.global.data_dir.as_deref(),
            ControlCommand::Prev,
            json,
            stdout,
        ),
        Command::Seek(spec) => cmd_seek(parsed.global.data_dir.as_deref(), *spec, json, stdout),
        Command::Volume(spec) => cmd_volume(parsed.global.data_dir.as_deref(), *spec, json, stdout),
        Command::Shuffle(mode) => {
            cmd_shuffle(parsed.global.data_dir.as_deref(), *mode, json, stdout)
        }
        Command::Repeat(mode) => cmd_repeat(parsed.global.data_dir.as_deref(), *mode, json, stdout),
        Command::QueueList => cmd_queue_list(parsed.global.data_dir.as_deref(), json, stdout),
        Command::QueueAdd { track_ids } => cmd_queue_add(
            parsed.global.data_dir.as_deref(),
            track_ids,
            false,
            json,
            stdout,
        ),
        Command::QueueNext { track_ids } => cmd_queue_add(
            parsed.global.data_dir.as_deref(),
            track_ids,
            true,
            json,
            stdout,
        ),
        Command::QueueRemove { position } => {
            cmd_queue_remove(parsed.global.data_dir.as_deref(), *position, json, stdout)
        }
        Command::QueueClear => cmd_queue_clear(parsed.global.data_dir.as_deref(), json, stdout),
        Command::Open { args } => cmd_open(parsed.global.data_dir.as_deref(), args, json, stdout),
        Command::Show => cmd_show(parsed.global.data_dir.as_deref(), json, stdout),
        Command::Quit => cmd_quit(parsed.global.data_dir.as_deref(), json, stdout),
    }
}

fn resolve_data_paths(global: &GlobalOptions) -> DataPaths {
    match &global.data_dir {
        Some(dir) => DataPaths::from_data_dir(dir),
        None => DataPaths::user_default(),
    }
}

fn abs_path(path: &Path) -> PathBuf {
    let cwd = std::env::current_dir().ok();
    resolve_absolute_path(path, cwd.as_deref())
}

fn album_id_lookup(lib: &Library) -> Result<HashMap<(String, String), AlbumId>, CliError> {
    let albums = lib.albums()?;
    Ok(albums
        .into_iter()
        .map(|a| ((a.title, a.album_artist), a.id))
        .collect())
}

fn tracks_to_json(lib: &Library, tracks: &[Track]) -> Result<Vec<TrackJson>, CliError> {
    let album_ids = album_id_lookup(lib)?;
    Ok(tracks
        .iter()
        .map(|t| {
            let aid = album_ids
                .get(&(t.album.clone(), t.album_artist.clone()))
                .copied();
            TrackJson::from_track(t, aid)
        })
        .collect())
}

/// Resolves `<playlist>` in `playlists` by numeric ID or exact case-insensitive name.
///
/// If a numeric value matches one playlist's ID and another playlist's name (or a name matches
/// multiple playlists), returns an error listing all matching IDs.
pub fn resolve_playlist_in<'a>(
    playlists: &'a [Playlist],
    spec: &str,
) -> Result<&'a Playlist, String> {
    let parsed_id = spec.parse::<i64>().ok().map(PlaylistId);
    let mut matches: Vec<&Playlist> = playlists
        .iter()
        .filter(|p| {
            parsed_id.is_some_and(|id| p.id == id)
                || cmp_ignore_case(&p.name, spec) == Ordering::Equal
        })
        .collect();
    matches.sort_by_key(|p| p.id.0);
    matches.dedup_by_key(|p| p.id);

    match matches.as_slice() {
        [] => Err(format!("playlist not found: {spec}")),
        [only] => Ok(*only),
        many => {
            let ids: Vec<String> = many.iter().map(|p| p.id.to_string()).collect();
            Err(format!(
                "ambiguous playlist {:?}; matching ids: {}",
                spec,
                ids.join(", ")
            ))
        }
    }
}

fn resolve_playlist(lib: &Library, spec: &str) -> Result<Playlist, CliError> {
    let playlists = lib.playlists()?;
    resolve_playlist_in(&playlists, spec)
        .cloned()
        .map_err(CliError::runtime)
}

fn find_playlist_by_id(lib: &Library, id: PlaylistId) -> Result<Playlist, CliError> {
    lib.playlists()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| CliError::runtime(format!("playlist not found: {id}")))
}

fn cmd_search(
    lib: &Library,
    query: &str,
    limit: Option<usize>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let all = lib.all_tracks()?;
    let index = SearchIndex::new(&all);
    let mut indices = index.filter(query);
    if let Some(max) = limit {
        indices.truncate(max);
    }
    let matched: Vec<Track> = indices.into_iter().map(|i| all[i].clone()).collect();

    if json {
        let payload = tracks_to_json(lib, &matched)?;
        write_json(stdout, &payload)?;
    } else {
        write_tracks_human(stdout, &matched)?;
    }
    Ok(())
}

fn cmd_tracks(
    lib: &Library,
    album_id: Option<AlbumId>,
    artist: Option<&str>,
    limit: Option<usize>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let mut tracks = if let Some(aid) = album_id {
        let albums = lib.albums()?;
        if !albums.iter().any(|a| a.id == aid) {
            return Err(CliError::runtime(format!("album not found: {aid}")));
        }
        let mut list = lib.tracks_of_album(aid)?;
        if let Some(artist_filter) = artist {
            list.retain(|t| cmp_ignore_case(&t.artist, artist_filter) == Ordering::Equal);
        }
        list
    } else if let Some(artist_filter) = artist {
        let mut list: Vec<Track> = lib
            .all_tracks()?
            .into_iter()
            .filter(|t| cmp_ignore_case(&t.artist, artist_filter) == Ordering::Equal)
            .collect();
        list.sort_by(|a, b| {
            cmp_ignore_case(&a.album, &b.album)
                .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
                .then_with(|| a.track_no.unwrap_or(0).cmp(&b.track_no.unwrap_or(0)))
                .then_with(|| cmp_ignore_case(&a.title, &b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    } else {
        lib.all_tracks()?
    };

    if let Some(max) = limit {
        tracks.truncate(max);
    }

    if json {
        let payload = tracks_to_json(lib, &tracks)?;
        write_json(stdout, &payload)?;
    } else {
        write_tracks_human(stdout, &tracks)?;
    }
    Ok(())
}

fn cmd_albums(lib: &Library, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let albums = lib.albums()?;
    if json {
        let payload: Vec<AlbumJson> = albums.iter().map(AlbumJson::from).collect();
        write_json(stdout, &payload)?;
    } else {
        write_albums_human(stdout, &albums)?;
    }
    Ok(())
}

fn cmd_artists(lib: &Library, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let artists = lib.artists()?;
    if json {
        let payload: Vec<ArtistJson> = artists.iter().map(ArtistJson::from).collect();
        write_json(stdout, &payload)?;
    } else {
        write_artists_human(stdout, &artists)?;
    }
    Ok(())
}

fn cmd_playlists(lib: &Library, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let playlists = lib.playlists()?;
    if json {
        let payload: Vec<PlaylistJson> = playlists.iter().map(PlaylistJson::from).collect();
        write_json(stdout, &payload)?;
    } else {
        write_playlists_human(stdout, &playlists)?;
    }
    Ok(())
}

fn cmd_playlist_show(
    lib: &Library,
    spec: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let playlist = resolve_playlist(lib, spec)?;
    let entries = lib.playlist_entries(playlist.id)?;
    if json {
        let payload = PlaylistDetailJson {
            id: playlist.id.0,
            name: playlist.name,
            track_count: entries.len() as u32,
            created_at: playlist.created_at,
            updated_at: playlist.updated_at,
            entries: entries
                .iter()
                .enumerate()
                .map(|(i, e)| PlaylistEntryJson::from_entry(i + 1, e))
                .collect(),
        };
        write_json(stdout, &payload)?;
    } else {
        write_playlist_show_human(stdout, &playlist, &entries)?;
    }
    Ok(())
}

fn cmd_playlist_create(
    lib: &mut Library,
    name: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = lib.create_playlist(name)?;
    if json {
        write_json(stdout, &PlaylistJson::from(&pl))?;
    } else {
        writeln!(stdout, "Created playlist #{}: {}", pl.id, pl.name)?;
    }
    Ok(())
}

fn cmd_playlist_rename(
    lib: &mut Library,
    spec: &str,
    new_name: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;
    lib.rename_playlist(pl.id, new_name)?;
    let updated = find_playlist_by_id(lib, pl.id)?;
    if json {
        write_json(stdout, &PlaylistJson::from(&updated))?;
    } else {
        writeln!(
            stdout,
            "Renamed playlist #{}: {} -> {}",
            updated.id, pl.name, updated.name
        )?;
    }
    Ok(())
}

fn cmd_playlist_delete(
    lib: &mut Library,
    spec: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;
    lib.delete_playlist(pl.id)?;
    if json {
        write_json(
            stdout,
            &PlaylistDeletedJson {
                deleted: true,
                id: pl.id.0,
                name: pl.name,
            },
        )?;
    } else {
        writeln!(stdout, "Deleted playlist #{}: {}", pl.id, pl.name)?;
    }
    Ok(())
}

fn cmd_playlist_add(
    lib: &mut Library,
    spec: &str,
    track_ids: &[TrackId],
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;

    // Validate all requested track IDs before mutating the playlist so partial writes never occur.
    let mut entries = Vec::with_capacity(track_ids.len());
    for &tid in track_ids {
        let track = lib
            .track(tid)?
            .ok_or_else(|| CliError::runtime(format!("track not found: {tid}")))?;
        entries.push(NewPlaylistEntry::from_track(&track));
    }

    lib.append_playlist_entries(pl.id, &entries)?;
    let track_count = lib.playlist_entries(pl.id)?.len();
    if json {
        write_json(
            stdout,
            &PlaylistAddJson {
                id: pl.id.0,
                name: pl.name,
                added: entries.len(),
                track_count,
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Added {} {} to playlist #{}: {}",
            entries.len(),
            plural(entries.len(), "track", "tracks"),
            pl.id,
            pl.name
        )?;
    }
    Ok(())
}

fn cmd_playlist_remove(
    lib: &mut Library,
    spec: &str,
    position: usize,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;
    match lib.remove_playlist_entry(pl.id, position - 1) {
        Ok(()) => {}
        Err(CoreError::IndexOutOfBounds { len, .. }) => {
            return Err(CliError::runtime(format!(
                "position {position} out of range (playlist #{} has {len} {})",
                pl.id,
                plural(len, "track", "tracks")
            )));
        }
        Err(err) => return Err(err.into()),
    }
    let track_count = lib.playlist_entries(pl.id)?.len();
    if json {
        write_json(
            stdout,
            &PlaylistRemoveJson {
                id: pl.id.0,
                name: pl.name,
                removed_position: position,
                track_count,
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Removed position {position} from playlist #{}: {}",
            pl.id, pl.name
        )?;
    }
    Ok(())
}

fn cmd_playlist_move(
    lib: &mut Library,
    spec: &str,
    from: usize,
    to: usize,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;
    match lib.move_playlist_entry(pl.id, from - 1, to - 1) {
        Ok(()) => {}
        Err(CoreError::IndexOutOfBounds { index, len }) => {
            return Err(CliError::runtime(format!(
                "position {} out of range (playlist #{} has {len} {})",
                index + 1,
                pl.id,
                plural(len, "track", "tracks")
            )));
        }
        Err(err) => return Err(err.into()),
    }
    let track_count = lib.playlist_entries(pl.id)?.len();
    if json {
        write_json(
            stdout,
            &PlaylistMoveJson {
                id: pl.id.0,
                name: pl.name,
                from,
                to,
                track_count,
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Moved position {from} to {to} in playlist #{}: {}",
            pl.id, pl.name
        )?;
    }
    Ok(())
}

fn cmd_playlist_import(
    lib: &mut Library,
    file: &Path,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let abs = abs_path(file);
    let report = import_playlist_file(lib, &abs)
        .map_err(|err| CliError::runtime(format!("couldn't import {}: {err}", abs.display())))?;
    if json {
        write_json(stdout, &PlaylistImportJson::from(&report))?;
    } else {
        writeln!(
            stdout,
            "Imported playlist #{}: {} ({} matched, {} missing)",
            report.playlist_id,
            report.name,
            report.matched_by.total(),
            report.missing
        )?;
    }
    Ok(())
}

fn cmd_playlist_export(
    lib: &Library,
    spec: &str,
    file: &Path,
    force: bool,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let pl = resolve_playlist(lib, spec)?;
    let abs = abs_path(file);
    if !force && abs.exists() {
        return Err(CliError::runtime(format!(
            "file already exists: {} (pass --force to overwrite)",
            abs.display()
        )));
    }

    let is_m3u = abs
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
    let entries = lib.playlist_entries(pl.id)?;
    let tracks = lib.all_tracks()?;
    let (format, content) = if is_m3u {
        (
            "m3u8",
            export_m3u8_with_tracks(&entries, &tracks, &M3uPathMode::Absolute),
        )
    } else {
        let folders = lib.music_folders()?;
        let doc = build_wrenn_playlist(&pl, &entries, &tracks, &folders);
        ("wrenn", serialize_wrenn(&doc)?)
    };

    write_file_atomic(&abs, content.as_bytes(), force).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            CliError::runtime(format!(
                "file already exists: {} (pass --force to overwrite)",
                abs.display()
            ))
        } else {
            CliError::runtime(format!("couldn't write {}: {err}", abs.display()))
        }
    })?;

    if json {
        write_json(
            stdout,
            &PlaylistExportJson {
                id: pl.id.0,
                name: pl.name,
                path: path_string(&abs),
                format: format.to_owned(),
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Exported playlist #{}: {} to {}",
            pl.id,
            pl.name,
            abs.display()
        )?;
    }
    Ok(())
}

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_file_atomic(dest: &Path, bytes: &[u8], force: bool) -> std::io::Result<()> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let pid = std::process::id();
    let mut tmp_path = None;
    let mut file = None;
    for _ in 0..64 {
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
        let candidate = parent.join(format!(".wrenn-export-{pid}-{seq}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => {
                tmp_path = Some(candidate);
                file = Some(f);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }

    let Some(tmp_path) = tmp_path else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate temporary export file",
        ));
    };
    let Some(mut file) = file else {
        let _ = fs::remove_file(&tmp_path);
        return Err(std::io::Error::other("missing temporary export file"));
    };

    let write_res = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if force {
            fs::rename(&tmp_path, dest)?;
        } else {
            // Link the temp file into place atomically without clobbering an existing file,
            // closing the check-then-rename race.
            match fs::hard_link(&tmp_path, dest) {
                Ok(()) => {
                    let _ = fs::remove_file(&tmp_path);
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => return Err(err),
                // FAT, exFAT and some FUSE/SMB mounts don't support hard links and report
                // `EPERM` or `ENOTSUP`; fall back to check-then-rename there.
                Err(_) => {
                    if dest.exists() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::AlreadyExists,
                            "destination already exists",
                        ));
                    }
                    fs::rename(&tmp_path, dest)?;
                }
            }
        }
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

fn cmd_folders(lib: &Library, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let folders = lib.music_folders()?;
    if json {
        let payload: Vec<String> = folders.iter().map(|p| path_string(p)).collect();
        write_json(stdout, &payload)?;
    } else {
        for folder in &folders {
            writeln!(stdout, "{}", folder.display())?;
        }
    }
    Ok(())
}

fn notify_library_changed(data_dir: Option<&Path>) {
    // Ignore when Wrenn is not running (or unsupported) so direct playlist writes work offline.
    let _ = control::send_command(data_dir, &ControlCommand::LibraryChanged);
}

/// Tells an open window to reload songs and covers, which is ignored when Wrenn isn't running, and
/// deletes previous covers that are due, for people who never open the window.
fn finish_cover_change(lib: &mut Library, paths: &DataPaths, data_dir: Option<&Path>) {
    // The cover itself is done, so a failed cleanup isn't worth an error. The next one retries.
    let _ = delete_expired_previous_covers(lib, paths, unix_now());
    let _ = control::send_command(data_dir, &ControlCommand::TracksChanged);
}

fn cmd_cover_set(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
    image: &Path,
    fit: CoverFit,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let image = abs_path(image);
    let cover = CoverSource::open(&image)
        .and_then(|source| source.prepare(fit))
        .map_err(|err| CliError::runtime(format!("couldn't use {}: {err}", image.display())))?;
    let track = set_track_cover(lib, paths, id, &cover)?.track;
    let (width, height) = cover.dimensions();
    let format = if cover.is_png() { "png" } else { "jpeg" };
    if json {
        write_json(
            stdout,
            &CoverSetJson {
                track_id: track.id.0,
                path: path_string(&track.path),
                width,
                height,
                format: format.to_owned(),
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Set cover of #{}: {} ({width}x{height} {format})",
            track.id, track.title
        )?;
    }
    Ok(())
}

fn cmd_cover_remove(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let track = remove_track_cover(lib, paths, id)?.track;
    if json {
        write_json(
            stdout,
            &CoverChangedJson {
                track_id: track.id.0,
                path: path_string(&track.path),
                has_cover: track.cover.is_some(),
            },
        )?;
    } else {
        writeln!(stdout, "Removed cover of #{}: {}", track.id, track.title)?;
    }
    Ok(())
}

fn cmd_cover_restore(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    lib.track(id)?.ok_or(CoreError::TrackNotFound(id))?;
    let previous = lib.previous_cover(id)?.ok_or(CoreError::NoPreviousCover)?;
    let track = restore_cover(lib, paths, previous.id, false)?.track;
    if json {
        write_json(
            stdout,
            &CoverChangedJson {
                track_id: track.id.0,
                path: path_string(&track.path),
                has_cover: track.cover.is_some(),
            },
        )?;
    } else {
        writeln!(stdout, "Restored cover of #{}: {}", track.id, track.title)?;
    }
    Ok(())
}

fn cmd_folder_add_or_forward(
    data_dir: Option<&Path>,
    paths: &DataPaths,
    dir: &Path,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<(), CliError> {
    let abs = abs_path(dir);
    let meta = fs::metadata(&abs)
        .map_err(|_| CliError::runtime(format!("directory not found: {}", abs.display())))?;
    if !meta.is_dir() {
        return Err(CliError::runtime(format!(
            "not a directory: {}",
            abs.display()
        )));
    }

    match control::send_typed::<ForwardedFolderAddJson>(
        data_dir,
        &ControlCommand::FolderAdd {
            path: path_string(&abs),
        },
    ) {
        Ok(res) => {
            if json {
                write_json(stdout, &res)?;
            } else if res.already_configured {
                writeln!(
                    stdout,
                    "Folder already configured: {}; scanning in Wrenn.",
                    res.path
                )?;
            } else {
                writeln!(stdout, "Added folder {}; scanning in Wrenn.", res.path)?;
            }
            Ok(())
        }
        Err(ClientError::NotRunning | ClientError::Unsupported) => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_folder_add(&mut lib, paths, &abs, json, stdout, stderr, cancel)
        }
        Err(err) => Err(err.into()),
    }
}

fn cmd_folder_remove_or_forward(
    data_dir: Option<&Path>,
    paths: &DataPaths,
    dir: &Path,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let abs = abs_path(dir);
    match control::send_typed::<ForwardedFolderRemoveJson>(
        data_dir,
        &ControlCommand::FolderRemove {
            path: path_string(&abs),
        },
    ) {
        Ok(res) => {
            if json {
                write_json(stdout, &res)?;
            } else {
                writeln!(stdout, "Removing folder {} in Wrenn.", res.path)?;
            }
            Ok(())
        }
        Err(ClientError::NotRunning | ClientError::Unsupported) => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_folder_remove(&mut lib, dir, json, stdout)
        }
        Err(err) => Err(err.into()),
    }
}

fn cmd_scan_or_forward(
    data_dir: Option<&Path>,
    paths: &DataPaths,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<(), CliError> {
    match control::send_typed::<ForwardedScanJson>(data_dir, &ControlCommand::Scan) {
        Ok(res) => {
            if json {
                write_json(stdout, &res)?;
            } else if res.started {
                writeln!(stdout, "Scan started in Wrenn.")?;
            } else if res.already_scanning {
                writeln!(stdout, "Scan already in progress in Wrenn.")?;
            } else {
                writeln!(stdout, "No music folders configured.")?;
            }
            Ok(())
        }
        Err(ClientError::NotRunning | ClientError::Unsupported) => {
            let mut lib = Library::open(&paths.db_path)?;
            cmd_scan(&mut lib, paths, json, stdout, stderr, cancel)
        }
        Err(err) => Err(err.into()),
    }
}

fn cmd_folder_add(
    lib: &mut Library,
    paths: &DataPaths,
    dir: &Path,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<(), CliError> {
    let abs = abs_path(dir);
    let meta = fs::metadata(&abs)
        .map_err(|_| CliError::runtime(format!("directory not found: {}", abs.display())))?;
    if !meta.is_dir() {
        return Err(CliError::runtime(format!(
            "not a directory: {}",
            abs.display()
        )));
    }

    let newly_added = lib.add_folder(&abs)?;
    let folders = lib.music_folders()?;
    let report = run_scan_with_progress(&folders, lib, &paths.covers_dir, stderr, cancel)?;
    if report.cancelled {
        if newly_added {
            let _ = lib.remove_folder(&abs);
        }
        return Err(CliError::runtime("scan cancelled"));
    }

    if json {
        write_json(
            stdout,
            &FolderAddJson {
                path: path_string(&abs),
                already_configured: !newly_added,
                scan: ScanJson::from(&report),
            },
        )?;
    } else {
        let verb = if newly_added {
            "Added folder"
        } else {
            "Folder already configured:"
        };
        writeln!(
            stdout,
            "{verb} {} ({} added, {} updated, {} removed, {} unchanged, {} failed)",
            abs.display(),
            report.added,
            report.updated,
            report.removed,
            report.unchanged,
            report.failed
        )?;
        if !report.skipped_roots.is_empty() {
            let skipped: Vec<String> = report
                .skipped_roots
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            writeln!(
                stdout,
                "Skipped unavailable folders: {}",
                skipped.join(", ")
            )?;
        }
    }
    Ok(())
}

fn cmd_folder_remove(
    lib: &mut Library,
    dir: &Path,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let abs = abs_path(dir);
    let folders = lib.music_folders()?;

    let matched = folders
        .iter()
        .find(|f| *f == &abs || *f == dir)
        .or_else(|| {
            let canon = fs::canonicalize(&abs).ok()?;
            folders
                .iter()
                .find(|f| fs::canonicalize(f).ok().as_ref() == Some(&canon))
        })
        .cloned()
        .ok_or_else(|| CliError::runtime(format!("folder not found: {}", abs.display())))?;

    let removed_tracks = lib.remove_folder(&matched)?;
    if json {
        write_json(
            stdout,
            &FolderRemoveJson {
                path: path_string(&matched),
                removed_tracks,
            },
        )?;
    } else {
        writeln!(
            stdout,
            "Removed folder {} ({} {} removed)",
            matched.display(),
            removed_tracks,
            plural(removed_tracks, "track", "tracks")
        )?;
    }
    Ok(())
}

fn cmd_scan(
    lib: &mut Library,
    paths: &DataPaths,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<(), CliError> {
    let folders = lib.music_folders()?;
    let report = run_scan_with_progress(&folders, lib, &paths.covers_dir, stderr, cancel)?;
    if report.cancelled {
        return Err(CliError::runtime("scan cancelled"));
    }

    if json {
        write_json(stdout, &ScanJson::from(&report))?;
    } else if folders.is_empty() {
        writeln!(stdout, "No music folders configured.")?;
    } else {
        writeln!(
            stdout,
            "Scan complete: {} added, {} updated, {} removed, {} unchanged, {} failed ({:.2}s)",
            report.added,
            report.updated,
            report.removed,
            report.unchanged,
            report.failed,
            report.elapsed.as_secs_f64()
        )?;
        if !report.skipped_roots.is_empty() {
            let skipped: Vec<String> = report
                .skipped_roots
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            writeln!(
                stdout,
                "Skipped unavailable folders: {}",
                skipped.join(", ")
            )?;
        }
    }
    Ok(())
}

fn run_scan_with_progress(
    folders: &[PathBuf],
    lib: &mut Library,
    covers_dir: &Path,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> Result<ScanReport, CliError> {
    let mut last_emit: Option<Instant> = None;
    let report = scan_cancellable(folders, lib, covers_dir, cancel, |progress| {
        let is_boundary = progress.scanned <= 1 || progress.scanned >= progress.total;
        let due = last_emit.is_none_or(|t| t.elapsed() >= PROGRESS_INTERVAL);
        if is_boundary || due {
            last_emit = Some(Instant::now());
            let _ = writeln!(
                stderr,
                "Scanning {}/{}...",
                progress.scanned, progress.total
            );
            let _ = stderr.flush();
        }
    })?;
    Ok(report)
}

// ---- Control socket commands (talk to a running Wrenn instance) ----------------------------

fn cmd_status(data_dir: Option<&Path>, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let status: StatusJson = control::send_typed(data_dir, &ControlCommand::Status)?;
    if json {
        write_json(stdout, &status)?;
    } else {
        write_status_human(stdout, &status)?;
    }
    Ok(())
}

fn cmd_play(
    data_dir: Option<&Path>,
    track_ids: &[TrackId],
    album_id: Option<AlbumId>,
    playlist: Option<&str>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let cmd = ControlCommand::Play {
        track_ids: (!track_ids.is_empty()).then(|| track_ids.iter().map(|id| id.0).collect()),
        album_id: album_id.map(|id| id.0),
        playlist: playlist.map(str::to_owned),
    };
    cmd_transport(data_dir, cmd, json, stdout)
}

fn cmd_transport(
    data_dir: Option<&Path>,
    cmd: ControlCommand,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let status: StatusJson = control::send_typed(data_dir, &cmd)?;
    if json {
        write_json(stdout, &status)?;
    } else {
        write_status_brief_human(stdout, &status)?;
    }
    Ok(())
}

fn cmd_seek(
    data_dir: Option<&Path>,
    spec: SeekSpec,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let cmd = match spec {
        SeekSpec::AbsoluteMs(ms) => ControlCommand::Seek {
            position_ms: Some(ms),
            delta_ms: None,
        },
        SeekSpec::RelativeMs(delta) => ControlCommand::Seek {
            position_ms: None,
            delta_ms: Some(delta),
        },
    };
    cmd_transport(data_dir, cmd, json, stdout)
}

fn cmd_volume(
    data_dir: Option<&Path>,
    spec: VolumeSpec,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let cmd = match spec {
        VolumeSpec::Get => ControlCommand::Volume {
            value: None,
            delta: None,
        },
        VolumeSpec::Set(v) => ControlCommand::Volume {
            value: Some(v),
            delta: None,
        },
        VolumeSpec::Delta(d) => ControlCommand::Volume {
            value: None,
            delta: Some(d),
        },
    };
    let res: VolumeJson = control::send_typed(data_dir, &cmd)?;
    if json {
        write_json(stdout, &res)?;
    } else if res.muted {
        writeln!(stdout, "{}% (muted)", res.volume)?;
    } else {
        writeln!(stdout, "{}%", res.volume)?;
    }
    Ok(())
}

fn cmd_shuffle(
    data_dir: Option<&Path>,
    mode: Option<ShuffleMode>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let res: ShuffleJson = control::send_typed(data_dir, &ControlCommand::Shuffle { mode })?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(stdout, "{}", if res.shuffle { "on" } else { "off" })?;
    }
    Ok(())
}

fn cmd_repeat(
    data_dir: Option<&Path>,
    mode: Option<RepeatMode>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let res: RepeatJson = control::send_typed(data_dir, &ControlCommand::Repeat { mode })?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(stdout, "{}", res.repeat.as_str())?;
    }
    Ok(())
}

fn cmd_queue_list(
    data_dir: Option<&Path>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let res: QueueJson = control::send_typed(data_dir, &ControlCommand::Queue)?;
    if json {
        write_json(stdout, &res)?;
    } else {
        write_queue_human(stdout, &res)?;
    }
    Ok(())
}

fn cmd_queue_add(
    data_dir: Option<&Path>,
    track_ids: &[TrackId],
    next: bool,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let ids: Vec<i64> = track_ids.iter().map(|id| id.0).collect();
    let cmd = if next {
        ControlCommand::QueueNext { track_ids: ids }
    } else {
        ControlCommand::QueueAdd { track_ids: ids }
    };
    let res: QueueMutateJson = control::send_typed(data_dir, &cmd)?;
    if json {
        write_json(stdout, &res)?;
    } else if next {
        writeln!(
            stdout,
            "Queued {} {} to play next ({} in queue)",
            res.added,
            plural(res.added, "track", "tracks"),
            res.queue_length
        )?;
    } else {
        writeln!(
            stdout,
            "Added {} {} to queue ({} in queue)",
            res.added,
            plural(res.added, "track", "tracks"),
            res.queue_length
        )?;
    }
    Ok(())
}

fn cmd_queue_remove(
    data_dir: Option<&Path>,
    position: usize,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let res: QueueRemoveJson =
        control::send_typed(data_dir, &ControlCommand::QueueRemove { position })?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(
            stdout,
            "Removed position {} from queue ({} in queue)",
            res.removed_position, res.queue_length
        )?;
    }
    Ok(())
}

fn cmd_queue_clear(
    data_dir: Option<&Path>,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let res: QueueClearJson = control::send_typed(data_dir, &ControlCommand::QueueClear)?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(stdout, "Cleared queue")?;
    }
    Ok(())
}

fn cmd_open(
    data_dir: Option<&Path>,
    raw_args: &[String],
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let cwd = std::env::current_dir().ok();
    let mut resolved = Vec::with_capacity(raw_args.len());
    for raw in raw_args {
        let path = decode_cli_path_arg(raw, cwd.as_deref())
            .ok_or_else(|| CliError::runtime(format!("unsupported path or URI: {raw}")))?;
        resolved.push(path_string(&path));
    }
    let res: OpenJson = control::send_typed(data_dir, &ControlCommand::Open { paths: resolved })?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(
            stdout,
            "Opened {} {} in Wrenn",
            res.opened,
            plural(res.opened, "item", "items")
        )?;
    }
    Ok(())
}

fn cmd_show(data_dir: Option<&Path>, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let res: ShowJson = control::send_typed(data_dir, &ControlCommand::Show)?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(stdout, "Showing Wrenn")?;
    }
    Ok(())
}

fn cmd_quit(data_dir: Option<&Path>, json: bool, stdout: &mut dyn Write) -> Result<(), CliError> {
    let res: QuitJson = control::send_typed(data_dir, &ControlCommand::Quit)?;
    if json {
        write_json(stdout, &res)?;
    } else {
        writeln!(stdout, "Quitting Wrenn")?;
    }
    Ok(())
}
