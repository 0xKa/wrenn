//! Data and cache path resolution (`--data-dir` and XDG defaults) and lexical path helpers.

#[cfg(unix)]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::model::CoverId;

/// Resolved on-disk paths for Wrenn's SQLite database, cover thumbnail cache and replaced covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    /// Path to Wrenn's SQLite library database (`library.db`).
    pub db_path: PathBuf,
    /// Directory holding cached cover art thumbnails (`covers/`).
    pub covers_dir: PathBuf,
    /// Directory holding the original pictures of replaced covers (`previous-covers/`). Unlike the
    /// thumbnails these can't be made again, so they live next to the database, not in the cache.
    pub previous_covers_dir: PathBuf,
}

impl DataPaths {
    /// Stores `library.db`, `previous-covers/` and `covers/` directly under `dir` (for `--data-dir` and tests).
    pub fn from_data_dir(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        Self {
            db_path: dir.join("library.db"),
            covers_dir: dir.join("covers"),
            previous_covers_dir: dir.join("previous-covers"),
        }
    }

    /// The user's own data and cache locations: `%LOCALAPPDATA%\wrenn` on Windows, the XDG
    /// directories everywhere else.
    pub fn user_default() -> Self {
        if cfg!(windows) {
            Self::windows_default(non_empty_env("LOCALAPPDATA"), home_dir())
        } else {
            Self::xdg_default()
        }
    }

    /// Stores everything under `wrenn` in the local app data folder, which Windows doesn't sync
    /// between computers. The thumbnails are in a `cache` folder of their own.
    fn windows_default(local_app_data: Option<OsString>, home: Option<PathBuf>) -> Self {
        let root = local_app_data
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                home.unwrap_or_else(|| PathBuf::from("."))
                    .join("AppData")
                    .join("Local")
            })
            .join("wrenn");
        Self {
            db_path: root.join("library.db"),
            covers_dir: root.join("cache").join("covers"),
            previous_covers_dir: root.join("previous-covers"),
        }
    }

    /// Resolves XDG data and cache locations:
    /// - `$XDG_DATA_HOME/wrenn/library.db` (default `~/.local/share/wrenn/library.db`), with
    ///   `previous-covers/` beside it
    /// - `$XDG_CACHE_HOME/wrenn/covers/` (default `~/.cache/wrenn/covers/`)
    fn xdg_default() -> Self {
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
            previous_covers_dir: data_home.join("wrenn").join("previous-covers"),
        }
    }

    /// Where the thumbnail of a cover is.
    pub fn cover_path(&self, cover: &CoverId) -> PathBuf {
        self.covers_dir.join(format!("{}.jpg", cover.as_str()))
    }

    /// Where a song is decoded to while its loudness is measured. It lives beside the thumbnails, and
    /// always has the same name, so a file left behind by a crash is overwritten.
    pub fn loudness_scratch(&self) -> PathBuf {
        self.covers_dir.with_file_name("loudness.pcm")
    }

    /// Resolves data paths from CLI arguments, falling back to [`Self::user_default`] when
    /// `--data-dir` is not provided.
    pub fn resolve(extra_args: &[String]) -> Self {
        match parse_data_dir_arg(extra_args) {
            Some(dir) => Self::from_data_dir(dir),
            None => Self::user_default(),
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

/// Converts a single CLI positional argument (local filesystem path or `file://` URL) into an
/// absolute, lexically cleaned [`PathBuf`]. Non-file URI schemes (such as `https://`) return
/// `None`.
pub fn decode_cli_path_arg(raw: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(raw, "file://") {
        let decoded = decode_file_url(rest, cfg!(windows));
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

/// Turns what follows `file://` in a URL into a path. On Windows the path in `file:///C:/Music`
/// starts at the drive, not at the slash before it.
pub(crate) fn decode_file_url(rest: &str, windows: bool) -> String {
    let decoded = match strip_ascii_prefix_ignore_case(rest, "localhost/") {
        Some(after_localhost) => percent_decode(&format!("/{after_localhost}")),
        None => percent_decode(rest),
    };
    match decoded.strip_prefix('/') {
        Some(path) if windows && looks_like_windows_drive(path) => path.to_owned(),
        _ => decoded,
    }
}

/// Whether `s` starts with a drive, such as `C:\` or `C:/`.
pub(crate) fn looks_like_windows_drive(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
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

/// Maximum Unix domain socket path length in bytes (`sun_path` minus the NUL terminator:
/// 107 bytes on Linux and Windows, 103 bytes on BSD/macOS).
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = if cfg!(any(target_os = "linux", windows)) {
    107
} else {
    103
};

/// Validates that `path` fits within the OS Unix domain socket `sun_path` byte limit.
pub fn validate_unix_socket_path_len(path: &Path) -> io::Result<()> {
    let len = path.as_os_str().len();
    if len > MAX_UNIX_SOCKET_PATH_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "control socket path exceeds Unix {MAX_UNIX_SOCKET_PATH_BYTES}-byte limit ({len} bytes): {}",
                path.display()
            ),
        ));
    }
    Ok(())
}

/// Resolved Unix domain control socket path and ownership policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlSocketPath {
    /// Full path to `control.sock`.
    pub path: PathBuf,
    /// `true` when using the runtime directory (`$XDG_RUNTIME_DIR/wrenn` or `/tmp/wrenn-<uid>`),
    /// which must be a mode-0700 directory owned by the current user.
    pub private_dir: bool,
}

