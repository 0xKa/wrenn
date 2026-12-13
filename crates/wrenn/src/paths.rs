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

/// Extracts positional file/folder paths and `file://` URLs from Rune's extra CLI arguments
/// (ignoring `--data-dir` and any unknown `--flag` arguments before `--`).
pub fn parse_launch_paths(args: &[String]) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().ok();
    parse_launch_paths_with_cwd(args, cwd.as_deref())
}

fn parse_launch_paths_with_cwd(args: &[String], cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut iter = args.iter();
    let mut after_double_dash = false;
    while let Some(arg) = iter.next() {
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if arg == "--data-dir" {
                let _ = iter.next();
                continue;
            }
            if arg.starts_with("--data-dir=") || arg.starts_with('-') {
                continue;
            }
        }
        if let Some(path) = decode_cli_path_arg(arg, cwd) {
            out.push(path);
        }
    }
    out
}

/// Converts a single CLI positional argument (local filesystem path or `file://` URL) into an
/// absolute, lexically cleaned [`PathBuf`]. Non-file URI schemes (such as `https://`) return
/// `None`.
pub fn decode_cli_path_arg(raw: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(raw, "file://") {
        let path_part =
            if let Some(after_localhost) = strip_ascii_prefix_ignore_case(rest, "localhost/") {
                format!("/{after_localhost}")
            } else {
                rest.to_owned()
            };
        let decoded = percent_decode(&path_part);
        if decoded.is_empty() {
            return None;
        }
        return Some(clean_lexical_path(Path::new(&decoded)));
    }
    // Reject non-file URI schemes (e.g. `http://`, `smb://`).
    if raw.contains("://") {
        return None;
    }
    let p = Path::new(raw);
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(dir) = cwd {
        dir.join(p)
    } else {
        p.to_path_buf()
    };
    Some(clean_lexical_path(&resolved))
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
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

fn clean_lexical_path(path: &Path) -> PathBuf {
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

    #[test]
    fn parses_launch_paths_with_file_urls_percent_encoding_and_flags() {
        let args: Vec<String> = vec![
            "--data-dir",
            "/tmp/data",
            "--unknown-flag",
            "file:///home/user/Music/Bj%C3%B6rk/01%20-%20Caf%C3%A9.flac",
            "file://localhost/tmp/mix.wrenn",
            "https://example.com/stream.mp3",
            "./relative/../song.mp3",
            "--",
            "-leading-dash.flac",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();

        let parsed = parse_launch_paths_with_cwd(&args, Some(Path::new("/work/dir")));
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/home/user/Music/Björk/01 - Café.flac"),
                PathBuf::from("/tmp/mix.wrenn"),
                PathBuf::from("/work/dir/song.mp3"),
                PathBuf::from("/work/dir/-leading-dash.flac"),
            ]
        );
    }
}
