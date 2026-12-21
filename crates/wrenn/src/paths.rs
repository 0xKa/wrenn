//! Display path helpers and CLI launch-argument (`file://` / path) parsing for the desktop app.
//!
//! Data directory resolution (`DataPaths`, XDG defaults, `--data-dir`) lives in
//! `wrenn_core::paths` and is re-exported here.

use std::path::{Component, Path, PathBuf};

pub use wrenn_core::paths::{DataPaths, parse_data_dir_arg};
use wrenn_core::paths::{clean_lexical_path, home_dir, resolve_absolute_path};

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
    Some(resolve_absolute_path(Path::new(raw), cwd))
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

#[cfg(test)]
mod tests {
    use super::*;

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
