//! Records `git describe` for `wrenn --version` (see `src/version.rs` and docs/releasing.md).
//!
//! Outside a git checkout, such as a source tarball, nothing is recorded and the version is the
//! `Cargo.toml` version alone.
//!
//! On Windows, it also puts the app icon in `wrenn.exe`, and the name that Task Manager shows.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    add_windows_resources();

    // Rerun when HEAD moves (a commit or a checkout) or tags change. Only existing paths are
    // watched: Cargo reruns a build script on every build when a watched path is missing.
    if let Some(git_dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        let common_dir = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .unwrap_or_else(|| git_dir.clone());
        let mut watched = vec![
            format!("{git_dir}/HEAD"),
            format!("{common_dir}/packed-refs"),
            format!("{common_dir}/refs/tags"),
        ];
        if let Some(head_ref) = git(&["symbolic-ref", "-q", "HEAD"]) {
            watched.push(format!("{common_dir}/{head_ref}"));
        }
        for path in watched.iter().filter(|path| Path::new(path).exists()) {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    if let Some(describe) = git(&["describe", "--tags", "--match", "v[0-9]*", "--always"]) {
        println!("cargo:rustc-env=WRENN_GIT_DESCRIBE={describe}");
    }
}

#[cfg(windows)]
fn add_windows_resources() {
    const ICON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons/wrenn.ico");
    println!("cargo:rerun-if-changed={ICON}");
    winresource::WindowsResource::new()
        // `src/main.rs` asks for the icon by this number.
        .set_icon_with_id(ICON, "1")
        .set("ProductName", "Wrenn")
        .set("FileDescription", "Wrenn")
        .compile()
        .expect("add the icon to wrenn.exe");
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
