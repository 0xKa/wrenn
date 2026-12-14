//! `wrenn --version`. See docs/releasing.md.

/// `wrenn <version>` for a tagged release build, or `wrenn <version> (<git describe>)` for any
/// other build from a git checkout, so a bug report names the exact commit.
pub fn version_line() -> String {
    format_version(env!("CARGO_PKG_VERSION"), option_env!("WRENN_GIT_DESCRIBE"))
}

/// Whether the app's arguments ask for the version (`--version` or `-V`).
pub fn wants_version(args: &[String]) -> bool {
    args.iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--version" || arg == "-V")
}

fn format_version(version: &str, describe: Option<&str>) -> String {
    match describe {
        Some(describe) if describe != format!("v{version}") => {
            format!("wrenn {version} ({describe})")
        }
        _ => format!("wrenn {version}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{format_version, wants_version};

    #[test]
    fn tagged_release_prints_only_the_version() {
        assert_eq!(format_version("0.1.0", Some("v0.1.0")), "wrenn 0.1.0");
        assert_eq!(format_version("0.1.0", None), "wrenn 0.1.0");
    }

    #[test]
    fn other_builds_name_the_commit() {
        assert_eq!(
            format_version("0.2.0", Some("v0.1.0-4-g3fd2147")),
            "wrenn 0.2.0 (v0.1.0-4-g3fd2147)"
        );
        assert_eq!(
            format_version("0.1.0", Some("3fd2147")),
            "wrenn 0.1.0 (3fd2147)"
        );
    }

    #[test]
    fn version_flag_is_recognized_before_the_separator_only() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(wants_version(&args(&["--version"])));
        assert!(wants_version(&args(&["--data-dir", "/tmp/x", "-V"])));
        assert!(!wants_version(&args(&["song.flac"])));
        assert!(!wants_version(&args(&["--", "--version"])));
    }
}