impl ControlSocketPath {
    /// Resolves the control socket location:
    /// - `<data-dir>/control.sock` when `--data-dir` is set,
    /// - `$XDG_RUNTIME_DIR/wrenn/control.sock` otherwise, or
    /// - `/tmp/wrenn-<uid>/control.sock` if `XDG_RUNTIME_DIR` is unset or empty.
    ///
    /// On Windows it is next to the library instead, in a folder only the user can open.
    #[cfg(windows)]
    pub fn resolve(data_dir: Option<&Path>) -> io::Result<Self> {
        let path = match data_dir {
            Some(dir) => dir.join("control.sock"),
            None => DataPaths::user_default()
                .db_path
                .with_file_name("control.sock"),
        };
        Ok(Self {
            path,
            private_dir: false,
        })
    }

    #[cfg(unix)]
    pub fn resolve(data_dir: Option<&Path>) -> io::Result<Self> {
        let runtime_dir = non_empty_env("XDG_RUNTIME_DIR");
        let uid = if data_dir.is_none() && runtime_dir.is_none() {
            current_uid()?
        } else {
            0
        };
        Ok(Self::resolve_with(data_dir, runtime_dir.as_deref(), uid))
    }

    #[cfg(unix)]
    fn resolve_with(data_dir: Option<&Path>, xdg_runtime_dir: Option<&OsStr>, uid: u32) -> Self {
        if let Some(dir) = data_dir {
            return Self {
                path: dir.join("control.sock"),
                private_dir: false,
            };
        }
        if let Some(runtime_dir) = xdg_runtime_dir.filter(|v| !v.is_empty()) {
            return Self {
                path: PathBuf::from(runtime_dir)
                    .join("wrenn")
                    .join("control.sock"),
                private_dir: true,
            };
        }
        Self {
            path: PathBuf::from(format!("/tmp/wrenn-{uid}")).join("control.sock"),
            private_dir: true,
        }
    }

    /// Returns the lock file path (`control.lock`) in the same directory as the socket.
    pub fn lock_path(&self) -> PathBuf {
        self.path.with_extension("lock")
    }

    /// Validates that the socket path fits within the Unix `sun_path` byte limit.
    pub fn validate_path_len(&self) -> io::Result<()> {
        validate_unix_socket_path_len(&self.path)
    }

    /// Creates/verifies the socket's parent directory before binding on the server.
    ///
    /// For runtime directories (`$XDG_RUNTIME_DIR/wrenn` and `/tmp/wrenn-<uid>`), creates the
    /// directory with mode `0o700` and refuses to use it if it already exists as a symlink or is
    /// owned by another user.
    pub fn prepare_dir_for_server(&self) -> io::Result<()> {
        let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) else {
            return Ok(());
        };
        #[cfg(unix)]
        if self.private_dir {
            return ensure_private_socket_dir(parent, current_uid()?, true);
        }
        std::fs::create_dir_all(parent)
    }

    /// Validates the socket's parent directory before connecting from a client.
    ///
    /// Returns `io::ErrorKind::NotFound` if the private directory does not exist yet (which the
    /// client treats as "not running"), and `io::ErrorKind::PermissionDenied` if it exists as a
    /// symlink or is owned by another user.
    pub fn validate_dir_for_client(&self) -> io::Result<()> {
        #[cfg(unix)]
        if self.private_dir
            && let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty())
        {
            return ensure_private_socket_dir(parent, current_uid()?, false);
        }
        Ok(())
    }
}

