//! Data and cache path resolution (`--data-dir` and XDG defaults) and display path helpers.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Resolved on-disk paths for Wrenn's SQLite database and cover thumbnail cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    pub db_path: PathBuf,
    pub covers_dir: PathBuf,
}

impl DataPaths {
    /// Stores both `library.db` and `covers/` directly under `dir` (for `--data-dir` and tests).
    pub fn from_data_dir(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        Self {
            db_path: dir.join("library.db"),
            covers_dir: dir.join("covers"),
        }
    }

    /// Resolves XDG data and cache locations:
    /// - `$XDG_DATA_HOME/wrenn/library.db` (default `~/.local/share/wrenn/library.db`)
    /// - `$XDG_CACHE_HOME/wrenn/covers/` (default `~/.cache/wrenn/covers/`)
    pub fn xdg_default() -> Self {
        let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
        let data_home = non_empty_env("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let cache_home = non_empty_env("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cache"));
        Self {
            db_path: data_home.join("wrenn").join("library.db"),
            covers_dir: cache_home.join("wrenn").join("covers"),
        }
    }

    /// Resolves data paths from CLI extra args, falling back to XDG defaults when `--data-dir`
    /// is not provided.
    pub fn resolve(extra_args: &[String]) -> Self {
        match parse_data_dir_arg(extra_args) {
            Some(dir) => Self::from_data_dir(dir),
            None => Self::xdg_default(),
        }
    }
}

/// Extracts `--data-dir <dir>` or `--data-dir=<dir>` from Rune's extra CLI arguments.
pub fn parse_data_dir_arg(args: &[String]) -> Option<PathBuf> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--data-dir" {
            return iter.next().filter(|v| !v.is_empty()).map(PathBuf::from);
        }
        if let Some(rest) = arg.strip_prefix("--data-dir=")
            && !rest.is_empty()
        {
            return Some(PathBuf::from(rest));
        }
    }
    None
}

/// Formats a folder path compactly for toasts, keeping up to the last two path components
/// (for example `/home/user/Music/Jazz` -> `Music/Jazz`).
pub fn short_folder_label(path: &Path) -> String {
    let normal: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    match normal.as_slice() {
        [] => path.display().to_string(),
        [only] => only.clone(),
        [.., parent, leaf] => format!("{parent}/{leaf}"),
    }
}

/// Returns the folder basename for display, falling back to the full path string.
pub fn folder_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

/// Replaces the user's home directory prefix with `~` for compact UI display.
pub fn tilde_path(path: &Path) -> String {
    if let Some(home) = home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        if rel.as_os_str().is_empty() {
            return "~".to_owned();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

/// Resolves dropped files or folders into a deduplicated list of directories to add and scan.
///
/// For existing files (or paths that look like files with an extension), uses the parent
/// directory; directories are kept as-is.
pub fn dropped_paths_to_folders(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for path in paths {
        let folder = if path.is_dir() {
            Some(path.clone())
        } else if path.is_file() {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        } else if path.extension().is_some() {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        } else {
            Some(path.clone())
        };
        if let Some(dir) = folder
            && !folders.iter().any(|existing| existing == &dir)
        {
            folders.push(dir);
        }
    }
    folders
}

fn non_empty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

fn home_dir() -> Option<PathBuf> {
    non_empty_env("HOME").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_data_dir_both_forms() {
        let args = vec![
            "--foo".to_owned(),
            "--data-dir".to_owned(),
            "/tmp/wrenn-test".to_owned(),
        ];
        assert_eq!(
            parse_data_dir_arg(&args),
            Some(PathBuf::from("/tmp/wrenn-test"))
        );

        let eq_args = vec!["--data-dir=/tmp/wrenn-eq".to_owned()];
        assert_eq!(
            parse_data_dir_arg(&eq_args),
            Some(PathBuf::from("/tmp/wrenn-eq"))
        );

        assert_eq!(parse_data_dir_arg(&[]), None);
    }

    #[test]
    fn from_data_dir_places_db_and_covers_under_one_root() {
        let paths = DataPaths::from_data_dir("/tmp/wrenn-run");
        assert_eq!(paths.db_path, PathBuf::from("/tmp/wrenn-run/library.db"));
        assert_eq!(paths.covers_dir, PathBuf::from("/tmp/wrenn-run/covers"));
    }

    #[test]
    fn short_folder_label_keeps_last_two_components() {
        assert_eq!(
            short_folder_label(Path::new("/home/user/Music/Jazz")),
            "Music/Jazz"
        );
        assert_eq!(short_folder_label(Path::new("/Music")), "Music");
    }

    #[test]
    fn dropped_paths_resolve_files_to_parent_and_deduplicate() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Jazz");
        std::fs::create_dir_all(&dir).unwrap();
        let file_a = dir.join("01.flac");
        let file_b = dir.join("02.flac");
        std::fs::write(&file_a, b"").unwrap();
        std::fs::write(&file_b, b"").unwrap();

        let resolved = dropped_paths_to_folders(&[file_a, file_b, dir.clone()]);
        assert_eq!(resolved, vec![dir]);
    }
}
