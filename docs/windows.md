# Windows

Support for Windows 11 on x64 is in progress. Wrenn is built with the MSVC toolchain. Read
`docs/platform.md` for media controls.

## What works differently

| Area | On Windows |
|---|---|
| Data | `%LOCALAPPDATA%\wrenn`, with the thumbnails in its `cache\covers` (`DataPaths::user_default`). `--data-dir` works as on Linux. |
| `file://` URLs | `file:///C:/Music` means `C:/Music`, without the slash before the drive (`decode_file_url`). |
| Console | Release builds of `wrenn.exe` use the `windows` subsystem, so no console opens. Messages are lost unless stderr is redirected, which `wrenn-with-log.bat` does. Debug builds keep the console. |
| Terminal commands | A program without a console can't print in a terminal, so the package has a second one, `wrenn.com` (`crates/wrenn-cli/src/main.rs`). Terminals prefer `.com` over `.exe`, so typing `wrenn` runs it. It answers commands and opens `wrenn.exe` for everything else. |
| Control socket | The same Unix socket and lock file as on Linux, through `uds_windows`, because the standard library doesn't have them on Windows yet. It is `control.sock` next to the library. Nothing sets a mode: the user's folder is private already. |
| Coming to the front | Windows only lets a window come forward if the program in use allows it. A second launch calls `rune::allow_foreground` before it asks the open window to show itself. |
| Media controls | `souvlaki` needs the `HWND` of the window, which `App::on_window` gives, and panics without it. It also keeps the old title and cover when a song has none, so `wrenn-platform` sends empty texts and Wrenn's icon (`media-icon.png` in the cache). Cover paths are plain paths after `file://`, not URLs. |

## Building

You need Rust with the MSVC toolchain, the Visual Studio C++ build tools, Git Bash and 7-Zip. In Git
Bash, from the repository root:

```sh
scripts/windows-libs
export RUSTFLAGS="-C target-feature=+crt-static -L native=$(cygpath -m "$PWD")/tmp/windows-libs"
export PATH="$PWD/tmp/windows-libs:$PATH"    # to run Wrenn or the tests without packaging
cargo build --release -p wrenn -p wrenn-cli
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
  `scripts/windows-smoke.ps1`: it scans a few songs, opens the window, controls it from the terminal,
  opens Wrenn a second time, reads the media panel of Windows, takes a screenshot, closes the window
  and checks the exit code. The screenshot, log and media panel are in the `windows-smoke` artifact.
- **`check`** runs clippy and the tests.

CI has no speakers or graphics card, so sound, media keys, dialogs and dropping files need a person.
