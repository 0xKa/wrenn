//! Renaming a song, which renames its file.

use std::fs;
use std::io::{Error as IoError, ErrorKind};
use std::path::{Path, PathBuf};

use rusqlite::{TransactionBehavior, params};

use crate::error::{Error, Result};
use crate::library::{Library, path_to_str};
use crate::model::{Track, TrackId, file_title};
use crate::paths::DataPaths;
use crate::previous_covers::lock_covers;
use crate::scanner;

/// The longest file name most file systems can store, in bytes.
const MAX_NAME_BYTES: usize = 255;

/// A song that was renamed, and all that is needed to undo it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongRename {
    /// The song, which keeps its ID.
    pub track: TrackId,
    /// Where its file was.
    pub from: PathBuf,
    /// Where its file is now.
    pub to: PathBuf,
}

/// The path the song at `path` gets when it's renamed to `name`, or why it can't be called that.
/// Doesn't look at the disk, so the name may still be taken.
pub fn renamed_path(path: &Path, name: &str) -> Result<PathBuf> {
    let refuse = |why: &str| Err(Error::Rename(why.to_owned()));
    let mut name = name.trim();
    if name == file_title(path) {
        return Ok(path.to_owned());
    }
    let extension = path.extension().and_then(|e| e.to_str());
    if let Some(extension) = extension {
        // Typed out of habit. The extension is added below.
        name = match name.rsplit_once('.') {
            Some((stem, typed)) if typed.eq_ignore_ascii_case(extension) => stem.trim_end(),
            _ => name,
        };
    }
    if name.is_empty() {
        return refuse("Enter a name");
    }
    if name.contains('/') {
        return refuse("A file name can't contain /");
    }
    if cfg!(windows)
        && let Some(c) = name.chars().find(|c| r#"\:*?"<>|"#.contains(*c))
    {
        return refuse(&format!("A file name can't contain {c}"));
    }
    if name.chars().any(char::is_control) {
        return refuse("A file name can't contain line breaks or other invisible characters");
    }
    let file_name = match extension {
        Some(extension) => format!("{name}.{extension}"),
        None => name.to_owned(),
    };
    if file_name.len() > MAX_NAME_BYTES {
        return refuse("This name is too long");
    }
    Ok(path.with_file_name(file_name))
}

/// Renames the library track `id`, and its file, to `name`. Returns `None` if that is its name
/// already.
///
/// Its playlist entries, volume and previous cover move along. The contents of the file, such as
/// the title stored in it, don't change. Never replaces another file.
pub fn rename_song(
    lib: &mut Library,
    paths: &DataPaths,
    id: TrackId,
    name: &str,
) -> Result<Option<SongRename>> {
    let track = lib.track(id)?.ok_or(Error::TrackNotFound(id))?;
    let to = renamed_path(&track.path, name)?;
    if to == track.path {
        return Ok(None);
    }
    move_song(lib, paths, track, to).map(Some)
}

/// Gives a song back exactly the file name it had before `rename`.
pub fn undo_song_rename(
    lib: &mut Library,
    paths: &DataPaths,
    rename: &SongRename,
) -> Result<SongRename> {
    let track = lib
        .track(rename.track)?
        .filter(|track| track.path == rename.to)
        .ok_or_else(|| Error::Rename("The song was renamed or removed since".to_owned()))?;
    move_song(lib, paths, track, rename.from.clone())
}

fn move_song(
    lib: &mut Library,
    paths: &DataPaths,
    track: Track,
    to: PathBuf,
) -> Result<SongRename> {
    // A cover change replaces the file at its path, which would bring back the old name.
    let _lock = lock_covers(paths)?;
    let from = track.path;
    let (old, new) = (path_to_str(&from)?, path_to_str(&to)?);

    let tx = lib
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    // What is still stored about a file of that name is about one that is gone, or renaming fails.
    for sql in [
        "DELETE FROM tracks WHERE path = ?1",
        "DELETE FROM song_volumes WHERE path = ?1",
        "DELETE FROM previous_covers WHERE path = ?1",
    ] {
        tx.execute(sql, params![new])?;
    }
    for sql in [
        "UPDATE tracks SET path = ?2 WHERE path = ?1",
        "UPDATE song_volumes SET path = ?2 WHERE path = ?1",
        "UPDATE previous_covers SET path = ?2 WHERE path = ?1",
        "UPDATE playlist_entries SET path = ?2 WHERE path = ?1",
    ] {
        tx.execute(sql, params![old, new])?;
    }
    // Last, so that a failure before or here leaves everything as it was.
    rename_file(&from, &to).map_err(|err| Error::Rename(explain(&err)))?;
    if let Err(err) = tx.commit() {
        let _ = rename_file(&to, &from);
        return Err(err.into());
    }
    // The rename itself reaches the disk with the directory. Not all filesystems support this.
    if let Some(Ok(dir)) = to.parent().map(fs::File::open) {
        let _ = dir.sync_all();
    }
    // A song without a stored title is stored under its file's name. The next scan would skip the
    // file, because its size and time are the same. If this fails, only that title is out of date.
    let _ = scanner::reindex_file(&to, lib, &paths.covers_dir);
    Ok(SongRename {
        track: track.id,
        from,
        to,
    })
}

fn explain(err: &IoError) -> String {
    match err.kind() {
        ErrorKind::AlreadyExists => "Another file in this folder already has this name".to_owned(),
        ErrorKind::NotFound => "The song's file isn't there anymore".to_owned(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            "Wrenn isn't allowed to rename files in this folder".to_owned()
        }
        ErrorKind::InvalidFilename => "This name is too long".to_owned(),
        ErrorKind::InvalidInput => "This drive doesn't allow that name".to_owned(),
        _ => err.to_string(),
    }
}

/// Renames `from` to `to`, failing with [`ErrorKind::AlreadyExists`] if there is a file at `to`.
fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match rename_noreplace(from, to) {
        // On drives that ignore case, "song" is already there when it's renamed to "Song".
        Err(err) if err.kind() == ErrorKind::AlreadyExists && only_case_differs(from, to) => {
            fs::rename(from, to)
        }
        result => result,
    }
}