/// Returns the current process's effective Unix user ID without using `unsafe`.
#[cfg(unix)]
pub fn current_uid() -> io::Result<u32> {
    use std::os::unix::fs::MetadataExt;

    if let Ok(meta) = std::fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    let output = std::process::Command::new("id").arg("-u").output()?;
    if !output.status.success() {
        return Err(io::Error::other("failed to determine current user id"));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse::<u32>()
        .map_err(|_| io::Error::other("invalid user id returned by `id -u`"))
}

#[cfg(unix)]
fn ensure_private_socket_dir(dir: &Path, expected_uid: u32, create: bool) -> io::Result<()> {
    use std::fs::{self, DirBuilder, Permissions};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("refusing to use {}: not a directory", dir.display()),
                ));
            }
            if meta.uid() != expected_uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "refusing to use {}: not owned by current user",
                        dir.display()
                    ),
                ));
            }
            if create && (meta.mode() & 0o777) != 0o700 {
                fs::set_permissions(dir, Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if !create {
                return Err(err);
            }
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            let meta = fs::symlink_metadata(dir)?;
            if !meta.file_type().is_dir() || meta.uid() != expected_uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "refusing to use {}: unexpected ownership or type",
                        dir.display()
                    ),
                ));
            }
            if (meta.mode() & 0o777) != 0o700 {
                fs::set_permissions(dir, Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Returns the user's home directory from `$HOME` (`%USERPROFILE%` on Windows), if set and
/// non-empty.
pub fn home_dir() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    non_empty_env(name).map(PathBuf::from)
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
        assert_eq!(
            paths.previous_covers_dir,
            PathBuf::from("/tmp/wrenn-run/previous-covers")
        );
    }

    #[test]
    fn windows_keeps_everything_in_local_app_data() {
        let root = Path::new("local").join("wrenn");
        let paths = DataPaths::windows_default(Some("local".into()), None);
        assert_eq!(paths.db_path, root.join("library.db"));
        assert_eq!(paths.previous_covers_dir, root.join("previous-covers"));
        assert_eq!(paths.covers_dir, root.join("cache").join("covers"));
        assert_eq!(
            paths.loudness_scratch(),
            root.join("cache").join("loudness.pcm")
        );

        let fallback = DataPaths::windows_default(None, Some("home".into()));
        let local = Path::new("home").join("AppData").join("Local");
        assert_eq!(fallback.db_path, local.join("wrenn").join("library.db"));
    }

    #[test]
    fn file_urls_on_windows_start_at_the_drive() {
        let decode = |rest| decode_file_url(rest, true);
        assert_eq!(decode("/C:/My%20Music/a.mp3"), "C:/My Music/a.mp3");
        assert_eq!(decode("/C%3A/a.mp3"), "C:/a.mp3");
        assert_eq!(decode("localhost/D:/a.mp3"), "D:/a.mp3");
        assert_eq!(decode("/music/a.mp3"), "/music/a.mp3");
        assert_eq!(decode_file_url("/C:/a.mp3", false), "/C:/a.mp3");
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

    #[cfg(unix)]
    #[test]
    fn resolves_control_socket_for_data_dir_xdg_and_tmp_fallback() {
        let with_dir = ControlSocketPath::resolve_with(
            Some(Path::new("/tmp/my-data")),
            Some(OsStr::new("/run/user/1000")),
            1000,
        );
        assert_eq!(with_dir.path, PathBuf::from("/tmp/my-data/control.sock"));
        assert!(!with_dir.private_dir);

        let with_xdg =
            ControlSocketPath::resolve_with(None, Some(OsStr::new("/run/user/1000")), 1000);
        assert_eq!(
            with_xdg.path,
            PathBuf::from("/run/user/1000/wrenn/control.sock")
        );
        assert!(with_xdg.private_dir);

        let fallback = ControlSocketPath::resolve_with(None, None, 1000);
        assert_eq!(fallback.path, PathBuf::from("/tmp/wrenn-1000/control.sock"));
        assert!(fallback.private_dir);

        let empty_xdg = ControlSocketPath::resolve_with(None, Some(OsStr::new("")), 4242);
        assert_eq!(
            empty_xdg.path,
            PathBuf::from("/tmp/wrenn-4242/control.sock")
        );
        assert!(empty_xdg.private_dir);
    }

    #[cfg(unix)]
    #[test]
    fn private_socket_dir_enforces_0700_ownership_and_rejects_symlinks() {
        use std::os::unix::fs::{MetadataExt, symlink};

        let tmp = tempfile::tempdir().unwrap();
        let uid = current_uid().unwrap();

        let dir = tmp.path().join("wrenn-runtime");
        // Client sees NotFound before creation.
        assert_eq!(
            ensure_private_socket_dir(&dir, uid, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );

        // Server creates it with mode 0700.
        ensure_private_socket_dir(&dir, uid, true).unwrap();
        let meta = std::fs::symlink_metadata(&dir).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o700);
        assert_eq!(meta.uid(), uid);

        // Client validates existing owned dir.
        ensure_private_socket_dir(&dir, uid, false).unwrap();

        // Refuses when owned by another UID.
        let wrong_uid = uid.wrapping_add(1);
        assert_eq!(
            ensure_private_socket_dir(&dir, wrong_uid, true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            ensure_private_socket_dir(&dir, wrong_uid, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );

        // Refuses symlinks even when owned by the current user.
        let link = tmp.path().join("wrenn-link");
        symlink(&dir, &link).unwrap();
        assert_eq!(
            ensure_private_socket_dir(&link, uid, true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            ensure_private_socket_dir(&link, uid, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_unix_socket_paths_over_sun_path_limit() {
        let short = PathBuf::from("/tmp/wrenn-test/control.sock");
        assert!(validate_unix_socket_path_len(&short).is_ok());

        let long = PathBuf::from(format!("/tmp/{}/control.sock", "a".repeat(120)));
        let err = validate_unix_socket_path_len(&long).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("byte limit"), "err={err}");
    }
}
