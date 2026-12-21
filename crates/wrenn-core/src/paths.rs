//! Data and cache path resolution (`--data-dir` and XDG defaults) and lexical path helpers.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Resolved on-disk paths for Wrenn's SQLite database and cover thumbnail cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    /// Path to Wrenn's SQLite library database (`library.db`).
    pub db_path: PathBuf,
    /// Directory holding cached cover art thumbnails (`covers/`).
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

    /// Resolves data paths from CLI arguments, falling back to XDG defaults when `--data-dir`
    /// is not provided.
    pub fn resolve(extra_args: &[String]) -> Self {
        match parse_data_dir_arg(extra_args) {
            Some(dir) => Self::from_data_dir(dir),
            None => Self::xdg_default(),
        }
    }
}

/// Extracts `--data-dir <dir>` or `--data-dir=<dir>` from CLI arguments.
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

/// Resolves `path` against `cwd` (when `path` is relative) and normalizes `.` and `..` segments
/// lexically without touching the filesystem.
pub fn resolve_absolute_path(path: &Path, cwd: Option<&Path>) -> PathBuf {
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(dir) = cwd {
        dir.join(path)
    } else {
        path.to_path_buf()
    };
    clean_lexical_path(&resolved)
}

/// Normalizes `.` and `..` path components lexically without requiring the path to exist on disk.
pub fn clean_lexical_path(path: &Path) -> PathBuf {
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

/// Returns the user's home directory from `$HOME`, if set and non-empty.
pub fn home_dir() -> Option<PathBuf> {
    non_empty_env("HOME").map(PathBuf::from)
}

fn non_empty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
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
    fn resolves_and_cleans_lexical_paths() {
        assert_eq!(
            resolve_absolute_path(Path::new("./a/../b/./c"), Some(Path::new("/work/dir"))),
            PathBuf::from("/work/dir/b/c")
        );
        assert_eq!(
            resolve_absolute_path(Path::new("/abs/x/../y/"), Some(Path::new("/work/dir"))),
            PathBuf::from("/abs/y")
        );
    }
}