/// Whether both paths lead to the same file and only differ in upper and lower case.
fn only_case_differs(from: &Path, to: &Path) -> bool {
    let lower = |path: &Path| path.to_str().map(str::to_lowercase);
    let real = |path: &Path| fs::canonicalize(path).ok();
    let is_listed = |path: &Path| {
        // The exact name, which a drive that ignores case would find under any spelling.
        path.parent()
            .and_then(|dir| fs::read_dir(dir).ok())
            .is_some_and(|mut dir| {
                dir.any(|entry| {
                    entry.is_ok_and(|e| Some(e.file_name().as_os_str()) == path.file_name())
                })
            })
    };
    lower(from) == lower(to) && real(from).is_some() && real(to).is_some() && !is_listed(to)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;

    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Some network and older drives can't do this in one step.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => check_and_rename(from, to),
        result => Ok(result?),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    check_and_rename(from, to)
}

fn check_and_rename(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(name: &str) -> std::result::Result<PathBuf, String> {
        renamed_path(Path::new("/music/01 - Hello.MP3"), name).map_err(|e| e.to_string())
    }

    #[test]
    fn the_name_becomes_the_file_name_and_keeps_the_extension() {
        assert_eq!(renamed("Goodbye").unwrap(), Path::new("/music/Goodbye.MP3"));
        assert_eq!(
            renamed("  Шома тигр ").unwrap(),
            Path::new("/music/Шома тигр.MP3")
        );
        assert_eq!(renamed("Vol. 2").unwrap(), Path::new("/music/Vol. 2.MP3"));
        assert_eq!(
            renamed("Goodbye.mp3").unwrap(),
            Path::new("/music/Goodbye.MP3")
        );
        assert_eq!(
            renamed("01 - Hello").unwrap(),
            Path::new("/music/01 - Hello.MP3")
        );
        assert_eq!(renamed("..").unwrap(), Path::new("/music/...MP3"));
    }

    #[test]
    fn windows_refuses_more_names() {
        for name in ["What?", "a:b", r"a\b", "\"Hi\""] {
            assert_eq!(renamed(name).is_err(), cfg!(windows), "{name:?}");
        }
    }

    #[test]
    fn names_a_file_cannot_have_are_refused() {
        for name in ["", "   ", ".mp3", "AC/DC", "../x", "a\nb", "a\0b"] {
            assert!(renamed(name).is_err(), "{name:?}");
        }
        assert!(renamed(&"ш".repeat(125)).is_ok());
        assert!(renamed(&"ш".repeat(126)).is_err());
    }
}
