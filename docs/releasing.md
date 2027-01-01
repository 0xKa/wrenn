# Releasing

Every release is a GitHub release with a Linux tarball, and an installer and zip for Windows. The
`0.x` releases were pre-releases. From `1.0.0` on they are full releases. A license, a final app ID,
AppStream metadata and Flatpak are still to come.

## Versions

- One version for the whole workspace: `[workspace.package] version` in the root `Cargo.toml`.
  Every crate inherits it.
- **Minor** (`1.1.0`): new features or changes users would notice.
- **Patch** (`1.0.1`): fixes only.
- **Major** (`2.0.0`): only when the user asks for it.
- No `-alpha` or `-rc` suffixes.
- Tags are annotated, named `v<version>`, and only ever on `main`.
- Release when `main` holds a set of changes you have tried on the desktop. Not after every PR.
- **Formats people depend on.** Once released, the SQLite library schema (the `MIGRATIONS` list in
  `crates/wrenn-core/src/library.rs`) and the `.wrenn` format (`WRENN_PLAYLIST_VERSION` in
  `crates/wrenn-core/src/playlist_format.rs`) only move forward with a migration or a version bump.
  A release that changes either says so in its notes.

`wrenn --version` prints `wrenn <version>` for a tagged release build, and
`wrenn <version> (<git describe>)` for any other build from a git checkout, such as
`wrenn 0.2.0 (v0.1.0-4-g3fd2147)`. `crates/wrenn/build.rs` records `git describe`.

## Changelog

`CHANGELOG.md` keeps an `## Unreleased` section at the top. Right after a release it says `None.`,
and the first change after that replaces `None.` with its entry. Each released version has a section
headed `## <version> - <YYYY-MM-DD>`, with its entries grouped under `### Added`, `### Changed`,
`### Fixed` and `### Removed`, in that order. Entries describe what a person using Wrenn notices,
not how the code changed. That section becomes the GitHub release notes.

## Steps

1. **Check main is ready:** `scripts/release preflight <version>`. It is read-only. It checks that
   you are on a clean `main` equal to `origin/main`, that CI passed on that commit, that the version
   is higher than the last tag and not lower than `Cargo.toml`, that the tag and GitHub release
   don't exist yet, and that `## Unreleased` has entries and no leftover `None.`.
2. **Finish the changelog:** make `## Unreleased` complete and grouped, and commit it alone as
   `Update the changelog for <version>`.
3. **Prepare:** `scripts/release prepare <version>`. It repeats the preflight (allowing local
   commits such as the changelog update), then runs formatting, `rune check`, clippy,
   `cargo test --workspace`, `scripts/mpris-test` and `scripts/snaps`, all at low priority. Then it
   sets the version in `Cargo.toml`, updates only Wrenn's own crates in `Cargo.lock` (never
   dependencies or Rune), dates the changelog section under a new `## Unreleased` that says
   `None.`, commits `Release <version>` and creates the annotated tag `v<version>`. It takes several minutes. If anything fails, it stops and leaves
   `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` as they were. Nothing is pushed.
4. **Preview the notes:** `scripts/release notes <version>` prints the release body.
5. **Publish:** `git push --atomic origin main v<version>`. The tag starts
   `.github/workflows/release.yml`.

To undo a prepared release before publishing it:

```sh
git tag -d v<version> && git reset --keep origin/main
```

Never move or delete a tag after it is pushed. Fix forward with the next patch version.

## The release workflow

`.github/workflows/release.yml` runs on `v*` tags. The `release` job makes the Linux files, `windows`
runs `windows.yml` for the Windows files (`docs/windows.md`), and `publish` starts when both have
passed, so a release never has only half of its files.

1. `scripts/release verify-tag <version>`: the tag is annotated and on the checked-out commit,
   and `Cargo.toml` and `CHANGELOG.md` match it.
2. The same checks as CI, then `cargo build --release --locked -p wrenn`.
3. `scripts/release package <version> dist`: checks that the binary reports exactly
   `wrenn <version>`, then builds `wrenn-<version>-linux-x86_64.tar.gz` and its `.sha256`.
4. `publish`: `scripts/release notes <version> --dist dist` writes the body: the changelog section, an
   Install section for Linux and Windows, and the SHA-256 of every file. The Install section calls
   `0.x` versions development builds.
5. `gh release create` titled `Wrenn <version>`, marked pre-release for every `0.x` version. It
   then downloads the uploaded files and checks their SHA-256.

Pushes to `main` run the same workflow without publishing. Their only job is to keep a warm build
cache on `main`: GitHub lets a tag run restore caches saved on its own ref or on `main`, never on a
pull request branch. Without it, every release compiles all dependencies from scratch twice, which
took 31 minutes for 0.1.0 against about 6 with a warm cache. Tag runs don't save a cache, because no
later run could restore it.

Pull requests that touch the release tooling also run the workflow without publishing, using the
`## Unreleased` section, and upload the tarball as a workflow artifact.

The binary is built on GitHub's `ubuntu-latest` runner, the same as CI, and links the system's
`libmpv.so.2`. It runs on distributions at least as new as that runner, with mpv installed.

## The tarball

```
wrenn-<version>-linux-x86_64/
  wrenn                        the release binary
  install.sh                   installs to ~/.local (packaging/linux/install.sh)
  scripts/install-desktop      what install.sh runs, with --bin pointing at ./wrenn
  packaging/linux/dev.wrenn.Wrenn.desktop
  assets/icons/                the SVG and PNG app icons
  licenses/                    the bundled fonts' OFL licenses
  CHANGELOG.md
```

`install.sh --uninstall` removes the binary, launcher and icons, and keeps the library in
`~/.local/share/wrenn`. The tarball is reproducible: entries are sorted, owned by root, and dated
to the release commit.
