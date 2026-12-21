# Code style

The choices this project has made for Rust, scripts and CI. Read it before editing a `.rs`,
`Cargo.toml`, `.sh` or workflow file.

It lists only what is specific to Wrenn or has already caused a problem here. `rustfmt` and
`clippy` cover the rest. **When an agent gets something wrong that a rule would have prevented,
add the rule.**

## Rust

| Rule | Detail |
|---|---|
| Edition 2024, latest stable Rust | Shared through `[workspace.package]`. Don't set `rust-version` until there is a reason to. |
| `rustfmt` defaults | No `rustfmt.toml`. Run `cargo fmt --all` before committing. |
| Clippy is clean | `cargo clippy --workspace --all-targets -- -D warnings` must pass. Fix the cause; add an `#[allow]` only with a reason next to it. |
| No `unsafe` in Wrenn's code | Each crate root has `#![forbid(unsafe_code)]`. |
| Comments explain why | Doc comments on public items and module headers are welcome. Inside functions, comment only what the code can't say. |
| Dependencies go through the workspace | A crate that more than one crate uses goes in `[workspace.dependencies]` (create the table when the first one appears). `rune` and `rune-kit` also live in `[workspace.dependencies]` so `rune check` at the workspace root finds them, though only `crates/wrenn` depends on them (see `docs/rune.md`). |
| No panics on user data | Code that reads files, tags or playlists returns errors instead of calling `unwrap` or `expect`. `unwrap` is fine in tests and on true invariants. |

## UI code

Rune-specific rules and pitfalls live in `docs/rune.md`. How to check a UI change is in
`docs/ui-verification.md`.

## Scripts

| Rule | Detail |
|---|---|
| Bash with `set -euo pipefail` | Scripts live in `scripts/`, have no extension, and are executable. |
| Work from any directory | Resolve the repository root from the script's own path. |
| Heavy builds run at low priority | Wrap cargo builds in scripts with `nice -n 19`, so they don't make the desktop unusable. |
