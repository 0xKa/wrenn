# Windows

Support for Windows 11 on x64 is in progress. Wrenn is built with the MSVC toolchain. Read
`docs/platform.md` for media controls.

## What works differently

| Area | On Windows |
|---|---|
| Data | `%LOCALAPPDATA%\wrenn`, with the thumbnails in its `cache\covers` (`DataPaths::user_default`). `--data-dir` works as on Linux. |
| Console | Release builds use the `windows` subsystem, so no console opens. Messages are lost unless stderr is redirected, which `wrenn-with-log.bat` does. Debug builds keep the console. |
| `file://` URLs | `file:///C:/Music` means `C:/Music`, without the slash before the drive (`decode_file_url`). |
| Media controls | Off. `souvlaki` panics without a window handle, so `MediaControls::new` returns `Error::Unsupported`. |
| Single instance and CLI control | Missing. Both use the Unix control socket, so a second launch opens a second window. |

## Building

You need Rust with the MSVC toolchain, the Visual Studio C++ build tools, Git Bash and 7-Zip. In Git
Bash, from the repository root:

```sh
scripts/windows-libs
export RUSTFLAGS="-C target-feature=+crt-static -L native=$(cygpath -m "$PWD")/tmp/windows-libs"
export PATH="$PWD/tmp/windows-libs:$PATH"    # to run Wrenn or the tests without packaging
cargo build --release -p wrenn
scripts/package-windows tmp/Wrenn
```

- **`scripts/windows-libs`** downloads libmpv and the Vulkan loader, checks their SHA-256, and makes
  the `mpv.lib` that MSVC links to. It uses the LGPL build of libmpv, which has to stay a separate,
  replaceable file with its license next to it.
- **The Vulkan loader is bundled** because libmpv imports `vulkan-1.dll`, though Wrenn only uses its
  audio. Windows doesn't include it; graphics drivers usually install it. Without it, Wrenn wouldn't
  start at all.
- **The libmpv download disappears about a month after it was built.** The CI cache hides that for a
  while. Before the first Windows release, keep a copy somewhere permanent.
- **`scripts/package-windows`** makes the folder people run, from `packaging/windows/`, the binary and
  the libraries. `packaging/windows/README.txt` is the checklist for testers.

## CI

`.github/workflows/windows.yml` runs on pushes to `main` and on pull requests:

- **`package`** builds a release, uploads it as the `wrenn-windows-x64` artifact, and runs
  `scripts/windows-smoke.ps1`: it opens the window with an empty library, takes a screenshot (in the
  `windows-smoke` artifact), closes it and checks the exit code.
- **`check`** runs clippy and the tests.

CI has no speakers or graphics card, so sound, media keys, dialogs and dropping files need a person.
