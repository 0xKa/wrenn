#![forbid(unsafe_code)]
// Without this, Windows opens a console next to the app. Debug builds keep it for their messages.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod control;
mod demo;
mod focus;
mod history;
mod icons;
mod motion;
mod paths;
mod persistence;
mod settings;
mod song_art;
mod state;
mod swipe;
mod theme;
mod tint;
mod ui;
mod up_next;
mod version;
mod volume;
mod window;
mod worker;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{
    App, AppSpec, ImageCache, Key, KeyEvent, Mods, PointerPress, TextEdit, Tx, WindowGeometry,
};
use wrenn_core::{
    CoverColors, CoverId, CoverRestoration, CoverSource, HueChroma, PlaylistId, PreviousCover,
    PreviousCoverId, PreviousCovers, Repeat, SongRename, unix_now,
};

use history::Step;
use paths::{DataPaths, parse_data_dir_arg, parse_launch_paths};
use settings::{AdaptiveColors, IdleControls, Theme};
use state::{
    CoverDialog, DropTarget, RenameDialog, ScanStatus, SettingsPage, SongMenu, SongMenuPlace,
    State, View,
};
use swipe::Swipe;
use window::WindowState;
use worker::{AudioBackendMode, BackendConfig, LoadedCover, Undo};

/// Provisional application ID reported to Wayland/X11 so KDE Plasma groups Wrenn's window and
/// matches its `.desktop` entry, and to Windows, which matches its Start menu entry.
pub const APP_ID: &str = "dev.wrenn.Wrenn";

/// 256×256 PNG window icon passed to `rune::set_app_icon` (Wayland `xdg-toplevel-icon-v1`,
/// X11 `_NET_WM_ICON`, macOS). Windows uses the icon in `wrenn.exe`, and this one in its media panel.
pub(crate) const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/png/wrenn-256.png");

/// A named starting state for headless snapshots, scripts and tests. See docs/ui-verification.md.
pub type Scene = (&'static str, fn(&mut State));

/// Named scenes rendered by `scripts/snaps` and targeted by `--scene`.
pub const SCENES: &[Scene] = &[
    ("library", scene_library),
    ("light", scene_light),
    ("cover-colors", scene_cover_colors),
    ("cover-colors-light", scene_cover_colors_light),
    ("cover-accent-only", scene_cover_accent_only),
    ("cover-accent-only-light", scene_cover_accent_only_light),
    ("cover-one-color", scene_cover_one_color),
    ("narrow-cover-colors", scene_cover_colors),
    ("small-cover-colors", scene_cover_colors),
    ("small-cover-colors-light", scene_cover_colors_light),
    ("focus", scene_focus),
    ("focus-light", scene_focus_light),
    ("focus-quiet", scene_focus_quiet),
    ("focus-dim", scene_focus_dim),
    ("focus-hide", scene_focus_hide),
    ("focus-alone", scene_focus_alone),
    ("focus-options", scene_focus_options),
    ("focus-options-light", scene_focus_options_light),
    ("focus-fan", scene_focus_fan),
    ("focus-fan-light", scene_focus_fan_light),
    ("narrow-focus", scene_focus),
    ("small-focus", scene_focus),
    ("small-focus-light", scene_focus_light),
    ("small-focus-hide", scene_focus_hide),
    ("small-focus-options", scene_focus_options),
    ("small-focus-fan", scene_focus_fan),
    ("not-measured", scene_not_measured),
    ("search", scene_search),
    ("artists", scene_artists),
    ("artist", scene_artist),
    ("swipe", scene_swipe),
    ("swipe-far", scene_swipe_far),
    ("swipe-forward-light", scene_swipe_forward_light),
    ("playlists", scene_playlists),
    ("playlist", scene_playlist),
    ("playlist-menu", scene_playlist_menu),
    ("playlist-rename", scene_playlist_rename),
    ("playlist-delete-confirm", scene_playlist_delete_confirm),
    ("menu", scene_menu),
    ("empty", scene_empty),
    ("empty-with-playlists", scene_empty_with_playlists),
    ("empty-queue", scene_empty_queue),
    ("paused", scene_paused),
    ("folders", scene_folders),
    ("scanning", scene_scanning),
    ("tucked", scene_tucked),
    ("tucked-light", scene_tucked_light),
    ("player-corner", scene_player_corner),
    ("narrow", scene_narrow),
    ("narrow-expanded", scene_narrow_expanded),
    ("narrow-light", scene_narrow_light),
    ("narrow-expanded-light", scene_narrow_expanded_light),
    ("narrow-corner", scene_narrow_corner),
    ("narrow-expanded-corner", scene_narrow_expanded_corner),
    ("small", scene_small),
    ("small-songs", scene_small_songs),
    ("small-artists", scene_artists),
    ("small-light", scene_small_light),
    ("small-songs-light", scene_small_songs_light),
    ("cover-menu", scene_cover_menu),
    ("cover-set", scene_cover_set),
    ("cover-crop", scene_cover_crop),
    ("cover-whole", scene_cover_whole),
    ("cover-remove", scene_cover_remove),
    ("cover-restore", scene_cover_restore),
    ("cover-restore-none", scene_cover_restore_none),
    ("cover-undo", scene_cover_undo),
    ("cover-drop", scene_cover_drop),
    ("cover-drop-row", scene_cover_drop_row),
    ("narrow-cover-crop", scene_cover_crop),
    ("small-cover-crop", scene_cover_crop),
    ("small-cover-crop-light", scene_cover_crop_light),
    ("song-menu-restore", scene_song_menu_restore),
    ("title-menu", scene_title_menu),
    ("queue-menu", scene_queue_menu),
    ("song-rename", scene_song_rename),
    ("song-rename-light", scene_song_rename_light),
    ("song-rename-refused", scene_song_rename_refused),
    ("small-song-rename", scene_song_rename),
    ("song-rename-undo", scene_song_rename_undo),
    ("small-song-rename-undo", scene_song_rename_undo),
    ("settings", scene_settings),
    ("settings-light", scene_settings_light),
    ("settings-playback", scene_settings_playback),
    ("settings-big-view", scene_settings_big_view),
    ("settings-covers", scene_settings_covers),
    ("settings-saved", scene_settings_saved),
    ("settings-delete-all", scene_settings_delete_all),
    ("settings-about", scene_settings_about),
    ("settings-empty-library", scene_settings_empty_library),
    ("narrow-settings-covers", scene_settings_covers),
    ("narrow-settings-saved", scene_settings_saved),
    ("narrow-settings-player", scene_settings_player),
    (
        "narrow-settings-covers-player",
        scene_settings_covers_player,
    ),
    ("small-settings", scene_settings),
    ("small-settings-playback", scene_settings_playback_light),
    ("small-settings-big-view", scene_settings_big_view),
    ("small-settings-covers", scene_settings_covers),
    ("small-settings-covers-light", scene_settings_covers_light),
    ("small-settings-saved", scene_settings_saved),
    ("small-settings-about", scene_settings_about),
    ("small-cover-undo", scene_cover_undo),
];

fn app_spec() -> AppSpec<State> {
    let points = |(w, h): (u32, u32)| (w as f32, h as f32);
    AppSpec::<State> {
        scenes: SCENES,
        min_size: Some(points(window::MIN_SIZE)),
        fonts: theme::BUNDLED_FONTS,
        families: theme::FONT_FAMILIES,
        setup: Some(|s, waker| {
            s.cache = Some(ImageCache::new(waker.clone()));
            s.start_backend(waker);
        }),
        poll: Some(poll),
        ..AppSpec::new("Wrenn", points(window::DEFAULT_SIZE), State::demo, ui::view)
    }
}

fn collect_lossy_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<String> {
    args.into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// Returns `true` when `args` contain any Rune tooling flag (before `--`), including windowed
/// tooling flags such as `--window-script`, `--playground`, `--plan`, and `--hot-control`.
/// Such runs never listen on or forward to the control socket.
fn has_tooling_flags(args: &[String]) -> bool {
    // Full static set matching Rune's `flags.rs` at the pinned revision (including feature-gated
    // `hot` flags so detection does not depend on build features), combined with
    // `rune::tooling::flags()` at runtime.
    const STATIC_FLAGS: &[&str] = &[
        "--hot",
        "--snap-on-patch",
        "--hot-control",
        "--snap",
        "--plan",
        "--scene",
        "--stage-only",
        "--seekable",
        "--video-fps",
        "--until-idle",
        "--max-duration",
        "--clip-out",
        "--list-stories",
        "--inspect-socket",
        "--inspect-background",
        "--list-scenes",
        "--playground",
        "--variant",
        "--whole-window",
        "--settle",
        "--at",
        "--size",
        "--stage",
        "--scale",
        "--theme",
        "--prefer",
        "--text-scale",
        "--scroll-bars",
        "--font-smoothing",
        "--script",
        "--frames",
        "--start",
        "--fps",
        "--shutter",
        "--out",
        "--video",
        "--codec",
        "--prores",
        "--crf",
        "--bitrate",
        "--duration",
        "--keys",
        "--keys-theme",
        "--pointer",
        "--desktop",
        "--strip",
        "--crop",
        "--every",
        "--cols",
        "--tree",
        "--tree-at",
        "--html",
        "--html-widths",
        "--html-template",
        "--trace",
        "--trace-all",
        "--native",
        "--realtime",
        "--window-script",
        "--first-pixels",
        "--window",
        "--list-windows",
        "--chrome",
        "--cpu-boot",
        "--cpu-boot-threads",
    ];
    let matches_flag = |arg: &str, flag: &str| {
        arg == flag || arg.strip_prefix(flag).is_some_and(|r| r.starts_with('='))
    };

    for arg in args {
        if arg == "--" {
            break;
        }
        if STATIC_FLAGS.iter().any(|f| matches_flag(arg, f)) {
            return true;
        }
        if rune::tooling::flags().iter().any(|spec| {
            !matches!(spec.name, "--help" | "--json")
                && (matches_flag(arg, spec.name)
                    || spec
                        .short
                        .is_some_and(|s| s != "-h" && matches_flag(arg, s)))
        }) {
            return true;
        }
    }
    false
}

/// Returns `true` for Rune live-reload dev runs (`rune dev -p wrenn`), which compile with the
/// `hot` feature and/or set `RUNE_HOT=1`. Live-reload runs skip single-instance forwarding so
/// they open their own dev window instead of forwarding to an installed Wrenn instance.
fn is_hot_reload_run() -> bool {
    is_hot_reload_with(
        cfg!(feature = "hot"),
        std::env::var_os("RUNE_HOT").as_deref(),
    )
}

fn is_hot_reload_with(hot_feature: bool, rune_hot_env: Option<&std::ffi::OsStr>) -> bool {
    hot_feature || rune_hot_env.is_some_and(|v| v == "1")
}

enum SingleInstanceOutcome {
    Primary(Option<control::BoundControlSocket>),
    Forwarded,
    ForwardFailed,
}

/// Maximum time a second instance retries connecting while the lock holder finishes binding its
/// control socket.
const SINGLE_INSTANCE_RETRY_WINDOW: std::time::Duration = std::time::Duration::from_millis(1200);

const SINGLE_INSTANCE_RETRY_STEP: std::time::Duration = std::time::Duration::from_millis(25);

fn send_with_startup_retry(
    socket_path: &std::path::Path,
    cmd: &wrenn_cli::control::ControlCommand,
    deadline: std::time::Instant,
) -> Result<(), wrenn_cli::control::ClientError> {
    use wrenn_cli::control::{ClientError, send_command_to_path};

    loop {
        match send_command_to_path(socket_path, cmd) {
            Ok(_) => return Ok(()),
            Err(ClientError::NotRunning) => {
                if std::time::Instant::now() >= deadline {
                    return Err(ClientError::NotRunning);
                }
                std::thread::sleep(SINGLE_INSTANCE_RETRY_STEP);
            }
            Err(other) => return Err(other),
        }
    }
}

fn acquire_or_forward_single_instance(
    explicit_data_dir: Option<&std::path::Path>,
    launch_paths: &[PathBuf],
) -> SingleInstanceOutcome {
    use wrenn_cli::control::{ClientError, ControlCommand, send_command_to_path};
    use wrenn_core::ControlSocketPath;

    let location = match ControlSocketPath::resolve(explicit_data_dir) {
        Ok(loc) => loc,
        Err(err) => {
            eprintln!("wrenn: control socket disabled: {err}");
            return SingleInstanceOutcome::Primary(None);
        }
    };

    match control::BoundControlSocket::bind(&location) {
        Ok(bound) => SingleInstanceOutcome::Primary(Some(bound)),
        Err(control::BindError::AlreadyRunning) => {
            // Windows only lets a window come to the front if the program in use allows it.
            rune::allow_foreground(None);
            let deadline = std::time::Instant::now() + SINGLE_INSTANCE_RETRY_WINDOW;
            if !launch_paths.is_empty() {
                let open_cmd = ControlCommand::Open {
                    paths: control::paths_to_strings(launch_paths),
                };
                match send_with_startup_retry(&location.path, &open_cmd, deadline) {
                    Ok(_) => {}
                    Err(ClientError::NotRunning) => {
                        return match control::BoundControlSocket::bind(&location) {
                            Ok(bound) => SingleInstanceOutcome::Primary(Some(bound)),
                            Err(err) => {
                                eprintln!(
                                    "wrenn: another instance is running but did not accept open: {err}"
                                );
                                SingleInstanceOutcome::ForwardFailed
                            }
                        };
                    }
                    Err(err) => {
                        eprintln!("wrenn: failed to forward launch paths to running window: {err}");
                        // The running window answered but rejected the paths: still raise it.
                        if matches!(err, ClientError::Remote(_)) {
                            let _ = send_command_to_path(&location.path, &ControlCommand::Show);
                        }
                        return SingleInstanceOutcome::ForwardFailed;
                    }
                }
            }

            let show_res = if launch_paths.is_empty() {
                send_with_startup_retry(&location.path, &ControlCommand::Show, deadline)
            } else {
                send_command_to_path(&location.path, &ControlCommand::Show).map(|_| ())
            };
            match show_res {
                Ok(_) => SingleInstanceOutcome::Forwarded,
                Err(ClientError::NotRunning) if launch_paths.is_empty() => {
                    match control::BoundControlSocket::bind(&location) {
                        Ok(bound) => SingleInstanceOutcome::Primary(Some(bound)),
                        Err(err) => {
                            eprintln!(
                                "wrenn: another instance is running but did not accept show: {err}"
                            );
                            SingleInstanceOutcome::ForwardFailed
                        }
                    }
                }
                Err(err) => {
                    eprintln!("wrenn: failed to raise running window: {err}");
                    SingleInstanceOutcome::ForwardFailed
                }
            }
        }
        Err(control::BindError::Io(err)) => {
            eprintln!("wrenn: control socket disabled: {err}");
            SingleInstanceOutcome::Primary(None)
        }
    }
}

fn main() {
    let raw_args = collect_lossy_args(std::env::args_os().skip(1));
    if wrenn_cli::should_dispatch_cli(&raw_args) {
        std::process::exit(wrenn_cli::run(&raw_args));
    }

    rune::set_app_id(APP_ID);

    let extra = rune::extra_args();
    if version::wants_version(extra) {
        println!("{}", version::version_line());
        return;
    }
    let explicit_data_dir = parse_data_dir_arg(extra);
    let launch_paths = parse_launch_paths(extra);
    let headless = rune::is_headless();
    let is_tooling = headless || has_tooling_flags(&raw_args);

    let bound_control = if is_tooling || is_hot_reload_run() {
        None
    } else {
        match acquire_or_forward_single_instance(explicit_data_dir.as_deref(), &launch_paths) {
            SingleInstanceOutcome::Primary(bound) => bound,
            SingleInstanceOutcome::Forwarded => return,
            SingleInstanceOutcome::ForwardFailed => std::process::exit(1),
        }
    };

    // The Start menu entry has the same ID, which is how Windows knows Wrenn's name and icon.
    #[cfg(windows)]
    if let Err(err) = rune_notify::adopt(&rune_notify::Identity::new(APP_ID, "Wrenn")) {
        eprintln!("wrenn: failed to set the app ID: {err}");
    }
    // The number `build.rs` gives the icon in `wrenn.exe`. It has every size drawn for itself.
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    #[cfg(not(windows))]
    if !headless && let Err(err) = rune::set_app_icon(APP_ICON_PNG) {
        eprintln!("wrenn: failed to set app icon: {err}");
    }

    let log_startup = std::env::var_os("WRENN_STARTUP_LOG").is_some_and(|v| v != "0");
    let first_drawn = AtomicBool::new(false);
    let first_presented = AtomicBool::new(false);

    let paths = match explicit_data_dir {
        Some(dir) => Some(DataPaths::from_data_dir(dir)),
        // Headless runs without `--data-dir` stay on deterministic demo data and never touch the
        // user's real data directory, audio device, or session bus.
        None if headless => None,
        None => Some(DataPaths::user_default()),
    };
    // Tooling runs choose their own window size, and must not change the one the user had.
    let window = match &paths {
        Some(paths) if !is_tooling => Some(WindowState::peek(&paths.db_path)),
        _ => None,
    };
    let mut spec = app_spec();
    if let Some(WindowState { size: (w, h), .. }) = window {
        spec.size = (w as f32, h as f32);
    }

    let native_window = Rc::new(Cell::new(None));
    let window_of_state = Rc::clone(&native_window);
    let mut app = App::new_with(spec, move || {
        let Some(paths) = paths else {
            return State::demo();
        };
        State::for_backend(BackendConfig {
            paths,
            audio: if headless {
                AudioBackendMode::Null
            } else {
                AudioBackendMode::System
            },
            media_controls: !is_tooling,
        })
        .with_window(window.unwrap_or_default())
        .with_launch_paths(launch_paths)
        .with_optional_control_socket(bound_control)
        .with_native_window(window_of_state)
    })
    .on_window(move |window| native_window.set(win32_handle(window)));
    if let Some(window) = window {
        app = app
            .maximized(window.maximized)
            .on_window_geometry(on_window_geometry);
    }
    app.on_key_capture(on_key)
        .on_rest(|s, _| {
            s.trim_cover_cache();
            false
        })
        .on_memory_warning(|s, _| {
            s.trim_cover_cache();
            false
        })
        .on_frame_drawn(move |_| {
            if log_startup && !first_drawn.swap(true, Ordering::Relaxed) {
                let ms = rune::process_age().map_or(0.0, |d| d.as_secs_f64() * 1000.0);
                eprintln!("WRENN_FIRST_FRAME_MS={ms:.1}");
            }
        })
        .on_frame_presented(move |_| {
            if log_startup && !first_presented.swap(true, Ordering::Relaxed) {
                let ms = rune::process_age().map_or(0.0, |d| d.as_secs_f64() * 1000.0);
                eprintln!("WRENN_FIRST_PRESENTED_MS={ms:.1}");
            }
        })
        .on_quit(|s, _| s.flush_on_quit())
        .run();
}

/// The handle media controls need on Windows. `None` on other systems.
fn win32_handle(window: &rune::WindowHandle) -> Option<isize> {
    use rune::raw_window_handle::RawWindowHandle;

    window
        .with_raw_handle(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Hears the window's size and whether it's maximized. Never called in headless runs.
fn on_window_geometry(s: &mut State, now: WindowGeometry, tx: &mut Tx) -> bool {
    s.window_changed(now, tx);
    false
}

/// Window-wide keyboard shortcuts. Runs before focused controls, so typing keys stay untouched
/// while the search field has focus.
fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // A modal dialog owns the keyboard: Space presses its focused button, not Play.
    if s.cover_dialog.is_some() {
        // Pitfall: Rune doesn't press a focused element on Enter, and a picked segment or a click
        // on the dialog's body moves focus away from its main button. So Enter is handled here.
        if ev.key != Key::Enter {
            return false;
        }
        match tx.focused() {
            Some("cover-cancel" | "close") => s.close_cover_dialog(),
            _ => s.confirm_cover_dialog(),
        }
        return true;
    }
    if s.rename_dialog.is_some() {
        if ev.key != Key::Enter {
            return false;
        }
        match tx.focused() {
            Some("song-rename-cancel" | "close") => s.close_rename_song(),
            _ => s.confirm_rename_song(),
        }
        return true;
    }
    if let Some(step) = history_key(ev) {
        s.navigate(step, tx);
        return true;
    }
    if ev.key == Key::Function(11) {
        s.toggle_focus_full_screen(tx);
        return true;
    }
    if s.focus.open {
        s.stir_focus();
        let menu_open = s.cover_menu.is_some();
        return match &ev.key {
            Key::Escape if s.focus.options_open => {
                s.toggle_focus_options();
                true
            }
            // It picks what is focused in the list of options.
            Key::Text(t) if t == " " && s.focus.options_open => false,
            Key::Escape if !menu_open => {
                s.close_focus(tx);
                true
            }
            Key::Text(t) if t == " " && !ev.mods.cmd => {
                s.toggle_play();
                true
            }
            // What these are for is hidden.
            Key::Command('f' | 'e') => true,
            _ => false,
        };
    }
    let typing = tx.text_focused();
    match &ev.key {
        Key::Escape
            if s.settings_page.is_some()
                && !typing
                // These close first.
                && !(s.folders_open || s.delete_covers_confirm)
                && s.menu.is_none()
                && s.song_menu.is_none()
                && s.cover_menu.is_none() =>
        {
            s.settings_up(tx);
            true
        }
        Key::Command('f') => {
            start_search(s, tx);
            true
        }
        Key::Command('e') => {
            s.toggle_player();
            true
        }
        Key::Text(t) if t == "/" && !typing => {
            start_search(s, tx);
            true
        }
        Key::Text(t) if t == " " && !typing && !ev.mods.cmd => {
            s.toggle_play();
            true
        }
        _ => false,
    }
}

/// `Alt` with an arrow, or the keys that some keyboards have for it.
fn history_key(ev: &KeyEvent) -> Option<Step> {
    match ev.key {
        Key::BrowserBack => Some(Step::Back),
        Key::BrowserForward => Some(Step::Forward),
        Key::Left if ev.mods == Mods::ALT => Some(Step::Back),
        Key::Right if ev.mods == Mods::ALT => Some(Step::Forward),
        _ => None,
    }
}

/// Focuses the search line, which Settings hides.
fn start_search(s: &mut State, tx: &mut Tx) {
    if s.has_library() {
        s.close_settings(tx);
        tx.focus("search", true);
    }
}

/// Drains background thread events, player commands, UI intents, debounced persistence, toast
/// expiry, and window title updates. Arms no periodic timer when idle or paused.
fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    s.poll_background(t, tx)
}

// ---- Scenes --------------------------------------------------------------------------------
// Every scene resets `State` to isolated demo/empty data (`backend_config = None`) so scenes
// never touch the real data directory or start real audio.

/// Configures the canonical showcase playback state ("Paper Boats" at 1:26, repeat all).
fn setup_showcase_playback(s: &mut State) {
    *s = State::demo();
    if s.tracks.len() > 4 {
        let playing_id = s.tracks[1].id;
        s.play_from_visible(playing_id);
        s.position_ms = 86_000;
        s.queue.set_repeat(Repeat::All);
        s.table.select(s.track_keys[4].clone());
        s.pending.clear();
        s.art.set_loudness(playing_id, Some(demo::loudness()));
    }
}

/// Plays another demo song, as if `colors` had been read from its cover.
fn setup_cover_colors(s: &mut State, track: usize, colors: CoverColors) {
    setup_showcase_playback(s);
    let Some(song) = s.tracks.get_mut(track) else {
        return;
    };
    let id = song.id;
    let cover = CoverId(format!("demo-{track}"));
    song.cover = Some(cover.clone());
    s.art.set_colors(cover, Some(colors));
    s.art.set_loudness(id, Some(demo::loudness()));
    s.play_from_visible(id);
    s.position_ms = 86_000;
    s.pending.clear();
}

/// "Wrenfield Road", whose demo cover is violet and purple.
fn scene_cover_colors(s: &mut State) {
    let color = |degrees: f32, chroma| HueChroma {
        hue: degrees.to_radians(),
        chroma,
    };
    let colors = CoverColors {
        main: color(285.0, 0.12),
        second: Some(color(325.0, 0.16)),
    };
    setup_cover_colors(s, 5, colors);
    s.dark_override = Some(true);
}

fn scene_cover_colors_light(s: &mut State) {
    scene_cover_colors(s);
    s.dark_override = Some(false);
}

/// The same song with Adaptive colors set to Accent only.
fn scene_cover_accent_only(s: &mut State) {
    scene_cover_colors(s);
    s.settings.adaptive_colors = AdaptiveColors::Accent;
}

fn scene_cover_accent_only_light(s: &mut State) {
    scene_cover_accent_only(s);
    s.dark_override = Some(false);
}

/// "Copper Sky", whose demo cover is only blue.
fn scene_cover_one_color(s: &mut State) {
    let blue = HueChroma {
        hue: 260.0_f32.to_radians(),
        chroma: 0.11,
    };
    let colors = CoverColors {
        main: blue,
        second: None,
    };
    setup_cover_colors(s, 4, colors);
    s.dark_override = Some(true);
}

/// A song whose loudness isn't known yet.
fn scene_not_measured(s: &mut State) {
    scene_library(s);
    s.art = song_art::SongArt::default();
}

fn scene_library(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
}

fn scene_light(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(false);
}

fn scene_search(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.search = TextEdit::new("harbor");
    s.recompute();
}

fn scene_artists(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Artists);
}

fn scene_artist(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Artist("The Lanterns".to_owned()));
}

fn scene_playlists(s: &mut State) {
    setup_showcase_playback(s);
    s.set_view(View::Playlists);
}

fn scene_playlist(s: &mut State) {
    setup_showcase_playback(s);
    s.set_view(View::Playlist(PlaylistId(1)));
}

fn scene_playlist_menu(s: &mut State) {
    setup_showcase_playback(s);
    s.small_show_queue = false;
    if s.visible_tracks.len() > 4 {
        let idx = s.visible_tracks[4];
        let tid = s.tracks[idx].id;
        s.table.select(s.track_keys[idx].clone());
        s.menu_track = Some(tid);
        s.menu_playlist_sub = true;
        s.menu = Some(PointerPress { x: 140.0, y: 300.0 });
    }
}

fn scene_playlist_rename(s: &mut State) {
    setup_showcase_playback(s);
    s.set_view(View::Playlists);
    s.renaming_playlist = Some(PlaylistId(1));
    s.rename_edit = TextEdit::new("Late Night Paper");
}

fn scene_playlist_delete_confirm(s: &mut State) {
    setup_showcase_playback(s);
    s.set_view(View::Playlists);
    s.delete_confirm = Some((PlaylistId(1), "pl-delete-1".to_owned()));
}

fn scene_menu(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    if s.visible_tracks.len() > 4 {
        let idx = s.visible_tracks[4];
        let tid = s.tracks[idx].id;
        s.table.select(s.track_keys[idx].clone());
        s.menu_track = Some(tid);
        s.menu = Some(PointerPress { x: 420.0, y: 274.0 });
    }
}

/// The big view, with songs before and after the playing one.
fn setup_focus(s: &mut State, dark: bool) {
    setup_showcase_playback(s);
    s.dark_override = Some(dark);
    let songs = s.tracks[..8].iter().map(|tr| tr.id).collect();
    s.replace_queue(songs, 3);
    if let Some(id) = s.current_track {
        s.art.set_loudness(id, Some(demo::loudness()));
    }
    s.position_ms = 86_000;
    s.pending.clear();
    s.focus.show_at_once();
}

fn scene_focus(s: &mut State) {
    setup_focus(s, true);
}

fn scene_focus_light(s: &mut State) {
    setup_focus(s, false);
}

fn scene_focus_quiet(s: &mut State) {
    setup_focus(s, true);
    s.focus.quiet = true;
}

fn scene_focus_dim(s: &mut State) {
    scene_focus_quiet(s);
    s.settings.big_view.idle_controls = IdleControls::Dim;
}

fn scene_focus_hide(s: &mut State) {
    scene_focus_quiet(s);
    s.settings.big_view.idle_controls = IdleControls::Hide;
}

fn scene_focus_alone(s: &mut State) {
    setup_focus(s, true);
    s.settings.big_view.show_pile = false;
}

fn scene_focus_options(s: &mut State) {
    setup_focus(s, true);
    s.focus.options_open = true;
}

fn scene_focus_options_light(s: &mut State) {
    setup_focus(s, false);
    s.focus.options_open = true;
}

fn scene_focus_fan(s: &mut State) {
    setup_focus(s, true);
    s.focus.fanned = true;
}

fn scene_focus_fan_light(s: &mut State) {
    setup_focus(s, false);
    s.focus.fanned = true;
}

fn scene_empty(s: &mut State) {
    *s = State::empty();
}

fn scene_empty_with_playlists(s: &mut State) {
    use std::collections::HashMap;
    use wrenn_core::{Playlist, PlaylistEntry};

    let pid = PlaylistId(1);
    let playlists = vec![Playlist {
        id: pid,
        name: "Late Night Paper".to_owned(),
        created_at: 1_760_000_000,
        updated_at: 1_760_000_000,
        track_count: 2,
    }];
    let mut playlist_entries = HashMap::new();
    playlist_entries.insert(
        pid,
        vec![
            PlaylistEntry {
                position: 0,
                track_id: None,
                path: PathBuf::from("/music/Harbor/01-paper-boats.flac"),
                title: "Paper Boats".to_owned(),
                tag_title: "Paper Boats".to_owned(),
                artist: "The Lanterns".to_owned(),
                album: "Harbor".to_owned(),
                duration_ms: 227_000,
            },
            PlaylistEntry {
                position: 1,
                track_id: None,
                path: PathBuf::from("/music/Satellites/03-slow-orbit.flac"),
                title: "Slow Orbit".to_owned(),
                tag_title: "Slow Orbit".to_owned(),
                artist: "Mika Rhee".to_owned(),
                album: "Satellites".to_owned(),
                duration_ms: 303_000,
            },
        ],
    );
    *s = State::with_library(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        playlists,
        playlist_entries,
    );
}

fn scene_empty_queue(s: &mut State) {
    *s = State::demo();
    s.dark_override = Some(true);
}

fn scene_paused(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.playing = false;
}

/// The arrow on its way in.
fn scene_swipe(s: &mut State) {
    scene_artist(s);
    s.swipe = Swipe::at(Step::Back, 0.6);
}

/// Far enough to go back.
fn scene_swipe_far(s: &mut State) {
    scene_artist(s);
    s.swipe = Swipe::at(Step::Back, 1.0);
}

fn scene_swipe_forward_light(s: &mut State) {
    scene_light(s);
    s.swipe = Swipe::at(Step::Forward, 1.0);
}

fn scene_folders(s: &mut State) {
    setup_showcase_playback(s);
    s.music_folders = vec![
        PathBuf::from("/home/listener/Music/Library"),
        PathBuf::from("/home/listener/Music/Jazz"),
        PathBuf::from("/mnt/archive/Lossless/2025"),
    ];
    s.folders_open = true;
}

fn scene_scanning(s: &mut State) {
    setup_showcase_playback(s);
    s.scan_progress = Some(ScanStatus {
        scanned: 1_234,
        total: 5_000,
    });
}

fn scene_tucked(s: &mut State) {
    scene_library(s);
    s.settings.player_open.wide = false;
}

fn scene_tucked_light(s: &mut State) {
    scene_light(s);
    s.settings.player_open.wide = false;
}

fn scene_player_corner(s: &mut State) {
    scene_library(s);
    s.corner_hovered = true;
}

fn scene_narrow(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.settings.player_open.narrow = false;
}

fn scene_narrow_expanded(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.settings.player_open.narrow = true;
}

fn scene_narrow_light(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(false);
    s.settings.player_open.narrow = false;
}

fn scene_narrow_expanded_light(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(false);
    s.settings.player_open.narrow = true;
}

fn scene_narrow_corner(s: &mut State) {
    scene_narrow(s);
    s.corner_hovered = true;
}

fn scene_narrow_expanded_corner(s: &mut State) {
    scene_narrow_expanded(s);
    s.corner_hovered = true;
}

fn scene_small(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.small_show_queue = true;
}

fn scene_small_songs(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.small_show_queue = false;
    s.set_view(View::Songs);
}

fn scene_small_light(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(false);
    s.small_show_queue = true;
}

fn scene_small_songs_light(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(false);
    s.small_show_queue = false;
    s.set_view(View::Songs);
}

/// A generated picture (a sun over a sea) to stand in for an image the user picked.
fn scene_picture(w: u32, h: u32) -> LoadedCover {
    let (fw, fh) = (w as f32, h as f32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32, y as f32);
            let sun = (px - fw * 0.62).hypot(py - fh * 0.4) < fh.min(fw) * 0.17;
            let color = if py > fh * 0.64 {
                [0x15, 0x2A, 0x38]
            } else if sun {
                [0xF2, 0xB8, 0x80]
            } else if py > fh * 0.64 - (px / fw * 9.0).sin().abs() * fh * 0.16 {
                [0x2F, 0x5A, 0x6E]
            } else {
                [0x1F, 0x3A, 0x4D]
            };
            rgba.extend_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    LoadedCover::new(CoverSource::from_rgba(w, h, rgba).expect("the buffer matches its size"))
}

/// Showcase playback with "Set cover" open for the playing song.
fn setup_set_cover(s: &mut State, w: u32, h: u32) {
    setup_showcase_playback(s);
    if let Some(id) = s.current_track {
        s.open_set_cover(id, Ok(scene_picture(w, h)));
    }
}

fn scene_cover_menu(s: &mut State) {
    setup_showcase_playback(s);
    if let Some(id) = s.current_track {
        // Pretend the song has a cover, so "Remove cover…" is available.
        let row = s.track_index[&id];
        s.tracks[row].cover = Some(CoverId("demo".to_owned()));
        s.cover_menu = Some((
            PointerPress {
                x: 1010.0,
                y: 190.0,
            },
            id,
        ));
    }
}

fn scene_cover_set(s: &mut State) {
    setup_set_cover(s, 600, 600);
}

fn scene_cover_crop(s: &mut State) {
    setup_set_cover(s, 900, 500);
}

fn scene_cover_crop_light(s: &mut State) {
    setup_set_cover(s, 900, 500);
    s.dark_override = Some(false);
}

fn scene_cover_whole(s: &mut State) {
    setup_set_cover(s, 900, 500);
    s.set_cover_whole(true);
}

fn scene_cover_remove(s: &mut State) {
    setup_showcase_playback(s);
    s.cover_dialog = s
        .current_track
        .map(|track| CoverDialog::Remove { track, after: None });
}

fn scene_cover_drop(s: &mut State) {
    setup_showcase_playback(s);
    s.drop_target = Some(DropTarget::NowPlaying);
}

fn scene_cover_drop_row(s: &mut State) {
    setup_showcase_playback(s);
    s.drop_target = Some(DropTarget::Track(s.tracks[6].id));
}

/// Showcase playback with covers saved for some songs, one of which left the library.
fn setup_previous_covers(s: &mut State) {
    setup_showcase_playback(s);
    let now = unix_now();
    let items = [(1, 0), (2, 2), (4, 9), (5, 21), (7, 29)]
        .into_iter()
        .enumerate()
        .map(|(i, (row, days_ago))| {
            let tr = &s.tracks[row];
            let gone = i == 3;
            PreviousCover {
                id: PreviousCoverId(i as i64 + 1),
                track: (!gone).then_some(tr.id),
                path: tr.path.clone(),
                title: tr.title.clone(),
                artist: tr.artist.clone(),
                album: tr.album.clone(),
                changed_at: now - days_ago * 24 * 60 * 60 - 60,
                cover: None,
                stored_bytes: 820_000,
                embedded_after: None,
            }
        })
        .collect();
    s.set_previous_covers(PreviousCovers {
        items,
        total_bytes: 4_100_000,
    });
}

fn setup_restore(s: &mut State, previous: Option<CoverId>) {
    setup_previous_covers(s);
    s.cover_dialog = s.current_track.map(|track| CoverDialog::Restore {
        track,
        id: PreviousCoverId(1),
        covers: CoverRestoration {
            current: Some(CoverId("demo".to_owned())),
            previous,
            changed_elsewhere: false,
        },
    });
}

fn scene_cover_restore(s: &mut State) {
    setup_restore(s, Some(CoverId("demo-previous".to_owned())));
}

fn scene_cover_restore_none(s: &mut State) {
    setup_restore(s, None);
}

fn scene_cover_undo(s: &mut State) {
    setup_previous_covers(s);
    s.show_toast("Cover saved", false);
    if let Some(toast) = &mut s.toast {
        toast.undo = Some(Undo::Cover(PreviousCoverId(1)));
    }
}

fn scene_song_menu_restore(s: &mut State) {
    setup_previous_covers(s);
    let row = &mut s.tracks[4];
    // Pretend the song has a cover, so "Remove cover…" is available.
    row.cover = Some(CoverId("demo".to_owned()));
    s.menu_track = Some(row.id);
    s.menu = Some(PointerPress { x: 420.0, y: 274.0 });
}

fn scene_title_menu(s: &mut State) {
    setup_showcase_playback(s);
    s.song_menu = s.current_track.map(|track| SongMenu {
        place: SongMenuPlace::NowPlaying,
        press: PointerPress { x: 990.0, y: 395.0 },
        track,
    });
}

fn scene_queue_menu(s: &mut State) {
    setup_showcase_playback(s);
    s.song_menu = Some(SongMenu {
        place: SongMenuPlace::Queue(s.queue_uids[1]),
        press: PointerPress { x: 990.0, y: 700.0 },
        track: s.queue.items()[1],
    });
}

fn scene_song_rename(s: &mut State) {
    setup_showcase_playback(s);
    s.song_name_edit = TextEdit::new("Paper Boats (Live)");
    s.rename_dialog = s.current_track.map(|track| RenameDialog {
        track,
        saving: false,
        failed: None,
    });
}

fn scene_song_rename_light(s: &mut State) {
    scene_song_rename(s);
    s.dark_override = Some(false);
}

fn scene_song_rename_refused(s: &mut State) {
    scene_song_rename(s);
    s.song_name_edit = TextEdit::new("Paper/Boats");
}

/// The toast after renaming a song, with a name that is too long for it.
fn scene_song_rename_undo(s: &mut State) {
    let track = &s.tracks[13];
    let undo = Undo::Rename(SongRename {
        track: track.id,
        from: track.path.clone(),
        to: track.path.clone(),
    });
    s.show_toast(format!("Renamed to {}", track.title), false);
    if let Some(toast) = &mut s.toast {
        toast.undo = Some(undo);
    }
}

fn setup_settings(s: &mut State, page: SettingsPage) {
    setup_previous_covers(s);
    s.show_settings_page(page);
}

fn scene_settings(s: &mut State) {
    setup_settings(s, SettingsPage::Index);
}

fn scene_settings_light(s: &mut State) {
    setup_settings(s, SettingsPage::Index);
    s.set_theme(Theme::Light);
}

fn scene_settings_playback(s: &mut State) {
    setup_settings(s, SettingsPage::Playback);
}

fn scene_settings_playback_light(s: &mut State) {
    setup_settings(s, SettingsPage::Playback);
    s.set_theme(Theme::Light);
}

fn scene_settings_big_view(s: &mut State) {
    setup_settings(s, SettingsPage::BigView);
}

fn scene_settings_covers(s: &mut State) {
    setup_settings(s, SettingsPage::Covers);
    s.pick_previous_cover_days(None);
    s.days_edit = TextEdit::new("45");
}

/// Settings in the little room that an open player leaves it.
fn scene_settings_player(s: &mut State) {
    scene_settings(s);
    s.settings.player_open.narrow = true;
}

fn scene_settings_covers_player(s: &mut State) {
    scene_settings_covers(s);
    s.settings.player_open.narrow = true;
}

fn scene_settings_covers_light(s: &mut State) {
    setup_settings(s, SettingsPage::Covers);
    s.set_theme(Theme::Light);
}

fn scene_settings_saved(s: &mut State) {
    setup_settings(s, SettingsPage::SavedCovers);
}

fn scene_settings_delete_all(s: &mut State) {
    setup_settings(s, SettingsPage::SavedCovers);
    s.delete_covers_confirm = true;
}

fn scene_settings_about(s: &mut State) {
    setup_settings(s, SettingsPage::About);
    s.data_dir = Some(PathBuf::from("/home/listener/.local/share/wrenn"));
}

fn scene_settings_empty_library(s: &mut State) {
    *s = State::empty();
    s.show_settings_page(SettingsPage::Index);
}

// ---- Headless Runtime Tests ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use rune::{
        Env, FileDialogKind, GesturePhase, Key, KeyEvent, Phase, PointerButton, Runtime,
        SaveFileChoice, WheelEvent,
    };
    use wrenn_audio::{Player, PlayerEvent};
    use wrenn_core::{Library, TrackId, scan};

    use super::*;
    use state::{AppIntent, PlayerCommand};

    fn headless_rt(state: State) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(state)
            .on_key_capture(on_key)
            .headless_runtime((1280.0, 800.0), env);
        rt.frame(0.0);
        rt
    }

    fn key(k: Key) -> KeyEvent {
        KeyEvent::from(k)
    }

    fn fixtures_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../wrenn-core/tests/fixtures")
    }

    fn copy_dir_recursive(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let src_path = entry.path();
            let dst_path = dst.join(entry.file_name());
            if src_path.is_dir() {
                copy_dir_recursive(&src_path, &dst_path);
            } else {
                fs::copy(&src_path, &dst_path).unwrap();
            }
        }
    }

    /// A path as a JSON string, with the backslashes of Windows escaped.
    fn json_path(path: &Path) -> String {
        serde_json::Value::from(path.to_str().unwrap()).to_string()
    }

    /// Pumps headless frames until `pred` holds or `timeout` elapses, for background worker tests.
    fn wait_until(
        rt: &mut Runtime<State>,
        timeout: Duration,
        mut pred: impl FnMut(&State) -> bool,
    ) {
        let start = Instant::now();
        let mut t = 0.05;
        while !pred(&rt.state) {
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for expected state"
            );
            std::thread::sleep(Duration::from_millis(15));
            rt.frame(t);
            t += 0.05;
        }
    }

    /// Recording fake `Player` so playback state-machine tests run deterministically without audio.
    #[derive(Clone, Default)]
    struct FakePlayer {
        cmds: Arc<Mutex<Vec<PlayerCommand>>>,
    }

    impl FakePlayer {
        fn take_commands(&self) -> Vec<PlayerCommand> {
            std::mem::take(&mut *self.cmds.lock().unwrap())
        }
    }

    impl Player for FakePlayer {
        fn load(&self, path: &Path, start_paused: bool, generation: u64, level: u8) {
            self.cmds.lock().unwrap().push(PlayerCommand::Load {
                path: path.to_path_buf(),
                start_paused,
                generation,
                level,
            });
        }
        fn set_next(&self, next: Option<(&Path, u8)>) {
            self.cmds.lock().unwrap().push(PlayerCommand::SetNext(
                next.map(|(path, level)| (path.to_path_buf(), level)),
            ));
        }
        fn set_level(&self, path: &Path, level: u8) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::SetLevel(path.to_path_buf(), level));
        }
        fn renamed(&self, from: &Path, to: &Path) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::Renamed(from.to_path_buf(), to.to_path_buf()));
        }
        fn play(&self) {
            self.cmds.lock().unwrap().push(PlayerCommand::Play);
        }
        fn pause(&self) {
            self.cmds.lock().unwrap().push(PlayerCommand::Pause);
        }
        fn toggle(&self) {}
        fn stop(&self) {
            self.cmds.lock().unwrap().push(PlayerCommand::Stop);
        }
        fn seek(&self, position_ms: u64) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::Seek(position_ms));
        }
        fn set_volume(&self, volume: u8) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::SetVolume(volume));
        }
        fn set_muted(&self, muted: bool) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::SetMuted(muted));
        }
    }

    #[test]
    fn enter_plays_selected_row_and_queues_load() {
        let mut rt = headless_rt(State::demo());

        // Click the third track row ("Slow Orbit", id 3) to focus and select it.
        let target_key = rt.state.track_keys[2].clone();
        let expected_id = rt.state.tracks[2].id;
        let expected_path = rt.state.tracks[2].path.clone();

        rt.click(&target_key);
        rt.frame(0.05);

        rt.key(key(Key::Enter));
        rt.frame(0.1);

        assert_eq!(rt.state.current_track, Some(expected_id));
        assert!(rt.state.playing);
        assert_eq!(rt.state.queue.items().first(), Some(&expected_id));
        assert_eq!(rt.state.queue.len(), rt.state.visible_tracks.len() - 2);
        assert!(rt.state.pending.iter().any(|cmd| matches!(
            cmd,
            PlayerCommand::Load { path, start_paused: false, .. } if *path == expected_path
        )));
    }

    #[test]
    fn sort_header_toggles_ascending_and_descending() {
        let mut rt = headless_rt(State::demo());

        let header_pos = rt
            .find("header/title")
            .expect("table title header should exist");

        rt.pointer_down(header_pos.0, header_pos.1);
        rt.pointer_up(header_pos.0, header_pos.1);
        rt.frame(0.1);

        let first_asc = rt.state.tracks[rt.state.visible_tracks[0]].title.clone();
        let last_asc = rt.state.tracks[*rt.state.visible_tracks.last().unwrap()]
            .title
            .clone();
        assert!(
            first_asc.to_lowercase() <= last_asc.to_lowercase(),
            "ascending sort expected {first_asc:?} <= {last_asc:?}"
        );

        rt.pointer_down(header_pos.0, header_pos.1);
        rt.pointer_up(header_pos.0, header_pos.1);
        rt.frame(0.2);

        let first_desc = rt.state.tracks[rt.state.visible_tracks[0]].title.clone();
        let last_desc = rt.state.tracks[*rt.state.visible_tracks.last().unwrap()]
            .title
            .clone();
        assert!(
            first_desc.to_lowercase() >= last_desc.to_lowercase(),
            "descending sort expected {first_desc:?} >= {last_desc:?}"
        );
        assert_ne!(first_asc, first_desc);
    }

    #[test]
    fn search_filters_with_diacritics_folding_and_escape_clears() {
        let mut rt = headless_rt(State::demo());
        let total = rt.state.visible_tracks.len();
        assert_eq!(total, 10_000);

        rt.key(key(Key::Text("/".into())));
        rt.frame(0.05);
        for ch in "sigur ros".chars() {
            rt.key(key(Key::Text(ch.to_string())));
        }
        rt.frame(0.1);

        assert_eq!(rt.state.search.text, "sigur ros");
        assert!(!rt.state.visible_tracks.is_empty());
        assert!(rt.state.visible_tracks.len() < total);
        assert!(
            rt.state
                .visible_tracks
                .iter()
                .all(|&i| rt.state.tracks[i].artist.contains("Sigur Rós"))
        );

        rt.key(key(Key::Escape));
        rt.frame(0.15);
        assert!(rt.state.search.text.is_empty());
        assert_eq!(rt.state.visible_tracks.len(), total);
    }

    #[test]
    fn the_clear_button_empties_the_search_and_keeps_the_field_focused() {
        let mut rt = headless_rt(State::demo());
        let total = rt.state.visible_tracks.len();

        rt.key(key(Key::Text("/".into())));
        rt.frame(0.05);
        for ch in "harbor".chars() {
            rt.key(key(Key::Text(ch.to_string())));
        }
        rt.frame(0.1);
        assert!(rt.state.visible_tracks.len() < total);

        let (x, y) = rt.find("search/action").expect("the clear button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.15);
        assert!(rt.state.search.text.is_empty());
        assert!(rt.state.search.focused);
        assert_eq!(rt.state.visible_tracks.len(), total);
        assert!(rt.find("search/action").is_none());
    }

    #[test]
    fn context_menu_play_next_inserts_after_current_track() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let current_id = s.current_track.expect("showcase track should be playing");
        let target_idx = s.visible_tracks[5];
        let target_id = s.tracks[target_idx].id;
        let target_key = s.track_keys[target_idx].clone();

        let mut rt = headless_rt(s);
        let (x, y) = rt.find(&target_key).expect("target row should be visible");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.menu.is_some());

        rt.click("ctx-play-next");
        rt.frame(0.2);

        assert!(rt.state.menu.is_none(), "menu item must close the menu");
        assert_eq!(rt.state.queue.current(), Some(current_id));
        let cur_idx = rt.state.queue.current_index().unwrap();
        assert_eq!(rt.state.queue.items()[cur_idx + 1], target_id);
    }

    #[test]
    fn space_toggles_play_pause_only_when_search_unfocused() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let mut rt = headless_rt(s);

        assert!(rt.state.playing);
        rt.key(key(Key::Text(" ".into())));
        rt.frame(0.05);
        assert!(!rt.state.playing);
        assert_eq!(rt.state.pending.last(), Some(&PlayerCommand::Pause));

        rt.key(key(Key::Text("/".into())));
        rt.frame(0.1);
        rt.key(key(Key::Text(" ".into())));
        rt.frame(0.15);
        assert!(!rt.state.playing);
        assert_eq!(rt.state.search.text, " ");
    }

    #[test]
    fn empty_state_add_folder_opens_folder_dialog_and_adds_selected_path() {
        let mut rt = headless_rt(State::empty());
        rt.click("add-folder");
        rt.frame(0.05);

        let (kind, opts) = rt
            .file_dialog()
            .expect("clicking add-folder should open native folder picker");
        assert_eq!(kind, FileDialogKind::Folder);
        assert_eq!(opts.title, "Add music folder");

        let chosen = PathBuf::from("/tmp/wrenn-test-music/Jazz");
        rt.resolve_file_dialog(Some(chosen.clone())).unwrap();
        rt.frame(0.1);

        assert_eq!(rt.state.music_folders, vec![chosen]);
        assert_eq!(
            rt.state.toast.as_ref().map(|t| t.message.as_str()),
            Some("Added folder wrenn-test-music/Jazz")
        );
    }

    #[test]
    fn loads_library_from_temp_data_dir_and_rescans_in_background() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        copy_dir_recursive(&fixtures_dir(), &music_dir);

        // Pre-populate the temp DB using wrenn-core's scanner (never touching real user dirs).
        let paths = DataPaths::from_data_dir(&data_dir);
        {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            let report = scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
            assert_eq!(report.added, 6);
        }

        let state = State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        assert!(state.loading, "startup must not block on SQLite");
        assert!(state.tracks.is_empty());

        let mut rt = headless_rt(state);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.scan_progress.is_none() && s.tracks.len() == 6
        });

        assert_eq!(rt.state.tracks.len(), 6);
        assert_eq!(rt.state.albums.len(), 3);
        assert_eq!(rt.state.music_folders, vec![music_dir]);

        rt.state.flush_on_quit();
    }

    #[test]
    fn track_advanced_advances_queue_and_preloads_next_with_repeat_modes() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let ids: Vec<TrackId> = s.tracks[0..3].iter().map(|t| t.id).collect();
        let paths: Vec<PathBuf> = s.tracks[0..3].iter().map(|t| t.path.clone()).collect();
        s.replace_queue(ids.clone(), 0);
        s.flush_player_commands();
        let init_cmds = fake.take_commands();
        let gen1 = s.playback_gen;
        assert_eq!(
            init_cmds,
            vec![
                PlayerCommand::Load {
                    path: paths[0].clone(),
                    start_paused: false,
                    generation: gen1,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(Some((paths[1].clone(), volume::DEFAULT_VOLUME))),
            ]
        );

        // Gapless advance from track 0 -> track 1 must advance queue and preload track 2.
        assert!(s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation: gen1,
            path: paths[1].clone(),
        }));
        s.flush_player_commands();
        assert_eq!(s.current_track, Some(ids[1]));
        assert_eq!(s.queue.current_index(), Some(1));
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((
                paths[2].clone(),
                volume::DEFAULT_VOLUME
            )))]
        );

        // Gapless advance to last track under Repeat::Off preloads None.
        s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation: gen1,
            path: paths[2].clone(),
        });
        s.flush_player_commands();
        assert_eq!(s.current_track, Some(ids[2]));
        assert_eq!(fake.take_commands(), vec![PlayerCommand::SetNext(None)]);

        // Switching to Repeat::All at the last track wraps and preloads track 0.
        s.cycle_repeat();
        s.flush_player_commands();
        assert_eq!(s.queue.repeat(), Repeat::All);
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((
                paths[0].clone(),
                volume::DEFAULT_VOLUME
            )))]
        );

        // Switching to Repeat::One preloads the current track (track 2) for gapless repeat.
        s.cycle_repeat();
        s.flush_player_commands();
        assert_eq!(s.queue.repeat(), Repeat::One);
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((
                paths[2].clone(),
                volume::DEFAULT_VOLUME
            )))]
        );
    }

    #[test]
    fn player_error_shows_toast_skips_to_next_and_stops_when_all_fail() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        s.replace_queue(vec![t0.id, t1.id], 0);
        s.flush_player_commands();
        fake.take_commands();

        // Error on track 0 -> toast "Couldn't play <title>" and load track 1.
        let gen1 = s.playback_gen;
        s.apply_player_event(PlayerEvent::Error {
            generation: gen1,
            path: t0.path.clone(),
            next_track: false,
            message: "corrupt".to_owned(),
        });
        s.flush_player_commands();

        assert_eq!(
            s.toast.as_ref().map(|n| n.message.as_str()),
            Some(format!("Couldn't play {}", t0.title).as_str())
        );
        assert_eq!(s.current_track, Some(t1.id));
        let gen2 = s.playback_gen;
        assert!(gen2 > gen1);
        let cmds = fake.take_commands();
        assert!(cmds.contains(&PlayerCommand::Load {
            path: t1.path.clone(),
            start_paused: false,
            generation: gen2,
            level: volume::DEFAULT_VOLUME,
        }));

        // If track 1 also fails, playback stops instead of looping forever.
        s.apply_player_event(PlayerEvent::Error {
            generation: gen2,
            path: t1.path.clone(),
            next_track: false,
            message: "missing".to_owned(),
        });
        s.flush_player_commands();
        assert!(!s.playing);
        assert!(fake.take_commands().contains(&PlayerCommand::Stop));
    }

    #[test]
    fn persistence_round_trip_restores_queue_position_and_volume_paused() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        copy_dir_recursive(&fixtures_dir().join("tagged"), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
        }

        // First session: play, set queue/position/volume/mute/shuffle/repeat, then quit.
        let (saved_queue, saved_current, saved_path) = {
            let mut rt = headless_rt(State::for_backend(BackendConfig {
                paths: paths.clone(),
                audio: AudioBackendMode::Disabled,
                media_controls: false,
            }));
            wait_until(&mut rt, Duration::from_secs(5), |s| {
                !s.loading && s.tracks.len() == 2 && s.scan_progress.is_none()
            });

            let ids: Vec<TrackId> = rt.state.tracks.iter().map(|t| t.id).collect();
            rt.state.replace_queue(ids.clone(), 1);
            rt.state.position_ms = 120;
            rt.state.set_base_volume(62);
            rt.state.set_volume(35);
            rt.state.toggle_mute();
            rt.state.cycle_repeat(); // Repeat::All
            rt.state.toggle_shuffle();

            let cur = rt.state.current_track.unwrap();
            let path = rt.state.track(cur).unwrap().path.clone();
            rt.state.flush_on_quit();
            (ids, cur, path)
        };

        // Second session: verify state is restored paused and seeks once Loaded arrives.
        let fake = FakePlayer::default();
        let mut state = State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        // Before the first frame, which may already restore the session.
        state.set_player(Box::new(fake.clone()));
        let mut rt2 = headless_rt(state);
        wait_until(&mut rt2, Duration::from_secs(5), |s| {
            !s.loading && s.tracks.len() == 2 && s.scan_progress.is_none()
        });

        assert_eq!(rt2.state.queue.items(), saved_queue.as_slice());
        assert_eq!(rt2.state.current_track, Some(saved_current));
        assert!(!rt2.state.playing, "restored session must start paused");
        assert_eq!(rt2.state.position_ms, 120);
        assert_eq!(rt2.state.volume, 35);
        assert_eq!(rt2.state.volumes.base(), 62);
        assert!(rt2.state.muted);
        assert!(rt2.state.queue.is_shuffled());
        assert_eq!(rt2.state.queue.repeat(), Repeat::All);

        let boot_cmds = fake.take_commands();
        let restored_gen = rt2.state.playback_gen;
        assert!(boot_cmds.contains(&PlayerCommand::SetVolume(100)));
        assert!(boot_cmds.contains(&PlayerCommand::SetMuted(true)));
        assert!(boot_cmds.contains(&PlayerCommand::Load {
            path: saved_path.clone(),
            start_paused: true,
            generation: restored_gen,
            level: 35,
        }));

        // Once libmpv reports Loaded, the deferred Seek to the saved position is issued.
        rt2.state.apply_player_event(PlayerEvent::Loaded {
            generation: restored_gen,
            path: saved_path,
            duration_ms: 300,
        });
        rt2.state.flush_player_commands();
        assert!(fake.take_commands().contains(&PlayerCommand::Seek(120)));

        rt2.state.flush_on_quit();
    }

    #[test]
    fn file_drop_adds_parent_folder_and_folders_popover_removes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("Jazz");
        copy_dir_recursive(&fixtures_dir().join("tagged"), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        let mut rt = headless_rt(State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        }));
        wait_until(&mut rt, Duration::from_secs(5), |s| !s.loading);
        assert!(rt.state.tracks.is_empty());

        // Drop a single audio file onto the window: adds its parent folder and scans it.
        let dropped_file = music_dir.join("01-sunrise.flac");
        rt.drop_files(vec![dropped_file], None);
        rt.frame(0.1);

        assert!(
            rt.state
                .toast
                .as_ref()
                .is_some_and(|t| t.message.starts_with("Added folder ")),
            "expected Added folder toast, got {:?}",
            rt.state.toast
        );

        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.tracks.len() == 2 && s.scan_progress.is_none()
        });
        assert_eq!(rt.state.music_folders, vec![music_dir]);

        // Open the folders popover and remove the folder.
        rt.click("folders-btn");
        rt.frame(0.2);
        assert!(rt.state.folders_open);

        rt.click("folder-remove-0");
        rt.frame(0.3);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.music_folders.is_empty() && s.tracks.is_empty()
        });

        rt.state.flush_on_quit();
    }

    #[test]
    fn window_title_reflects_playing_state() {
        let mut s = State::demo();
        assert_eq!(s.window_title(), "Wrenn");

        let tr = s.tracks[1].clone();
        s.play_from_visible(tr.id);
        assert_eq!(
            s.window_title(),
            format!("{} — {} · Wrenn", tr.title, tr.artist)
        );

        s.toggle_play(); // pause
        assert_eq!(s.window_title(), "Wrenn");
    }

    #[test]
    fn end_to_end_null_mpv_plays_scanned_fixture_to_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        copy_dir_recursive(&fixtures_dir().join("untagged"), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
        }

        let mut rt = headless_rt(State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Null,
            media_controls: false,
        }));

        // Wait for library load and initial scan; libmpv stays uninitialized until first playback.
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.tracks.len() == 2 && s.scan_progress.is_none()
        });
        assert!(
            rt.state.player.is_none(),
            "MpvPlayer should initialize lazily on first playback demand"
        );

        let wav = rt
            .state
            .tracks
            .iter()
            .find(|t| t.path.extension().and_then(|e| e.to_str()) == Some("wav"))
            .expect("plain-tone.wav fixture should be indexed")
            .id;

        rt.state.replace_queue(vec![wav], 0);
        rt.frame(0.1);

        // Wait for lazy libmpv (ao=null) init + playback of the ~300 ms WAV fixture to Ended.
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.player.is_some() && !s.playing && s.duration_ms > 0
        });
        assert_eq!(rt.state.current_track, Some(wav));

        rt.state.flush_on_quit();
    }

    #[test]
    fn refresh_library_preserves_selection_queue_and_now_playing_by_track_id() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);

        let playing_id = s.current_track.unwrap();
        let selected_key = s.table.selected().next().unwrap().to_owned();
        let queue_before = s.queue.items().to_vec();
        let current_idx_before = s.queue.current_index();

        // Simulate a rescan snapshot with the same TrackIds intact.
        let snapshot = worker::LibrarySnapshot {
            prepared: worker::PreparedLibrary::build(
                s.tracks.clone(),
                s.albums.clone(),
                s.artists.clone(),
                s.playlists.clone(),
                s.playlist_entries.clone(),
            ),
            folders: vec![PathBuf::from("/music/main")],
            previous_covers: Default::default(),
        };
        s.refresh_library(snapshot);

        assert_eq!(s.current_track, Some(playing_id));
        assert_eq!(s.queue.items(), queue_before.as_slice());
        assert_eq!(s.queue.current_index(), current_idx_before);
        assert!(s.table.is_selected(&selected_key));
    }

    #[test]
    fn responsive_resize_across_breakpoints_preserves_state() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        s.search = TextEdit::new("harbor");
        s.recompute();
        let selected_key = s.track_keys[s.visible_tracks[0]].clone();
        s.table.select(selected_key.clone());

        let mut rt = headless_rt(s);

        // 1. Desktop (1280x800): all 4 columns and volume bar present.
        assert!(rt.find("header/artist").is_some());
        assert!(rt.find("np-volume-row").is_some());
        assert!(rt.find("rail-tucked").is_none());

        // 2. Resize to Narrow (900x600): tucked by default, columns kept, state preserved.
        rt.set_viewport((900.0, 600.0), 1.0);
        rt.settle_all();
        rt.frame(0.05);
        assert!(rt.find("rail-tucked").is_some());
        assert!(rt.find("now-playing-peek").is_some());
        assert!(rt.find("header/artist").is_some());
        assert!(rt.find("np-volume-row").is_none());
        assert_eq!(rt.state.search.text, "harbor");
        assert!(rt.state.table.is_selected(&selected_key));

        // 3. Expand narrow rail via its folded corner: 264 px rail, columns kept, state preserved.
        rt.click("rail-toggle");
        rt.settle_all();
        rt.frame(0.30);
        assert!(rt.state.settings.player_open.narrow);
        assert!(rt.find("rail-expanded").is_some());
        assert!(rt.find("header/artist").is_some());
        assert_eq!(rt.state.search.text, "harbor");
        assert!(rt.state.table.is_selected(&selected_key));

        // 4. Resize to Small (420x620): stacked sheets with Up next tab, then switch to Songs.
        rt.set_viewport((420.0, 620.0), 1.0);
        rt.settle_all();
        rt.frame(0.35);
        assert!(rt.find("tab-queue").is_some());
        assert!(rt.find("now-playing").is_some());
        assert!(rt.find("rail-expanded").is_none());
        assert_eq!(rt.state.search.text, "harbor");
        assert!(rt.state.table.is_selected(&selected_key));

        rt.click("tab-songs");
        rt.settle_all();
        rt.frame(0.40);
        assert!(rt.find("tracks-compact-rows").is_some());
        assert!(rt.state.table.is_selected(&selected_key));

        // 5. Resize back to Desktop (1280x800): desktop restored, state intact.
        rt.set_viewport((1280.0, 800.0), 1.0);
        rt.settle_all();
        rt.frame(0.45);
        assert!(rt.find("header/artist").is_some());
        assert!(rt.find("np-volume-row").is_some());
        assert_eq!(rt.state.search.text, "harbor");
        assert!(rt.state.table.is_selected(&selected_key));
    }

    #[test]
    fn ctrl_e_opens_and_tucks_the_narrow_player() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(s)
            .on_key_capture(on_key)
            .headless_runtime((900.0, 600.0), env);
        rt.frame(0.0);

        assert!(!rt.state.settings.player_open.narrow);
        assert!(rt.find("rail-tucked").is_some());
        assert!(rt.find("header/artist").is_some());

        rt.key(key(Key::Command('e')));
        rt.settle_all();
        rt.frame(0.30);
        assert!(rt.state.settings.player_open.narrow);
        assert!(rt.find("rail-expanded").is_some());
        assert!(rt.find("header/artist").is_some());

        rt.key(key(Key::Command('e')));
        rt.settle_all();
        rt.frame(0.60);
        assert!(!rt.state.settings.player_open.narrow);
        assert!(rt.find("rail-tucked").is_some());
        assert!(rt.find("header/artist").is_some());
    }

    #[test]
    fn small_window_tabs_fit_at_380px_with_a_long_queue() {
        let mut s = State::demo();
        let ids: Vec<_> = s.tracks.iter().map(|tr| tr.id).collect();
        let queue: Vec<_> = ids.iter().copied().cycle().take(99_999).collect();
        s.replace_queue(queue, 0);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(s)
            .headless_runtime((380.0, 560.0), env);
        rt.frame(0.0);
        rt.settle_all();
        for tab in ["tab-queue", "tab-songs", "tab-artists", "tab-playlists"] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(tab))
                .unwrap_or_else(|| panic!("{tab} is missing"));
            assert!(
                el.rect[0] >= 16.0 && el.rect[0] + el.rect[2] <= 364.0 + 0.5,
                "{tab} overflowed the 380 px window: {:?}",
                el.rect
            );
        }
        rt.click("tab-artists");
        rt.frame(0.1);
        assert_eq!(rt.state.view, View::Artists);
    }

    #[test]
    fn popovers_and_empty_queue_stay_inside_window_at_380px() {
        let mut s = State::demo();
        s.music_folders = vec![PathBuf::from("/home/listener/Music/Library")];
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(s)
            .on_key_capture(on_key)
            .headless_runtime((380.0, 560.0), env);
        rt.frame(0.0);

        // Empty queue hint text must stay inside the 380 px window width.
        let empty_q = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("queue-empty"))
            .expect("queue-empty container should mount when queue is empty");
        assert!(
            empty_q.rect[0] >= 0.0 && empty_q.rect[0] + empty_q.rect[2] <= 380.0 + 0.5,
            "queue-empty rect overflowed 380 px window: {:?}",
            empty_q.rect
        );

        // Folders popover must stay inside the 380x560 window.
        rt.click("folders-btn");
        rt.settle_all();
        rt.frame(0.2);
        let pop = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("folders-popover-content"))
            .expect("folders popover content should be open");
        assert!(
            pop.rect[0] >= 0.0 && pop.rect[0] + pop.rect[2] <= 380.0 + 0.5,
            "folders popover overflowed horizontally at 380 px: {:?}",
            pop.rect
        );
        assert!(
            pop.rect[1] >= 0.0 && pop.rect[1] + pop.rect[3] <= 560.0 + 0.5,
            "folders popover overflowed vertically at 560 px: {:?}",
            pop.rect
        );

        // Close folders popover, switch to Songs tab, and open context menu near right edge.
        rt.key(key(Key::Escape));
        rt.settle_all();
        rt.frame(0.3);
        assert!(
            !rt.state.folders_open,
            "Escape should close folders popover"
        );
        rt.click("tab-songs");
        rt.settle_all();
        rt.frame(0.4);
        assert!(
            !rt.state.small_show_queue,
            "tab-songs should switch to Songs"
        );
        rt.frame(0.45);
        let target_key = rt.state.track_keys[rt.state.visible_tracks[0]].clone();
        let (_x, y) = rt.find(&target_key).expect("first compact song row");
        rt.secondary_down(340.0, y);
        rt.secondary_up(340.0, y);
        rt.settle_all();
        rt.frame(0.5);
        assert!(rt.state.menu.is_some());
        let menu_item = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("ctx-play"))
            .expect("context menu item should mount");
        assert!(
            menu_item.rect[0] >= 0.0 && menu_item.rect[0] + menu_item.rect[2] <= 380.0 + 0.5,
            "context menu overflowed horizontally at 380 px: {:?}",
            menu_item.rect
        );
    }

    #[derive(Clone, Debug, PartialEq)]
    enum MediaCall {
        Metadata(wrenn_platform::Metadata),
        Playback(wrenn_platform::Playback),
        Volume(f64),
    }

    #[derive(Clone, Default)]
    struct FakeMediaControls {
        calls: Arc<Mutex<Vec<MediaCall>>>,
    }

    impl FakeMediaControls {
        fn take(&self) -> Vec<MediaCall> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    impl state::MediaControlsSink for FakeMediaControls {
        fn set_metadata(
            &mut self,
            metadata: wrenn_platform::Metadata,
        ) -> Result<(), wrenn_platform::Error> {
            self.calls
                .lock()
                .unwrap()
                .push(MediaCall::Metadata(metadata));
            Ok(())
        }

        fn set_playback(
            &mut self,
            playback: wrenn_platform::Playback,
        ) -> Result<(), wrenn_platform::Error> {
            self.calls
                .lock()
                .unwrap()
                .push(MediaCall::Playback(playback));
            Ok(())
        }

        fn set_volume(&mut self, volume: f64) -> Result<(), wrenn_platform::Error> {
            self.calls.lock().unwrap().push(MediaCall::Volume(volume));
            Ok(())
        }
    }

    #[test]
    fn media_controls_sync_pushes_on_track_status_seek_volume_and_skips_position_ticks() {
        use wrenn_core::CoverId;
        use wrenn_platform::{Metadata as MediaMetadata, Playback as MediaPlayback};

        let mut s = State::demo();
        s.covers_dir = Some(PathBuf::from("/tmp/wrenn-covers"));
        s.tracks[0].cover = Some(CoverId("abc123".to_owned()));

        let fake = FakeMediaControls::default();
        s.set_media_controls(Box::new(fake.clone()));
        let init = fake.take();
        assert_eq!(
            init,
            vec![
                MediaCall::Metadata(MediaMetadata::default()),
                MediaCall::Playback(MediaPlayback::Stopped),
                MediaCall::Volume(0.75),
            ]
        );

        // Starting track 0 pushes metadata (including cover thumbnail path) and Playing @ 0 ms.
        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        s.replace_queue(vec![t0.id, t1.id], 0);
        s.sync_media_controls();
        assert_eq!(
            fake.take(),
            vec![
                MediaCall::Metadata(MediaMetadata {
                    title: Some(t0.title.clone()),
                    artist: Some(t0.artist.clone()),
                    album: Some(t0.album.clone()),
                    cover_path: Some(PathBuf::from("/tmp/wrenn-covers/abc123.jpg")),
                    duration_ms: Some(t0.duration_ms),
                }),
                MediaCall::Playback(MediaPlayback::Playing { position_ms: 0 }),
            ]
        );

        // Ordinary Position ticks must NOT push redundant D-Bus updates.
        let gen1 = s.playback_gen;
        s.apply_player_event(PlayerEvent::Position {
            generation: gen1,
            position_ms: 12_000,
        });
        s.sync_media_controls();
        s.apply_player_event(PlayerEvent::Position {
            generation: gen1,
            position_ms: 12_200,
        });
        s.sync_media_controls();
        assert!(
            fake.take().is_empty(),
            "Position ticks must not push MPRIS updates"
        );

        // Pausing pushes Paused with the latest position anchor.
        s.pause();
        s.sync_media_controls();
        assert_eq!(
            fake.take(),
            vec![MediaCall::Playback(MediaPlayback::Paused {
                position_ms: 12_200
            })]
        );

        // Resuming pushes Playing with the current position anchor.
        s.play();
        s.sync_media_controls();
        assert_eq!(
            fake.take(),
            vec![MediaCall::Playback(MediaPlayback::Playing {
                position_ms: 12_200
            })]
        );

        // Explicit seek pushes the new position even though playback status stays Playing.
        s.seek_ms(45_000);
        s.sync_media_controls();
        assert_eq!(
            fake.take(),
            vec![MediaCall::Playback(MediaPlayback::Playing {
                position_ms: 45_000
            })]
        );

        // Volume and mute changes push normalized volume (0.0 when muted).
        s.toggle_mute();
        s.sync_media_controls();
        assert_eq!(fake.take(), vec![MediaCall::Volume(0.0)]);

        s.set_volume(50);
        s.sync_media_controls();
        assert_eq!(fake.take(), vec![MediaCall::Volume(0.5)]);

        // Stop pushes empty metadata, Stopped, and the volume of songs without their own.
        s.stop_playback();
        s.sync_media_controls();
        assert_eq!(
            fake.take(),
            vec![
                MediaCall::Metadata(MediaMetadata::default()),
                MediaCall::Playback(MediaPlayback::Stopped),
                MediaCall::Volume(0.75),
            ]
        );
    }

    #[test]
    fn media_control_events_drive_playback_seek_volume_and_lifecycle() {
        use wrenn_platform::ControlEvent;

        let mut s = State::demo();
        let fake_player = FakePlayer::default();
        s.set_player(Box::new(fake_player.clone()));

        let ids: Vec<TrackId> = s.tracks[0..2].iter().map(|t| t.id).collect();
        s.replace_queue(ids.clone(), 0);
        s.flush_player_commands();
        fake_player.take_commands();

        let mut tx = Tx::default();

        // Pause / Play / Toggle
        assert!(s.apply_media_control(ControlEvent::Pause, &mut tx));
        assert!(!s.playing);
        assert!(s.apply_media_control(ControlEvent::Play, &mut tx));
        assert!(s.playing);
        assert!(s.apply_media_control(ControlEvent::Toggle, &mut tx));
        assert!(!s.playing);
        assert!(s.apply_media_control(ControlEvent::Toggle, &mut tx));
        assert!(s.playing);

        // SetPosition & relative Seek
        assert!(s.apply_media_control(ControlEvent::SetPosition(30_000), &mut tx));
        assert_eq!(s.position_ms, 30_000);
        assert!(s.apply_media_control(ControlEvent::Seek(10_000), &mut tx));
        assert_eq!(s.position_ms, 40_000);
        assert!(s.apply_media_control(ControlEvent::Seek(-15_000), &mut tx));
        assert_eq!(s.position_ms, 25_000);

        // Previous (> 3 s restarts current track to 0; <= 3 s steps back)
        assert!(s.apply_media_control(ControlEvent::Previous, &mut tx));
        assert_eq!(s.current_track, Some(ids[0]));
        assert_eq!(s.position_ms, 0);

        // Next advances to track 1
        assert!(s.apply_media_control(ControlEvent::Next, &mut tx));
        assert_eq!(s.current_track, Some(ids[1]));

        // SetVolume updates State::volume and unmutes when > 0
        s.toggle_mute();
        assert!(s.muted);
        assert!(s.apply_media_control(ControlEvent::SetVolume(0.42), &mut tx));
        assert_eq!(s.volume, 42);
        assert!(!s.muted);

        // Stop clears active track and queues PlayerCommand::Stop
        assert!(s.apply_media_control(ControlEvent::Stop, &mut tx));
        assert_eq!(s.current_track, None);
        assert!(!s.playing);
        s.flush_player_commands();
        assert!(fake_player.take_commands().contains(&PlayerCommand::Stop));

        // Play after Stop resumes from the queue cleanly
        assert!(s.apply_media_control(ControlEvent::Play, &mut tx));
        assert_eq!(s.current_track, Some(ids[1]));
        assert!(s.playing);

        // Raise and Quit are accepted without panicking in headless Tx
        assert!(!s.apply_media_control(ControlEvent::Raise, &mut tx));
        assert!(!s.apply_media_control(ControlEvent::Quit, &mut tx));
    }

    #[test]
    fn context_menu_add_to_playlist_appends_track_and_shows_toast() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let target_idx = s.visible_tracks[3];
        let target_id = s.tracks[target_idx].id;
        let target_key = s.track_keys[target_idx].clone();
        let before_len = s.playlist_entries[&PlaylistId(1)].len();

        let mut rt = headless_rt(s);
        let (x, y) = rt.find(&target_key).expect("target row should be visible");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.menu.is_some());

        // Clicking "Add to playlist" opens its submenu immediately.
        rt.click("ctx-add-playlist");
        rt.frame(0.2);
        assert!(
            rt.state.menu_playlist_sub,
            "Add to playlist submenu should open"
        );

        rt.click("ctx-add-pl-1");
        rt.frame(0.3);

        assert!(rt.state.menu.is_none());
        assert!(!rt.state.menu_playlist_sub);
        let entries = &rt.state.playlist_entries[&PlaylistId(1)];
        assert_eq!(entries.len(), before_len + 1);
        assert_eq!(entries.last().unwrap().track_id, Some(target_id));
        assert_eq!(
            rt.state.toast.as_ref().map(|t| t.message.as_str()),
            Some("Added to Late Night Paper")
        );
    }

    #[test]
    fn playlist_inline_rename_and_delete_confirm_popover() {
        let mut s = State::demo();
        s.set_view(View::Playlists);
        let mut rt = headless_rt(s);

        // Start inline rename on playlist 1 ("Late Night Paper"), type new name, and press Enter.
        rt.click("pl-rename-1");
        rt.frame(0.05);
        assert_eq!(rt.state.renaming_playlist, Some(PlaylistId(1)));

        rt.state.rename_edit = TextEdit::new("Midnight Sketches");
        rt.frame(0.1);
        rt.click("playlist-rename-save");
        rt.frame(0.15);

        assert_eq!(rt.state.renaming_playlist, None);
        assert_eq!(
            rt.state.playlist(PlaylistId(1)).unwrap().name,
            "Midnight Sketches"
        );

        // Delete playlist 2 via the confirmation popover.
        let before_count = rt.state.playlists.len();
        rt.click("pl-delete-2");
        rt.frame(0.2);
        assert_eq!(
            rt.state.delete_confirm,
            Some((PlaylistId(2), "pl-delete-2".to_owned()))
        );
        assert!(
            rt.find("playlist-delete-confirm").is_some(),
            "delete confirmation popover button should be mounted"
        );

        rt.click("playlist-delete-confirm");
        rt.frame(0.25);

        assert!(rt.state.delete_confirm.is_none());
        assert_eq!(rt.state.playlists.len(), before_count - 1);
        assert!(rt.state.playlist(PlaylistId(2)).is_none());
    }

    #[test]
    fn save_queue_as_playlist_creates_playlist_from_queue() {
        let mut s = State::demo();
        let ids: Vec<TrackId> = s.tracks[0..4].iter().map(|t| t.id).collect();
        s.replace_queue(ids.clone(), 0);
        let before_playlists = s.playlists.len();

        let mut rt = headless_rt(s);
        rt.click("queue-save-playlist");
        rt.frame(0.1);

        assert_eq!(rt.state.playlists.len(), before_playlists + 1);
        let saved = rt
            .state
            .playlists
            .iter()
            .find(|p| p.name == "Queue")
            .expect("saved queue playlist should exist");
        assert_eq!(saved.track_count, 4);
        let saved_ids: Vec<Option<TrackId>> = rt.state.playlist_entries[&saved.id]
            .iter()
            .map(|e| e.track_id)
            .collect();
        assert_eq!(saved_ids, ids.into_iter().map(Some).collect::<Vec<_>>());
        assert_eq!(
            rt.state.toast.as_ref().map(|t| t.message.as_str()),
            Some("Saved queue as Queue")
        );
    }

    #[test]
    fn playlist_detail_remove_entry_via_context_menu_and_reorder() {
        let mut s = State::demo();
        s.set_view(View::Playlist(PlaylistId(1)));
        let initial_len = s.playlist_entries[&PlaylistId(1)].len();
        let first_title = s.playlist_entries[&PlaylistId(1)][0].title.clone();
        let second_title = s.playlist_entries[&PlaylistId(1)][1].title.clone();
        let first_uid = s.playlist_entry_uids[&PlaylistId(1)][0].clone();

        let mut rt = headless_rt(s);

        // Move index 0 -> index 1 directly (SortableList on_move callback calls move_playlist_entry).
        rt.state.move_playlist_entry(PlaylistId(1), 0, 1);
        rt.frame(0.05);
        rt.settle_all();
        rt.frame(0.1);
        assert_eq!(
            rt.state.playlist_entries[&PlaylistId(1)][0].title,
            second_title
        );
        assert_eq!(
            rt.state.playlist_entries[&PlaylistId(1)][1].title,
            first_title
        );

        // Right-click the moved item and choose "Remove from playlist".
        let row_key = format!("playlist-entries-item-{first_uid}");
        let (x, y) = rt
            .find(&row_key)
            .expect("sortable playlist entry row should be visible");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.15);
        assert!(rt.state.menu.is_some());
        assert_eq!(rt.state.menu_playlist_entry, Some((PlaylistId(1), 1)));

        rt.click("ctx-remove-from-playlist");
        rt.frame(0.25);

        assert!(rt.state.menu.is_none());
        assert_eq!(
            rt.state.playlist_entries[&PlaylistId(1)].len(),
            initial_len - 1
        );
        assert!(
            !rt.state.playlist_entries[&PlaylistId(1)]
                .iter()
                .any(|e| e.title == first_title)
        );
    }

    #[test]
    fn import_and_export_playlist_in_temp_data_dir_and_via_file_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        copy_dir_recursive(&fixtures_dir(), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        let export_path = tmp.path().join("exports/road-trip.wrenn");
        let drop_path = tmp.path().join("drops/portable.wrenn");

        {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
            let tracks = lib.all_tracks().unwrap();
            let pl = lib.create_playlist("Road Trip").unwrap();
            let entries: Vec<wrenn_core::NewPlaylistEntry> = tracks
                .iter()
                .take(2)
                .map(wrenn_core::NewPlaylistEntry::from_track)
                .collect();
            lib.set_playlist_entries(pl.id, &entries).unwrap();

            // Write a separate `.wrenn` file to test drag-and-drop import (1 matched + 1 missing).
            let sunrise = tracks
                .iter()
                .find(|t| t.tag_title == "Sunrise")
                .expect("Sunrise fixture track");
            fs::create_dir_all(drop_path.parent().unwrap()).unwrap();
            let drop_json = format!(
                r#"{{
                    "format": "wrenn-playlist",
                    "version": 1,
                    "name": "Late night",
                    "created": "2026-12-13T01:00:00Z",
                    "updated": "2026-12-13T01:00:00Z",
                    "tracks": [
                        {{
                            "path": {},
                            "title": "Sunrise",
                            "artist": "The Wrens",
                            "album": "Morning Songs",
                            "duration_ms": {}
                        }},
                        {{
                            "path": "/missing/archive/ghost.flac",
                            "title": "Ghost",
                            "artist": "Nobody",
                            "album": "Nowhere",
                            "duration_ms": 180000
                        }}
                    ]
                }}"#,
                json_path(&sunrise.path),
                sunrise.duration_ms
            );
            fs::write(&drop_path, drop_json).unwrap();
        }

        let state = State::for_backend(BackendConfig {
            paths: paths.clone(),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        let mut rt = headless_rt(state);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.scan_progress.is_none() && s.tracks.len() == 6 && s.playlists.len() == 1
        });

        rt.state.set_view(View::Playlists);
        rt.frame(0.1);

        // 1. Export playlist 1 via Export button -> save dialog -> background thread -> toast.
        let pl_id = rt.state.playlists[0].id;
        rt.click(&format!("pl-export-{}", pl_id.0));
        rt.frame(0.15);

        let (kind, opts) = rt
            .file_dialog()
            .expect("Export button should open Save dialog");
        assert_eq!(kind, FileDialogKind::Save);
        assert_eq!(opts.file_name.as_deref(), Some("Road Trip.wrenn"));
        rt.resolve_file_dialog(Some(export_path.clone())).unwrap();
        rt.frame(0.2);

        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.toast
                .as_ref()
                .is_some_and(|t| t.message.starts_with("Exported to "))
        });
        assert!(export_path.is_file(), "exported .wrenn file should exist");

        // 2. Import the exported `.wrenn` file via the Import button -> open dialog -> background thread.
        rt.state.toast = None;
        rt.click("playlist-import-btn");
        rt.frame(0.3);

        let (kind, opts) = rt
            .file_dialog()
            .expect("Import button should open file dialog");
        assert_eq!(kind, FileDialogKind::Open);
        assert!(
            opts.filters
                .iter()
                .any(|(_, exts)| exts.iter().any(|e| e == "wrenn")
                    && exts.iter().any(|e| e == "m3u8"))
        );
        rt.resolve_file_dialog(Some(export_path)).unwrap();
        rt.frame(0.35);

        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.playlists.len() == 2
                && s.toast
                    .as_ref()
                    .is_some_and(|t| t.message == "Imported Road Trip: 2 songs")
        });

        // 3. Dropping a `.wrenn` file imports it instead of adding its parent folder.
        let folders_before = rt.state.music_folders.clone();
        rt.drop_files(vec![drop_path], None);
        rt.frame(0.4);

        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.playlists.len() == 3
                && s.toast
                    .as_ref()
                    .is_some_and(|t| t.message == "Imported Late night: 1 song, 1 missing")
        });
        assert_eq!(
            rt.state.music_folders, folders_before,
            "dropping a playlist file must not add its parent directory as a music folder"
        );

        let imported = rt
            .state
            .playlists
            .iter()
            .find(|p| p.name == "Late night")
            .expect("dropped playlist should be imported");
        let imported_entries = &rt.state.playlist_entries[&imported.id];
        assert_eq!(imported_entries.len(), 2);
        assert!(!imported_entries[0].is_missing());
        assert!(imported_entries[1].is_missing());

        // 4. Export as M3U8 via filter_index = Some(1) even when path ends with `.wrenn`.
        rt.state.toast = None;
        let m3u8_expected = tmp.path().join("exports/road-trip.m3u8");
        rt.click(&format!("pl-export-{}", pl_id.0));
        rt.frame(0.45);
        rt.resolve_save_file_dialog(Some(SaveFileChoice {
            path: tmp.path().join("exports/road-trip.wrenn"),
            filter_index: Some(1),
        }))
        .unwrap();
        rt.frame(0.5);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.toast
                .as_ref()
                .is_some_and(|t| t.message.contains("road-trip.m3u8"))
        });
        let m3u8_text = fs::read_to_string(&m3u8_expected).expect("exported .m3u8 file");
        assert!(m3u8_text.starts_with("#EXTM3U"));

        rt.state.flush_on_quit();
    }

    #[test]
    fn context_menu_new_playlist_seeds_track_and_commits_on_enter() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let target_idx = s.visible_tracks[2];
        let target_id = s.tracks[target_idx].id;
        let target_key = s.track_keys[target_idx].clone();
        let before_count = s.playlists.len();

        let mut rt = headless_rt(s);
        let (x, y) = rt.find(&target_key).expect("target row should be visible");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);

        rt.click("ctx-add-playlist");
        rt.frame(0.2);
        rt.click("ctx-add-pl-new");
        rt.frame(0.3);

        assert_eq!(rt.state.view, View::Playlists);
        assert!(rt.state.creating_playlist);
        assert_eq!(rt.state.new_playlist_seed_tracks, vec![target_id]);

        for ch in "Morning Commute".chars() {
            rt.key(key(Key::Text(ch.to_string())));
        }
        rt.frame(0.35);
        rt.key(key(Key::Enter));
        rt.frame(0.4);

        assert!(!rt.state.creating_playlist);
        assert_eq!(rt.state.playlists.len(), before_count + 1);
        let created = rt
            .state
            .playlists
            .iter()
            .find(|p| p.name == "Morning Commute")
            .expect("new playlist should be created");
        assert_eq!(created.track_count, 1);
        assert_eq!(
            rt.state.playlist_entries[&created.id][0].track_id,
            Some(target_id)
        );
        assert_eq!(
            rt.state.toast.as_ref().map(|t| t.message.as_str()),
            Some("Added to Morning Commute")
        );
    }

    #[test]
    fn missing_playlist_entry_is_skipped_by_playback_and_relinked_after_rescan() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        let tagged_dir = music_dir.join("tagged");
        fs::create_dir_all(&tagged_dir).unwrap();

        // Start with only one audio file present; the second file will arrive before rescan.
        let sunrise_src = fixtures_dir().join("tagged/01-sunrise.flac");
        let cafe_src = fixtures_dir().join("tagged/02-cafe.mp3");
        let sunrise_dst = tagged_dir.join("01-sunrise.flac");
        let cafe_dst = tagged_dir.join("02-cafe.mp3");
        fs::copy(&sunrise_src, &sunrise_dst).unwrap();

        let paths = DataPaths::from_data_dir(&data_dir);
        {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
        }

        let wrenn_path = tmp.path().join("relink-test.wrenn");
        let wrenn_json = format!(
            r#"{{
                "format": "wrenn-playlist",
                "version": 1,
                "name": "Morning Mix",
                "tracks": [
                    {{
                        "path": {},
                        "title": "Sunrise",
                        "artist": "The Wrens",
                        "album": "Morning Songs",
                        "duration_ms": 1000
                    }},
                    {{
                        "path": {},
                        "title": "Café",
                        "artist": "The Wrens",
                        "album": "Morning Songs",
                        "duration_ms": 1000
                    }}
                ]
            }}"#,
            json_path(&sunrise_dst),
            json_path(&cafe_dst)
        );
        fs::write(&wrenn_path, wrenn_json).unwrap();

        let state = State::for_backend(BackendConfig {
            paths: paths.clone(),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        let mut rt = headless_rt(state);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.scan_progress.is_none() && s.tracks.len() == 1
        });

        // Import the `.wrenn` file: 1 matched, 1 missing.
        rt.drop_files(vec![wrenn_path], None);
        rt.frame(0.1);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.playlists.len() == 1
                && s.toast
                    .as_ref()
                    .is_some_and(|t| t.message == "Imported Morning Mix: 1 song, 1 missing")
        });

        let pl_id = rt.state.playlists[0].id;
        assert_eq!(rt.state.playlist_entries[&pl_id].len(), 2);
        assert!(!rt.state.playlist_entries[&pl_id][0].is_missing());
        assert!(rt.state.playlist_entries[&pl_id][1].is_missing());

        // Playing the playlist skips the missing entry.
        rt.state.set_view(View::Playlists);
        rt.frame(0.15);
        rt.click(&format!("pl-play-{}", pl_id.0));
        rt.frame(0.2);
        assert_eq!(
            rt.state.queue.len(),
            1,
            "missing entry should be skipped when playing a playlist"
        );

        // Add the missing file to the music folder and trigger a background rescan.
        fs::copy(&cafe_src, &cafe_dst).unwrap();
        rt.state.request_rescan();
        rt.frame(0.25);

        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.tracks.len() == 2
                && s.scan_progress.is_none()
                && s.playlist_entries
                    .get(&pl_id)
                    .is_some_and(|entries| entries.len() == 2 && !entries[1].is_missing())
        });

        // After relinking, playing the playlist queues both tracks.
        rt.click(&format!("pl-play-{}", pl_id.0));
        rt.frame(0.3);
        assert_eq!(rt.state.queue.len(), 2);

        rt.state.flush_on_quit();
    }

    #[test]
    fn play_after_ended_reloads_track_and_preloads_next() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        s.replace_queue(vec![t0.id], 0);
        s.flush_player_commands();
        let gen1 = s.playback_gen;
        fake.take_commands();

        // Natural EOF at end of Repeat::Off queue clears loaded_in_player.
        assert!(s.apply_player_event(PlayerEvent::Ended { generation: gen1 }));
        assert!(!s.playing);
        assert!(!s.loaded_in_player);
        assert_eq!(s.current_track, Some(t0.id));

        // Appending a track while idle after Ended does not send a dropped SetNext yet.
        s.add_to_queue(t1.id);
        s.flush_player_commands();
        assert!(fake.take_commands().is_empty());

        // Pressing Play must issue a fresh Load + SetNext instead of a no-op Play.
        s.play();
        s.flush_player_commands();
        assert!(s.playing);
        assert!(s.loaded_in_player);
        let gen2 = s.playback_gen;
        assert!(gen2 > gen1);
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t0.path.clone(),
                    start_paused: false,
                    generation: gen2,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(Some((t1.path.clone(), volume::DEFAULT_VOLUME))),
            ]
        );
    }

    #[test]
    fn error_on_current_track_ignores_stale_track_advanced_and_stays_paused_on_restore() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        let t2 = s.tracks[2].clone();
        s.replace_queue(vec![t0.id, t1.id, t2.id], 0);
        s.flush_player_commands();
        let gen1 = s.playback_gen;
        fake.take_commands();

        // Error on A advances once to B and bumps generation.
        assert!(s.apply_player_event(PlayerEvent::Error {
            generation: gen1,
            path: t0.path.clone(),
            next_track: false,
            message: "corrupt".to_owned(),
        }));
        s.flush_player_commands();
        let gen2 = s.playback_gen;
        assert!(gen2 > gen1);
        assert_eq!(s.current_track, Some(t1.id));
        assert!(s.playing);
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t1.path.clone(),
                    start_paused: false,
                    generation: gen2,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(Some((t2.path.clone(), volume::DEFAULT_VOLUME))),
            ]
        );

        // Even if a stale TrackAdvanced(B, gen1) were queued, State must drop it instead of
        // double-advancing to C.
        assert!(!s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation: gen1,
            path: t1.path.clone(),
        }));
        assert_eq!(s.current_track, Some(t1.id));
        assert!(fake.take_commands().is_empty());

        // Paused session restore: if the restored track fails, skipping to B must stay paused.
        s.restore_playback(persistence::PersistedPlayback {
            queue: vec![t0.id, t1.id],
            current_index: Some(0),
            position_ms: 15_000,
            volume: 70,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
        });
        s.flush_player_commands();
        let restore_gen = s.playback_gen;
        assert!(!s.playing);
        fake.take_commands();

        assert!(s.apply_player_event(PlayerEvent::Error {
            generation: restore_gen,
            path: t0.path.clone(),
            next_track: false,
            message: "missing".to_owned(),
        }));
        s.flush_player_commands();
        assert!(!s.playing, "error during paused restore must stay paused");
        assert_eq!(s.current_track, Some(t1.id));
        let next_gen = s.playback_gen;
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t1.path.clone(),
                    start_paused: true,
                    generation: next_gen,
                    level: 70,
                },
                PlayerCommand::SetNext(None),
            ]
        );
    }

    #[test]
    fn error_on_preloaded_next_skips_once_and_wraps_two_track_repeat_all() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        let t2 = s.tracks[2].clone();

        // 1. 2-track Repeat::All queue [A (good), B (corrupt)]: A finishes, preloaded B fails ->
        //    must advance past B once and wrap back to A without retrying B or stopping.
        s.queue.set_repeat(Repeat::All);
        s.replace_queue(vec![t0.id, t1.id], 0);
        s.flush_player_commands();
        let gen1 = s.playback_gen;
        fake.take_commands();

        assert!(s.apply_player_event(PlayerEvent::Error {
            generation: gen1,
            path: t1.path.clone(),
            next_track: true,
            message: "corrupt".to_owned(),
        }));
        s.flush_player_commands();
        assert!(s.playing, "2-track Repeat::All should wrap back to A");
        assert_eq!(s.current_track, Some(t0.id));
        assert_eq!(
            s.toast.as_ref().map(|n| n.message.as_str()),
            Some(format!("Couldn't play {}", t1.title).as_str())
        );
        let gen2 = s.playback_gen;
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t0.path.clone(),
                    start_paused: false,
                    generation: gen2,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(Some((t1.path.clone(), volume::DEFAULT_VOLUME))),
            ]
        );

        // 2. 3-track Repeat::Off queue [A, B (corrupt), C]: preloaded B fails -> skips straight to C.
        s.queue.set_repeat(Repeat::Off);
        s.replace_queue(vec![t0.id, t1.id, t2.id], 0);
        s.flush_player_commands();
        let gen3 = s.playback_gen;
        fake.take_commands();

        assert!(s.apply_player_event(PlayerEvent::Error {
            generation: gen3,
            path: t1.path.clone(),
            next_track: true,
            message: "corrupt".to_owned(),
        }));
        s.flush_player_commands();
        assert_eq!(s.current_track, Some(t2.id));
        assert!(s.playing);
        let gen4 = s.playback_gen;
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t2.path.clone(),
                    start_paused: false,
                    generation: gen4,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(None),
            ]
        );

        // 3. 2-track Repeat::Off queue [A, B (corrupt)]: preloaded B fails -> stops without retrying B.
        s.replace_queue(vec![t0.id, t1.id], 0);
        s.flush_player_commands();
        let gen5 = s.playback_gen;
        fake.take_commands();

        assert!(s.apply_player_event(PlayerEvent::Error {
            generation: gen5,
            path: t1.path.clone(),
            next_track: true,
            message: "corrupt".to_owned(),
        }));
        s.flush_player_commands();
        assert!(!s.playing);
        assert!(!s.loaded_in_player);
        assert_eq!(s.current_track, Some(t1.id));
        assert_eq!(fake.take_commands(), vec![PlayerCommand::Stop]);
    }

    #[test]
    fn stale_track_advanced_after_manual_skip_or_replace_queue_is_ignored() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let t0 = s.tracks[0].clone();
        let t1 = s.tracks[1].clone();
        let t2 = s.tracks[2].clone();
        let t3 = s.tracks[3].clone();

        s.replace_queue(vec![t0.id, t1.id, t2.id], 0);
        s.flush_player_commands();
        let gen1 = s.playback_gen;
        fake.take_commands();

        // User manually skips to track 1 while a TrackAdvanced(t1, gen1) is still in flight.
        s.next_track();
        s.flush_player_commands();
        assert_eq!(s.current_track, Some(t1.id));
        fake.take_commands();

        assert!(!s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation: gen1,
            path: t1.path.clone(),
        }));
        assert!(!s.apply_player_event(PlayerEvent::Position {
            generation: gen1,
            position_ms: 99_000,
        }));
        assert!(!s.apply_player_event(PlayerEvent::Ended { generation: gen1 }));
        assert_eq!(s.current_track, Some(t1.id));
        assert_eq!(s.position_ms, 0);
        assert!(s.playing);

        // User replaces the queue while a TrackAdvanced from gen2 is in flight.
        let gen2 = s.playback_gen;
        s.replace_queue(vec![t3.id, t0.id], 0);
        s.flush_player_commands();
        fake.take_commands();

        assert!(!s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation: gen2,
            path: t2.path.clone(),
        }));
        assert_eq!(s.current_track, Some(t3.id));
        assert!(fake.take_commands().is_empty());
    }

    #[test]
    fn next_track_at_end_of_queue_stops_cleanly_and_play_restarts_from_zero() {
        use wrenn_platform::Playback as MediaPlayback;

        let mut s = State::demo();
        let fake = FakePlayer::default();
        let media = FakeMediaControls::default();
        s.set_player(Box::new(fake.clone()));
        s.set_media_controls(Box::new(media.clone()));

        let t0 = s.tracks[0].clone();
        s.replace_queue(vec![t0.id], 0);
        s.flush_player_commands();
        s.sync_media_controls();
        let gen1 = s.playback_gen;
        s.apply_player_event(PlayerEvent::Position {
            generation: gen1,
            position_ms: 42_000,
        });
        assert_eq!(s.position_ms, 42_000);
        fake.take_commands();
        media.take();

        // Pressing Next at the end of a Repeat::Off queue stops cleanly and resets position to 0.
        s.next_track();
        s.flush_player_commands();
        s.sync_media_controls();
        assert!(!s.playing);
        assert!(!s.loaded_in_player);
        assert_eq!(s.position_ms, 0);
        assert_eq!(fake.take_commands(), vec![PlayerCommand::Stop]);
        assert!(
            media
                .take()
                .contains(&MediaCall::Playback(MediaPlayback::Paused {
                    position_ms: 0
                })),
            "MPRIS must receive position 0 after next_track stops at queue end"
        );

        // Pressing Play afterwards must reload from 0 rather than sending Play on a paused offset.
        s.play();
        s.flush_player_commands();
        let gen2 = s.playback_gen;
        assert!(s.playing);
        assert!(s.loaded_in_player);
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::Load {
                    path: t0.path.clone(),
                    start_paused: false,
                    generation: gen2,
                    level: volume::DEFAULT_VOLUME,
                },
                PlayerCommand::SetNext(None),
            ]
        );
    }

    #[test]
    fn seek_and_prev_with_nothing_loaded_are_noops() {
        let mut s = State::demo();
        assert_eq!(s.current_track, None);
        assert!(s.pending.is_empty());

        s.seek_ms(0);
        s.seek_ms(12_000);
        s.seek_frac(0.5);
        s.seek_relative_ms(5_000);
        s.prev_track();
        s.next_track();

        assert!(
            s.pending.is_empty(),
            "seek/prev/next with nothing loaded must not queue commands (which would spawn libmpv): {:?}",
            s.pending
        );
        assert_eq!(s.position_ms, 0);
    }

    #[test]
    fn shuffle_queue_shows_playback_order_and_drag_reorder_updates_next_track() {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));

        let ids: Vec<TrackId> = s.tracks[0..6].iter().map(|t| t.id).collect();
        s.replace_queue(ids.clone(), 0);
        s.flush_player_commands();
        fake.take_commands();

        let ver_before = s.queue_version;
        s.toggle_shuffle();
        s.flush_player_commands();
        assert!(s.queue.is_shuffled());
        assert!(
            s.queue_version > ver_before,
            "toggling shuffle must bump queue_version so virtualized queue rows re-order"
        );

        let shuffled_order: Vec<TrackId> = s.queue.playback_iter().collect();
        assert_eq!(shuffled_order[0], ids[0]);
        assert_eq!(&shuffled_order[1..], s.queue.upcoming().as_slice());

        // Expected SetNext after enabling shuffle is the shuffled second track.
        let expected_first_next = s.track(shuffled_order[1]).unwrap().path.clone();
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((
                expected_first_next,
                volume::DEFAULT_VOLUME
            )))]
        );

        // Drag the last row in shuffled playback order (pos 5) right after current (pos 1).
        let dragged_id = shuffled_order[5];
        let dragged_path = s.track(dragged_id).unwrap().path.clone();
        s.move_queue_item(5, 1);
        s.flush_player_commands();
        assert_eq!(s.queue.current(), Some(ids[0]));
        assert_eq!(s.queue.peek_next(), Some(dragged_id));
        assert_eq!(s.queue.upcoming()[0], dragged_id);
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((
                dragged_path.clone(),
                volume::DEFAULT_VOLUME
            )))]
        );

        // Verify clicking/jumping and removing in shuffled playback order act on playback rows,
        // and that the UI renders consistent keys across Desktop, Narrow, and Small viewports.
        let removed_id = s.queue.playback_iter().nth(2).unwrap();
        s.remove_queue_index(2);
        s.flush_player_commands();
        assert!(
            !s.queue.playback_iter().any(|id| id == removed_id),
            "remove_queue_index(2) must remove playback-order row 2"
        );
        fake.take_commands();

        let mut rt = headless_rt(s);
        // Desktop queue row 1 key must match the dragged track's UID (at its logical item index).
        let dragged_item_idx = rt.state.queue.order_index(1).unwrap();
        let dragged_uid_key = format!("queue-item-q{}", rt.state.queue_uids[dragged_item_idx]);
        assert!(
            rt.find(&dragged_uid_key).is_some(),
            "Desktop queue must render dragged track {dragged_uid_key} in playback order"
        );

        // Next track actually plays the dragged track.
        rt.state.next_track();
        rt.state.flush_player_commands();
        assert_eq!(rt.state.current_track, Some(dragged_id));
        let next_cmds = fake.take_commands();
        assert!(next_cmds.iter().any(|cmd| matches!(
            cmd,
            PlayerCommand::Load { path, start_paused: false, .. } if *path == dragged_path
        )));

        // Narrow tucked, narrow expanded, and small viewports all render cleanly while shuffled.
        rt.set_viewport((900.0, 600.0), 1.0);
        rt.settle_all();
        rt.frame(0.1);
        rt.state.toggle_player();
        rt.settle_all();
        rt.frame(0.35);
        rt.set_viewport((420.0, 620.0), 1.0);
        rt.settle_all();
        rt.frame(0.45);
    }

    #[test]
    fn quit_flushes_pending_commands_and_latest_playback_fifo_before_shutdown() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        let export_path = tmp.path().join("exports/quit-export.wrenn");
        copy_dir_recursive(&fixtures_dir().join("tagged"), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        let pl_id = {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
            let tracks = lib.all_tracks().unwrap();
            let pl = lib.create_playlist("Before Quit").unwrap();
            lib.set_playlist_entries(
                pl.id,
                &[wrenn_core::NewPlaylistEntry::from_track(&tracks[0])],
            )
            .unwrap();
            pl.id
        };

        let mut rt = headless_rt(State::for_backend(BackendConfig {
            paths: paths.clone(),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        }));
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.scan_progress.is_none() && s.tracks.len() == 2 && s.playlists.len() == 1
        });

        // Queue a stale older SavePlayback directly on the worker channel before the newer state.
        let stale = persistence::PersistedPlayback {
            queue: vec![rt.state.tracks[0].id],
            current_index: Some(0),
            position_ms: 1_000,
            volume: 25,
            muted: true,
            shuffle: false,
            repeat: Repeat::Off,
        };
        let _ = rt
            .state
            .backend
            .as_ref()
            .unwrap()
            .lib_tx
            .send(worker::LibraryCommand::SavePlayback(stale));

        // Queue an optimistic rename, a playlist export, and update final playback state without
        // pumping another poll frame before quit.
        rt.state.renaming_playlist = Some(pl_id);
        rt.state.rename_edit = TextEdit::new("Saved On Quit");
        rt.state.commit_rename_playlist();
        rt.state.export_playlist_to(pl_id, export_path.clone());
        let first_id = rt.state.tracks[0].id;
        rt.state.replace_queue(vec![first_id], 0);
        rt.state.position_ms = 42_000;
        rt.state.set_base_volume(88);
        rt.state.set_volume(35);

        // `flush_on_quit` must send remaining intents + final SavePlayback + Shutdown FIFO and join
        // `wrenn-library` before returning.
        rt.state.flush_on_quit();

        let lib = Library::open(&paths.db_path).unwrap();
        let playlists = lib.playlists().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].name, "Saved On Quit");
        assert!(
            export_path.is_file(),
            "queued playlist export must finish before shutdown returns"
        );
        let exported_text = fs::read_to_string(&export_path).unwrap();
        assert!(exported_text.contains("\"name\": \"Saved On Quit\""));

        let saved = persistence::load_playback_state(&lib);
        assert_eq!(saved.volume, 88);
        assert_eq!(
            lib.song_volumes()
                .unwrap()
                .into_values()
                .collect::<Vec<_>>(),
            [35]
        );
        assert_eq!(saved.position_ms, 42_000);
        assert!(!saved.muted);
    }

    #[test]
    fn scan_finished_does_not_revert_pending_optimistic_playlist_edit() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("music");
        copy_dir_recursive(&fixtures_dir().join("tagged"), &music_dir);

        let paths = DataPaths::from_data_dir(&data_dir);
        let pl_id = {
            let mut lib = Library::open(&paths.db_path).unwrap();
            lib.add_folder(&music_dir).unwrap();
            scan(
                std::slice::from_ref(&music_dir),
                &mut lib,
                &paths.covers_dir,
                |_| {},
            )
            .unwrap();
            lib.create_playlist("Original Name").unwrap().id
        };

        let mut rt = headless_rt(State::for_backend(BackendConfig {
            paths: paths.clone(),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        }));
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.scan_progress.is_none() && s.tracks.len() == 2 && s.playlists.len() == 1
        });

        // Add a new audio file and queue a Rescan followed immediately by an optimistic rename so
        // `ScanFinished` (built before the rename runs) arrives ahead of `PlaylistsUpdated`.
        fs::copy(
            fixtures_dir().join("folder-cover/01-rain.ogg"),
            music_dir.join("01-rain.ogg"),
        )
        .unwrap();
        rt.state.request_rescan();
        rt.state.renaming_playlist = Some(pl_id);
        rt.state.rename_edit = TextEdit::new("Renamed During Scan");
        rt.state.commit_rename_playlist();

        // Pump frame-by-frame until all 3 tracks are loaded; the playlist name must NEVER revert
        // to "Original Name" on any intermediate frame!
        let start = Instant::now();
        let mut t = 0.05;
        let mut saw_three_tracks = false;
        while start.elapsed() < Duration::from_secs(5) {
            rt.frame(t);
            t += 0.05;
            assert_eq!(
                rt.state.playlist(pl_id).unwrap().name,
                "Renamed During Scan",
                "ScanFinished must not revert pending optimistic playlist edit"
            );
            if rt.state.tracks.len() == 3 && rt.state.scan_progress.is_none() {
                saw_three_tracks = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_three_tracks, "rescan should have indexed the 3rd track");

        rt.state.flush_on_quit();
        let lib = Library::open(&paths.db_path).unwrap();
        assert_eq!(lib.playlists().unwrap()[0].name, "Renamed During Scan");
    }

    #[test]
    fn launch_paths_play_audio_files_and_import_playlists() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let music_dir = tmp.path().join("album");
        copy_dir_recursive(&fixtures_dir().join("tagged"), &music_dir);
        let sunrise_path = music_dir.join("01-sunrise.flac");
        let cafe_path = music_dir.join("02-cafe.mp3");

        let wrenn_path = tmp.path().join("launch-mix.wrenn");
        let wrenn_json = format!(
            r#"{{
                "format": "wrenn-playlist",
                "version": 1,
                "name": "Launch Mix",
                "tracks": [
                    {{
                        "path": {},
                        "title": "Sunrise",
                        "artist": "The Wrens",
                        "album": "Morning Songs",
                        "duration_ms": 300
                    }}
                ]
            }}"#,
            json_path(&sunrise_path)
        );
        fs::write(&wrenn_path, wrenn_json).unwrap();

        let paths = DataPaths::from_data_dir(&data_dir);
        let fake = FakePlayer::default();
        let mut state = State::for_backend(BackendConfig {
            paths: paths.clone(),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        })
        .with_launch_paths(vec![cafe_path.clone(), sunrise_path.clone(), wrenn_path]);
        state.set_player(Box::new(fake.clone()));

        let mut rt = headless_rt(state);
        // Opening audio files outside configured folders adds their parent folder, scans it,
        // queues and plays them in argument order, and imports the `.wrenn` playlist too.
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading
                && s.scan_progress.is_none()
                && s.tracks.len() == 2
                && s.playing
                && s.playlists.len() == 1
        });

        let cur = rt
            .state
            .current_track
            .and_then(|id| rt.state.track(id))
            .unwrap();
        assert_eq!(cur.path, cafe_path);
        assert_eq!(rt.state.queue.len(), 2);
        let second_id = rt.state.queue.items()[1];
        assert_eq!(rt.state.track(second_id).unwrap().path, sunrise_path);
        assert_eq!(rt.state.playlists[0].name, "Launch Mix");
        let cmds = fake.take_commands();
        assert!(cmds.iter().any(|cmd| matches!(
            cmd,
            PlayerCommand::Load { path, start_paused: false, .. } if *path == cafe_path
        )));

        rt.state.flush_on_quit();

        // Second launch when files are already indexed plays immediately on LibraryLoaded without
        // waiting for a rescan.
        let fake2 = FakePlayer::default();
        let mut state2 = State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        })
        .with_launch_paths(vec![sunrise_path.clone()]);
        state2.set_player(Box::new(fake2.clone()));

        let mut rt2 = headless_rt(state2);
        wait_until(&mut rt2, Duration::from_secs(5), |s| {
            !s.loading && s.playing
        });
        let cur2 = rt2
            .state
            .current_track
            .and_then(|id| rt2.state.track(id))
            .unwrap();
        assert_eq!(cur2.path, sunrise_path);
        assert!(fake2.take_commands().iter().any(|cmd| matches!(
            cmd,
            PlayerCommand::Load { path, start_paused: false, .. } if *path == sunrise_path
        )));

        rt2.state.flush_on_quit();
    }

    #[cfg(unix)]
    #[test]
    fn install_desktop_prefix_ignores_xdg_data_home() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let xdg_data = tmp.path().join("real-xdg-data");
        fs::create_dir_all(&xdg_data).unwrap();
        let dummy_bin = tmp.path().join("dummy-wrenn");
        fs::write(&dummy_bin, "#!/bin/sh\nexit 0\n").unwrap();

        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/install-desktop");

        let install = std::process::Command::new(&script)
            .args([
                "--prefix",
                prefix.to_str().unwrap(),
                "--bin",
                dummy_bin.to_str().unwrap(),
            ])
            .env("XDG_DATA_HOME", &xdg_data)
            .output()
            .unwrap();
        assert!(
            install.status.success(),
            "install-desktop failed: {}",
            String::from_utf8_lossy(&install.stderr)
        );

        assert!(prefix.join("bin/wrenn").is_file());
        assert!(
            prefix
                .join("share/applications/dev.wrenn.Wrenn.desktop")
                .is_file()
        );
        assert!(
            prefix
                .join("share/icons/hicolor/256x256/apps/dev.wrenn.Wrenn.png")
                .is_file()
        );
        assert!(
            fs::read_dir(&xdg_data).unwrap().next().is_none(),
            "--prefix must never write into XDG_DATA_HOME"
        );

        // Place a sentinel file in XDG_DATA_HOME to verify --uninstall --prefix does not touch it.
        let sentinel_dir = xdg_data.join("applications");
        fs::create_dir_all(&sentinel_dir).unwrap();
        let sentinel = sentinel_dir.join("dev.wrenn.Wrenn.desktop");
        fs::write(&sentinel, "keep-me").unwrap();

        let uninstall = std::process::Command::new(&script)
            .args(["--uninstall", "--prefix", prefix.to_str().unwrap()])
            .env("XDG_DATA_HOME", &xdg_data)
            .output()
            .unwrap();
        assert!(
            uninstall.status.success(),
            "install-desktop --uninstall failed: {}",
            String::from_utf8_lossy(&uninstall.stderr)
        );

        assert!(!prefix.join("bin/wrenn").exists());
        assert!(
            !prefix
                .join("share/applications/dev.wrenn.Wrenn.desktop")
                .exists()
        );
        assert!(
            sentinel.is_file(),
            "--uninstall --prefix must not delete files from XDG_DATA_HOME"
        );
    }

    #[test]
    fn playlist_detail_saturates_huge_durations_without_panicking() {
        use std::collections::HashMap;
        use wrenn_core::{Playlist, PlaylistEntry};

        let pid = PlaylistId(1);
        let playlists = vec![Playlist {
            id: pid,
            name: "Crafted Huge".to_owned(),
            created_at: 0,
            updated_at: 0,
            track_count: 3,
        }];
        let mut entries = HashMap::new();
        entries.insert(
            pid,
            (0..3)
                .map(|pos| PlaylistEntry {
                    position: pos,
                    track_id: None,
                    path: PathBuf::from(format!("/gone/{pos}.flac")),
                    title: format!("Huge {pos}"),
                    tag_title: format!("Huge {pos}"),
                    artist: "Artist".to_owned(),
                    album: "Album".to_owned(),
                    duration_ms: i64::MAX as u64,
                })
                .collect(),
        );
        let mut s = State::with_library(Vec::new(), Vec::new(), Vec::new(), playlists, entries);
        s.set_view(View::Playlist(pid));
        let mut rt = headless_rt(s);
        rt.frame(0.05);
        assert!(rt.find("playlist-header").is_some());
    }

    #[test]
    fn empty_library_with_playlists_shows_normal_shell_and_playlists_tab() {
        let mut s = State::empty();
        scene_empty_with_playlists(&mut s);
        let mut rt = headless_rt(s);

        // Songs tab shows the inline empty prompt while the folder tabs (including Playlists)
        // stay visible.
        assert!(rt.find("tracks-empty-library").is_some());
        assert!(rt.find("add-folder").is_some());
        assert!(rt.find("tab-playlists").is_some());

        // Clicking Playlists opens the Playlists tab showing the imported playlist.
        rt.click("tab-playlists");
        rt.frame(0.05);
        assert_eq!(rt.state.view, View::Playlists);
        assert!(rt.find("pl-open-1").is_some());
    }

    #[test]
    fn cli_dispatch_keeps_gui_and_rune_tooling_args_on_gui_path() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();

        // GUI paths, URLs, version, and Rune headless tooling flags stay on the GUI path.
        for gui_args in [
            &[][..],
            &["song.flac"],
            &["./search"],
            &["some/folder"],
            &["list.wrenn"],
            &["file:///home/user/song.flac"],
            &["--version"],
            &["-V"],
            &["--data-dir", "/tmp/wrenn-test"],
            &["--data-dir=/tmp/wrenn-test"],
            &["--data-dir", "/tmp/wrenn-test", "song.flac"],
            &["--snap", "tmp/x.png", "--scene", "search", "--settle"],
            &[
                "--scene",
                "playlists",
                "--size",
                "900x600",
                "--snap",
                "tmp/p.png",
            ],
            &["--tree", "tmp/tree.json", "--scene", "artists"],
            &["--scene", "search"],
            &["--size", "900x600"],
            &["--script", "crates/wrenn/scripts/search-and-play.json"],
            &["--list-scenes"],
            &["--", "search"],
        ] {
            assert!(
                !wrenn_cli::should_dispatch_cli(&args(gui_args)),
                "expected GUI path for {gui_args:?}"
            );
        }

        // CLI commands (including `--json` and mistyped plain words) dispatch directly to `wrenn-cli`.
        for cli_args in [
            &["help"][..],
            &["--help"],
            &["-h"],
            &["--json"],
            &["--json", "bogus"],
            &["serach", "foo"],
            &["search", "harbor"],
            &["--data-dir", "/tmp/wrenn-test", "--json", "tracks"],
            &["albums"],
            &["artists"],
            &["playlists"],
            &["playlist", "show", "1"],
            &["folders"],
            &["folder", "add", "/tmp/music"],
            &["scan"],
        ] {
            assert!(
                wrenn_cli::should_dispatch_cli(&args(cli_args)),
                "expected CLI path for {cli_args:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_args_reach_dispatch_without_panicking() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let bad_file = OsString::from_vec(vec![
            b's', b'o', b'n', b'g', 0xff, b'.', b'f', b'l', b'a', b'c',
        ]);
        let gui_args = collect_lossy_args([bad_file]);
        assert!(!wrenn_cli::should_dispatch_cli(&gui_args));

        let bad_word = OsString::from_vec(vec![0xff, 0xfe]);
        let cli_args = collect_lossy_args([bad_word]);
        assert!(wrenn_cli::should_dispatch_cli(&cli_args));
    }

    fn drive_cli(rt: &mut Runtime<State>, data_dir: &Path, args: &[&str]) -> (i32, String, String) {
        let mut full: Vec<String> = Vec::with_capacity(args.len() + 2);
        full.push("--data-dir".to_owned());
        full.push(data_dir.to_string_lossy().into_owned());
        full.extend(args.iter().map(|s| (*s).to_owned()));

        let handle = std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let cancel = AtomicBool::new(false);
            let code = wrenn_cli::run_with_io(&full, &mut out, &mut err, &cancel);
            (
                code,
                String::from_utf8(out).unwrap(),
                String::from_utf8(err).unwrap(),
            )
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut t = 0.05;
        while !handle.is_finished() && Instant::now() < deadline {
            rt.frame(t);
            t += 0.01;
            std::thread::sleep(Duration::from_millis(2));
        }
        rt.frame(t);
        handle.join().expect("CLI client thread panicked")
    }

    #[test]
    fn control_socket_end_to_end_drives_playback_queue_and_rejects_bad_requests() {
        use std::io::{BufRead, BufReader, Write};
        use wrenn_cli::control::UnixStream;

        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");
        let bound = control::BoundControlSocket::bind_path(&sock_path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only the user may connect");
        }

        let mut state = State::demo().with_control_socket(bound);
        let t1 = state.tracks[0].id.0;
        let t2 = state.tracks[1].id.0;
        let t3 = state.tracks[2].id.0;
        let album_id = state.albums[0].id.0;
        let playlist_name = state.playlists[0].name.clone();
        state.volume = 75;

        let mut rt = headless_rt(state);

        // Initial stopped status
        let (code, out, err) = drive_cli(&mut rt, tmp.path(), &["status", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let st: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(st["state"], "stopped");
        assert!(st["track"].is_null());
        assert!(st["queue_position"].is_null());
        assert_eq!(st["volume"], 75);
        assert_eq!(st["queue_length"], 0);
        assert!(st["scanning"].is_null());

        // Play specific track IDs
        let t1s = t1.to_string();
        let t2s = t2.to_string();
        let t3s = t3.to_string();
        let (code, out, err) = drive_cli(&mut rt, tmp.path(), &["play", &t1s, &t2s, "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let st: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(st["state"], "playing");
        assert_eq!(st["track"]["id"], t1);
        assert_eq!(st["queue_position"], 1);
        assert_eq!(st["queue_length"], 2);

        // Unknown track ID fails with exit 1 without clobbering the queue
        let (code, _, err) = drive_cli(&mut rt, tmp.path(), &["play", "999999", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_ERROR);
        assert!(err.contains("track not found"));
        assert_eq!(rt.state.queue.len(), 2);

        // Pause, toggle, next, seek absolute & relative, prev
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["pause", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["state"],
            "paused"
        );

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["toggle", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["state"],
            "playing"
        );

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["next", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        let st: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(st["track"]["id"], t2);
        assert_eq!(st["queue_position"], 2);

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["seek", "1:30", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["position_ms"],
            90_000
        );

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["seek", "-10", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["position_ms"],
            80_000
        );

        // Volume absolute and relative
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["volume", "40", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["volume"],
            40
        );
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["volume", "-15", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["volume"],
            25
        );
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["volume"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(out.trim(), "25%");

        // Shuffle & Repeat
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["shuffle", "on", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["shuffle"],
            true
        );
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["shuffle", "off", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["shuffle"],
            false
        );

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["repeat", "all", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["repeat"],
            "all"
        );

        // Queue add, next, list, remove, clear
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["queue", "add", &t3s, "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["queue_length"],
            3
        );
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["queue", "next", &t1s, "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["queue_length"],
            4
        );
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["queue", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        let q: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(q["current_position"], 2);
        assert_eq!(q["length"], 4);
        assert_eq!(q["entries"][1]["current"], true);
        assert_eq!(q["entries"][1]["position"], 2);
        assert_eq!(q["entries"][2]["track"]["id"], t1);

        let (code, _, _) = drive_cli(&mut rt, tmp.path(), &["queue", "remove", "3", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(rt.state.queue.len(), 3);

        // Play by album and by playlist
        let (code, out, err) = drive_cli(
            &mut rt,
            tmp.path(),
            &["play", "--album", &album_id.to_string(), "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["state"],
            "playing"
        );

        let (code, out, err) = drive_cli(
            &mut rt,
            tmp.path(),
            &["play", "--playlist", &playlist_name, "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["state"],
            "playing"
        );

        // Queue clear stops playback
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["queue", "clear", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["queue_length"],
            0
        );
        assert!(rt.state.current_track.is_none());

        // Malformed / wrong-version / out-of-range numeric / oversized raw requests never crash
        for bad in [
            "not json\n".to_owned(),
            "{\"v\":99,\"cmd\":\"status\"}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"bogus\"}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"volume\",\"delta\":32767}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"volume\",\"delta\":-32768}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"seek\",\"delta_ms\":-9223372036854775808}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"seek\",\"position_ms\":18446744073709551615}\n".to_owned(),
            "{\"v\":1,\"cmd\":\"play\",\"track_ids\":[0]}\n".to_owned(),
            format!(
                "{{\"v\":1,\"cmd\":\"open\",\"paths\":[\"{}\"]}}\n",
                "x".repeat(wrenn_cli::control::MAX_REQUEST_BYTES + 32)
            ),
        ] {
            let mut stream = UnixStream::connect(&sock_path).unwrap();
            stream.write_all(bad.as_bytes()).unwrap();
            stream.flush().unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
            let v: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(v["ok"], false, "expected error reply for bad input");
        }

        // Server still answers valid requests after bad ones, and binding again reports AlreadyRunning
        assert!(matches!(
            control::BoundControlSocket::bind_path(&sock_path),
            Err(control::BindError::AlreadyRunning)
        ));
        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["show", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["shown"],
            true
        );

        let (code, out, _) = drive_cli(&mut rt, tmp.path(), &["quit", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["quitting"],
            true
        );

        // `flush_on_quit` shuts down the listener and removes the socket file.
        rt.state.flush_on_quit();
        assert!(!sock_path.exists());
    }

    #[test]
    fn stale_control_socket_is_removed_and_rebound() {
        use wrenn_cli::control::UnixListener;

        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");
        // Bind and drop without removing the file -> leaves a stale socket on disk.
        let listener = UnixListener::bind(&sock_path).unwrap();
        drop(listener);
        assert!(sock_path.exists());

        let bound = control::BoundControlSocket::bind_path(&sock_path)
            .expect("stale socket should be removed and rebound");
        drop(bound);
        let _ = fs::remove_file(&sock_path);
    }

    #[test]
    fn forwarded_folder_scan_and_library_changed_sync_live_backend_state() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let music_dir = tmp.path().join("music");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wrenn-core/tests/fixtures");
        fn copy_dir(src: &Path, dst: &Path) {
            fs::create_dir_all(dst).unwrap();
            for entry in fs::read_dir(src).unwrap() {
                let entry = entry.unwrap();
                let s = entry.path();
                let d = dst.join(entry.file_name());
                if s.is_dir() {
                    copy_dir(&s, &d);
                } else {
                    fs::copy(&s, &d).unwrap();
                }
            }
        }
        copy_dir(&fixtures, &music_dir);

        let sock_path = data_dir.join("control.sock");
        let bound = control::BoundControlSocket::bind_path(&sock_path).unwrap();
        let state = State::for_backend(BackendConfig {
            paths: DataPaths::from_data_dir(&data_dir),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        })
        .with_control_socket(bound);

        let mut rt = headless_rt(state);
        let wait_until = |rt: &mut Runtime<State>, pred: &dyn Fn(&State) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut t = 0.05;
            while !pred(&rt.state) && Instant::now() < deadline {
                rt.frame(t);
                t += 0.01;
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(pred(&rt.state), "timed out waiting for backend state");
        };

        wait_until(&mut rt, &|s| !s.loading);

        // `folder add` forwards to the running app's library worker.
        let (code, out, err) = drive_cli(
            &mut rt,
            &data_dir,
            &["folder", "add", music_dir.to_str().unwrap(), "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let add_res: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(add_res["forwarded"], true);
        assert_eq!(add_res["already_configured"], false);

        wait_until(&mut rt, &|s| {
            s.tracks.len() == 6 && s.scan_progress.is_none()
        });

        // `scan` forwards to the running app.
        let (code, out, err) = drive_cli(&mut rt, &data_dir, &["scan", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let scan_res: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(scan_res["forwarded"], true);
        assert_eq!(scan_res["started"], true);
        wait_until(&mut rt, &|s| s.scan_progress.is_none());

        // Direct SQLite playlist writes notify the running app via `library-changed`, so the
        // app immediately sees the new playlist and its tracks.
        let track_id = rt.state.tracks[0].id.0;
        let (code, _, err) = drive_cli(
            &mut rt,
            &data_dir,
            &["playlist", "create", "CLI Mix", "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        assert!(rt.state.playlists.iter().any(|p| p.name == "CLI Mix"));

        let (code, _, err) = drive_cli(
            &mut rt,
            &data_dir,
            &[
                "playlist",
                "add",
                "CLI Mix",
                &track_id.to_string(),
                "--json",
            ],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");

        // Playing that newly created playlist through the control socket proves State reloaded it.
        let (code, out, err) = drive_cli(
            &mut rt,
            &data_dir,
            &["play", "--playlist", "CLI Mix", "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let st: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(st["state"], "playing");
        assert_eq!(st["track"]["id"], track_id);

        // `open` with a path to an indexed track queues and plays it.
        let second_track = rt.state.tracks[1].clone();
        let (code, out, err) = drive_cli(
            &mut rt,
            &data_dir,
            &["open", second_track.path.to_str().unwrap(), "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let open_res: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(open_res["audio"], 1);
        assert_eq!(rt.state.current_track, Some(second_track.id));

        // `folder remove` forwards to the running app and removes the folder's tracks.
        let (code, out, err) = drive_cli(
            &mut rt,
            &data_dir,
            &["folder", "remove", music_dir.to_str().unwrap(), "--json"],
        );
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        let rm_res: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(rm_res["forwarded"], true);
        wait_until(&mut rt, &|s| {
            s.music_folders.is_empty() && s.tracks.is_empty()
        });

        rt.state.flush_on_quit();
        assert!(!sock_path.exists());
    }

    #[test]
    fn has_tooling_flags_detects_scene_and_headless_flags() {
        let s = |xs: &[&str]| xs.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert!(has_tooling_flags(&s(&["--scene", "library"])));
        assert!(has_tooling_flags(&s(&["--scene=library"])));
        assert!(has_tooling_flags(&s(&["--snap", "tmp/x.png"])));
        assert!(has_tooling_flags(&s(&["--tree", "tmp/tree.json"])));
        assert!(has_tooling_flags(&s(&["--script", "x.json"])));
        assert!(has_tooling_flags(&s(&["--list-scenes"])));
        assert!(has_tooling_flags(&s(&["--window-script", "w.json"])));
        assert!(has_tooling_flags(&s(&["--playground"])));
        assert!(has_tooling_flags(&s(&["--playground=story"])));
        assert!(has_tooling_flags(&s(&["--plan", "plan.json"])));
        assert!(has_tooling_flags(&s(&["--hot-control", "ctrl.json"])));
        assert!(has_tooling_flags(&s(&["--hot"])));
        assert!(has_tooling_flags(&s(&["--inspect-socket", "/tmp/i.sock"])));
        assert!(!has_tooling_flags(&s(&[])));
        assert!(!has_tooling_flags(&s(&[
            "--data-dir",
            "/tmp/d",
            "song.flac"
        ])));
        assert!(!has_tooling_flags(&s(&["--", "--scene", "library"])));

        assert!(is_hot_reload_with(true, None));
        assert!(is_hot_reload_with(false, Some(std::ffi::OsStr::new("1"))));
        assert!(!is_hot_reload_with(false, Some(std::ffi::OsStr::new("0"))));
        assert!(!is_hot_reload_with(false, None));
    }

    #[test]
    fn single_instance_forwards_launch_paths_and_show_to_running_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");
        let bound = control::BoundControlSocket::bind_path(&sock_path).unwrap();

        let state = State::demo().with_control_socket(bound);
        let target_track = state.tracks[2].clone();
        let mut rt = headless_rt(state);

        let data_dir = tmp.path().to_path_buf();
        let launch_path = target_track.path.clone();
        let handle = std::thread::spawn(move || {
            acquire_or_forward_single_instance(Some(&data_dir), &[launch_path])
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut t = 0.05;
        while !handle.is_finished() && Instant::now() < deadline {
            rt.frame(t);
            t += 0.01;
            std::thread::sleep(Duration::from_millis(2));
        }
        rt.frame(t);

        let outcome = handle.join().unwrap();
        assert!(matches!(outcome, SingleInstanceOutcome::Forwarded));
        assert_eq!(rt.state.current_track, Some(target_track.id));
        assert!(rt.state.playing);

        rt.state.flush_on_quit();
        assert!(!sock_path.exists());
    }

    #[test]
    fn parallel_bind_after_stale_socket_allows_only_one_winner() {
        use std::sync::Barrier;
        use wrenn_cli::control::{UnixListener, UnixStream};

        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");

        for _ in 0..5 {
            // Plant a stale socket on disk (simulating a previous SIGTERM/SIGKILL).
            let stale = UnixListener::bind(&sock_path).unwrap();
            drop(stale);
            assert!(sock_path.exists());

            let threads = 8usize;
            let barrier = Arc::new(Barrier::new(threads));
            let mut handles = Vec::with_capacity(threads);
            for _ in 0..threads {
                let b = Arc::clone(&barrier);
                let p = sock_path.clone();
                handles.push(std::thread::spawn(move || {
                    b.wait();
                    control::BoundControlSocket::bind_path(&p)
                }));
            }

            let mut winners = Vec::new();
            let mut already_running = 0usize;
            for h in handles {
                match h.join().unwrap() {
                    Ok(bound) => winners.push(bound),
                    Err(control::BindError::AlreadyRunning) => already_running += 1,
                    Err(other) => panic!("unexpected bind error during race: {other}"),
                }
            }

            assert_eq!(winners.len(), 1, "exactly one launcher must win the lock");
            assert_eq!(already_running, threads - 1);
            // The winning socket must still be live and untouched by losing threads.
            assert!(UnixStream::connect(&sock_path).is_ok());

            // Clean up for the next round.
            drop(winners);
            let _ = fs::remove_file(&sock_path);
        }
    }

    #[test]
    fn slow_idle_and_trickling_clients_do_not_block_status_or_quit() {
        use std::io::{BufRead, BufReader, Write};
        use wrenn_cli::control::UnixStream;

        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");
        let bound = control::BoundControlSocket::bind_path(&sock_path).unwrap();
        let mut rt = headless_rt(State::demo().with_control_socket(bound));

        // 1. Open an idle client that never sends anything.
        let idle = UnixStream::connect(&sock_path).unwrap();

        // 2. Open a trickling client sending 1 byte every 300 ms without a newline. It stops just
        // before the deadline: Windows drops a reply when the client sends more after it.
        let trickle_sock = sock_path.clone();
        let trickle_thread = std::thread::spawn(move || {
            let mut s = UnixStream::connect(&trickle_sock).unwrap();
            let _ = s.set_read_timeout(Some(Duration::from_secs(4)));
            let started = Instant::now();
            for _ in 0..6 {
                if s.write_all(b"{").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            let mut line = String::new();
            let _ = BufReader::new(s).read_line(&mut line);
            (line, started.elapsed())
        });

        // 3. Normal `status` request completes immediately despite both slow clients.
        let started = Instant::now();
        let (code, out, err) = drive_cli(&mut rt, tmp.path(), &["status", "--json"]);
        assert_eq!(code, wrenn_cli::EXIT_OK, "err={err}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "status took too long: {:?}",
            started.elapsed()
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["state"],
            "stopped"
        );

        // 4. The trickling client hits the 2 s absolute deadline with the timeout error message.
        let (trickle_reply, waited) = trickle_thread.join().unwrap();
        assert!(
            waited < Duration::from_millis(3200),
            "each byte must not restart the 2 s: {waited:?}"
        );
        let trickle_json: serde_json::Value = serde_json::from_str(&trickle_reply)
            .unwrap_or_else(|e| panic!("expected JSON timeout reply, got {trickle_reply:?}: {e}"));
        assert_eq!(trickle_json["ok"], false);
        assert_eq!(trickle_json["error"], "timed out waiting for request");

        // 5. Open a fresh idle client right before quitting; `flush_on_quit` must not stall on it.
        let _idle_at_quit = UnixStream::connect(&sock_path).unwrap();
        let quit_started = Instant::now();
        rt.state.flush_on_quit();
        assert!(
            quit_started.elapsed() < Duration::from_millis(500),
            "flush_on_quit stalled on idle client: {:?}",
            quit_started.elapsed()
        );
        assert!(!sock_path.exists());
        drop(idle);
    }

    #[test]
    fn library_changed_during_scan_replies_immediately_and_queues_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let sock_path = data_dir.join("control.sock");
        let bound = control::BoundControlSocket::bind_path(&sock_path).unwrap();

        let state = State::for_backend(BackendConfig {
            paths: DataPaths::from_data_dir(&data_dir),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        })
        .with_control_socket(bound);

        let mut rt = headless_rt(state);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut t = 0.05;
        while rt.state.loading && Instant::now() < deadline {
            rt.frame(t);
            t += 0.01;
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!rt.state.loading);

        // Simulate an active scan in progress and write a playlist directly to SQLite.
        {
            let mut lib = Library::open(&DataPaths::from_data_dir(&data_dir).db_path).unwrap();
            lib.create_playlist("During Scan").unwrap();
        }
        rt.state.scan_progress = Some(ScanStatus {
            scanned: 10,
            total: 100,
        });

        let sock_clone = sock_path.clone();
        let handle = std::thread::spawn(move || {
            wrenn_cli::control::send_command_to_path(
                &sock_clone,
                &wrenn_cli::control::ControlCommand::LibraryChanged,
            )
        });
        let started = Instant::now();
        while !handle.is_finished() && Instant::now() < started + Duration::from_secs(2) {
            rt.frame(t);
            t += 0.01;
            std::thread::sleep(Duration::from_millis(2));
        }
        let val = handle.join().unwrap().unwrap();
        assert_eq!(val["reloaded"], false);
        assert!(started.elapsed() < Duration::from_secs(1));

        // The reload was still queued on `wrenn-library` and updates `State` promptly.
        let reload_deadline = Instant::now() + Duration::from_secs(2);
        while !rt.state.playlists.iter().any(|p| p.name == "During Scan")
            && Instant::now() < reload_deadline
        {
            rt.frame(t);
            t += 0.01;
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.state.playlists.iter().any(|p| p.name == "During Scan"));

        rt.state.flush_on_quit();
    }

    #[test]
    fn hung_primary_returns_forward_failed_and_long_socket_path_errors_clearly() {
        use wrenn_cli::control::UnixListener;

        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("control.sock");
        let lock_path = tmp.path().join("control.lock");

        // Hold `control.lock` and listen on `control.sock`, immediately dropping accepted streams
        // without replying (simulating a broken/unresponsive primary instance).
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap();
        lock.try_lock().unwrap();
        let listener = UnixListener::bind(&sock_path).unwrap();
        let acceptor = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                drop(stream);
            }
        });

        let outcome = acquire_or_forward_single_instance(Some(tmp.path()), &[]);
        assert!(matches!(outcome, SingleInstanceOutcome::ForwardFailed));
        acceptor.join().unwrap();
        drop(lock);

        // Oversized Unix socket path produces a clear byte-limit error.
        let long_path = Path::new("/tmp").join("a".repeat(120)).join("control.sock");
        let err = match control::BoundControlSocket::bind_path(&long_path) {
            Err(control::BindError::Io(e)) => e,
            Err(control::BindError::AlreadyRunning) => panic!("unexpected AlreadyRunning"),
            Ok(_) => panic!("expected oversized socket path to fail"),
        };
        assert!(err.to_string().contains("byte limit"), "err={err}");
    }

    // ---- Covers ------------------------------------------------------------------------------

    fn wide_image() -> PathBuf {
        fixtures_dir().join("folder-cover/cover.jpg")
    }

    fn square_image() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/png/wrenn-256.png")
    }

    /// Starts the real library worker on a scratch folder holding copies of `songs`.
    fn cover_rt(
        tmp: &Path,
        songs: &[PathBuf],
        audio: AudioBackendMode,
        socket: bool,
    ) -> (Runtime<State>, PathBuf) {
        let music = tmp.join("music");
        let data = tmp.join("data");
        fs::create_dir_all(&music).unwrap();
        fs::create_dir_all(&data).unwrap();
        for song in songs {
            fs::copy(song, music.join(song.file_name().unwrap())).unwrap();
        }
        let paths = DataPaths::from_data_dir(&data);
        let mut lib = Library::open(&paths.db_path).unwrap();
        lib.add_folder(&music).unwrap();
        scan(
            std::slice::from_ref(&music),
            &mut lib,
            &paths.covers_dir,
            |_| {},
        )
        .unwrap();
        drop(lib);
        let state = State::for_backend(BackendConfig {
            paths,
            audio,
            media_controls: false,
        });
        let state = if socket {
            let path = data.join("control.sock");
            state.with_control_socket(control::BoundControlSocket::bind_path(&path).unwrap())
        } else {
            state
        };
        let mut rt = headless_rt(state);
        let count = songs.len();
        wait_until(&mut rt, Duration::from_secs(5), move |s| {
            !s.loading && s.tracks.len() == count && s.scan_progress.is_none()
        });
        (rt, data)
    }

    fn cover_song(name: &str) -> PathBuf {
        fixtures_dir().join("../cover-fixtures").join(name)
    }

    fn toast(s: &State) -> &str {
        s.toast.as_ref().map_or("", |t| t.message.as_str())
    }

    #[test]
    fn set_cover_from_the_song_menu_crops_and_saves_while_playing() {
        let tmp = tempfile::tempdir().unwrap();
        let tone =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../wrenn-audio/tests/fixtures/tone-3s.ogg");
        let (mut rt, _) = cover_rt(tmp.path(), &[tone], AudioBackendMode::Null, false);
        let id = rt.state.tracks[0].id;
        rt.state.replace_queue(vec![id], 0);
        wait_until(&mut rt, Duration::from_secs(5), |s| s.position_ms > 0);

        let row = rt.state.track_keys[0].clone();
        let (x, y) = rt.find(&row).unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(10.0);
        rt.click("ctx-set-cover");
        rt.frame(10.1);
        assert_eq!(rt.file_dialog().unwrap().1.title, "Set cover");
        rt.resolve_file_dialog(Some(wide_image())).unwrap();
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        assert!(rt.state.menu.is_none());

        // Drag the picture to the right until its left edge shows.
        rt.settle_all();
        let (x, y) = rt.find("cover-new").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x + 20.0, y);
        rt.frame(10.3);
        match &rt.state.cover_dialog {
            Some(CoverDialog::Set(set)) => assert!(set.position > 0.0 && set.position < 0.5),
            _ => panic!("the dialog should stay open"),
        }
        rt.pointer_move(x + 300.0, y);
        rt.pointer_up(x + 300.0, y);
        rt.frame(10.4);

        let before = rt.state.position_ms;
        rt.click("cover-save");
        assert!(rt.state.cover_dialog.is_none(), "the dialog closes at once");
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            toast(s) == "Cover saved"
        });
        assert!(rt.state.tracks[0].cover.is_some());

        // Playback carries on from the same place, without reloading the song.
        assert!(rt.state.playing);
        assert!(rt.state.position_ms >= before);
        let after = rt.state.position_ms;
        wait_until(&mut rt, Duration::from_secs(5), move |s| {
            s.position_ms > after
        });
        wait_until(&mut rt, Duration::from_secs(6), |s| !s.playing);
        assert!(!rt.state.toast.as_ref().is_some_and(|t| t.is_error));
        rt.state.flush_on_quit();
    }

    #[test]
    fn show_whole_image_saves_the_original_and_escape_cancels() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut rt, _) = cover_rt(
            tmp.path(),
            &[cover_song("song.flac")],
            AudioBackendMode::Disabled,
            false,
        );
        let id = rt.state.tracks[0].id;
        let path = rt.state.tracks[0].path.clone();
        let original = fs::read(&path).unwrap();

        rt.state.load_cover_image(id, wide_image());
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.settle_all();
        rt.click("cover-fit-whole");
        rt.settle_all();
        assert!(matches!(&rt.state.cover_dialog, Some(CoverDialog::Set(set)) if set.whole));
        rt.key(key(Key::Escape));
        rt.frame(20.0);
        assert!(rt.state.cover_dialog.is_none());
        assert_eq!(fs::read(&path).unwrap(), original);

        rt.state.load_cover_image(id, wide_image());
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.settle_all();
        // Picking a segment takes the focus, and Enter must still save.
        rt.click("cover-fit-whole");
        rt.settle_all();
        rt.key(key(Key::Enter));
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            toast(s) == "Cover saved"
        });
        let image = fs::read(wide_image()).unwrap();
        let saved = fs::read(&path).unwrap();
        assert!(saved.windows(image.len()).any(|w| w == image));
        rt.state.flush_on_quit();
    }

    #[test]
    fn remove_cover_from_the_playing_cover_asks_first() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut rt, _) = cover_rt(
            tmp.path(),
            &[cover_song("song.mp3")],
            AudioBackendMode::Disabled,
            false,
        );
        let id = rt.state.tracks[0].id;
        rt.state.load_cover_image(id, square_image());
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.state.confirm_cover_dialog();
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            toast(s) == "Cover saved"
        });

        rt.state.replace_queue(vec![id], 0);
        rt.frame(30.0);
        rt.settle_all();
        let (x, y) = rt.find("np-cover").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(30.1);
        rt.settle_all();
        rt.click("np-remove-cover");
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        assert!(rt.state.cover_menu.is_none());
        assert!(rt.state.tracks[0].cover.is_some());
        // Enter on a focused Cancel cancels rather than confirming.
        rt.settle_all();
        rt.focus_by_role("button", "Cancel");
        rt.key(key(Key::Enter));
        rt.frame(0.05);
        assert!(rt.state.cover_dialog.is_none());
        assert!(rt.state.intents.is_empty() && rt.state.tracks[0].cover.is_some());
        rt.state.request_remove_cover(id);
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.settle_all();
        rt.click("cover-remove");
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            toast(s) == "Cover removed"
        });
        assert_eq!(rt.state.tracks[0].cover, None);
        rt.state.flush_on_quit();
    }

    #[test]
    fn folder_covers_and_bad_images_explain_themselves() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut rt, _) = cover_rt(
            tmp.path(),
            &[cover_song("song.mp3")],
            AudioBackendMode::Disabled,
            false,
        );
        let id = rt.state.tracks[0].id;
        rt.state.request_remove_cover(id);
        wait_until(&mut rt, Duration::from_secs(5), |s| s.toast.is_some());
        assert!(toast(&rt.state).contains("song's folder"));
        assert!(rt.state.cover_dialog.is_none());

        let broken = tmp.path().join("broken.png");
        fs::write(&broken, b"\x89PNG\r\n\x1a\nnope").unwrap();
        rt.state.toast = None;
        rt.state.load_cover_image(id, broken);
        wait_until(&mut rt, Duration::from_secs(5), |s| s.toast.is_some());
        assert!(rt.state.toast.as_ref().unwrap().is_error);
        assert!(toast(&rt.state).contains("the image is damaged"));
        assert!(rt.state.cover_dialog.is_none());

        // The song became read-only: the reason is shown and the song keeps its bytes.
        let path = rt.state.tracks[0].path.clone();
        let original = fs::read(&path).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        rt.state.toast = None;
        rt.state.load_cover_image(id, square_image());
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.state.confirm_cover_dialog();
        wait_until(&mut rt, Duration::from_secs(5), |s| s.toast.is_some());
        assert_eq!(
            toast(&rt.state),
            "Couldn't save cover: the file is read-only"
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        rt.state.flush_on_quit();
    }

    #[test]
    fn quitting_right_after_save_still_saves() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut rt, _) = cover_rt(
            tmp.path(),
            &[cover_song("song.m4a")],
            AudioBackendMode::Disabled,
            false,
        );
        let id = rt.state.tracks[0].id;
        let path = rt.state.tracks[0].path.clone();
        rt.state.load_cover_image(id, square_image());
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.cover_dialog.is_some()
        });
        rt.state.confirm_cover_dialog();
        rt.state.flush_on_quit();
        let image = fs::read(square_image()).unwrap();
        let saved = fs::read(&path).unwrap();
        assert!(saved.windows(image.len()).any(|w| w == image));
    }

    #[test]
    fn dropped_images_open_the_dialog_only_on_songs_and_the_playing_cover() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let playing = s.current_track.unwrap();
        let row_id = s.tracks[6].id;
        let row_key = s.track_keys[6].clone();
        let mut rt = headless_rt(s);
        let track = |rt: &Runtime<State>| rt.state.cover_dialog.as_ref().map(CoverDialog::track_id);

        // The first frame after a drop finds the target, the next ones deliver it and open the dialog.
        let drop_at = |rt: &mut Runtime<State>, paths, at| {
            rt.drop_files(paths, at);
            for _ in 0..3 {
                rt.frame(0.02);
            }
        };

        // Over a row and the cover, the target lights up; leaving clears it.
        let row = rt.find(&row_key).unwrap();
        let cover = rt.find("np-cover").unwrap();
        rt.drag_files(vec![wide_image()], Some(row));
        rt.frame(0.1);
        assert_eq!(rt.state.drop_target, Some(DropTarget::Track(row_id)));
        rt.drag_files(vec![wide_image()], Some(cover));
        rt.frame(0.2);
        assert_eq!(rt.state.drop_target, Some(DropTarget::NowPlaying));
        assert!(rt.find("np-cover-drop").is_some());
        rt.drag_files_leave();
        rt.frame(0.3);
        assert_eq!(rt.state.drop_target, None);

        drop_at(&mut rt, vec![wide_image()], Some(row));
        assert_eq!(track(&rt), Some(row_id));
        rt.key(key(Key::Escape));
        rt.frame(0.5);
        rt.settle_all();
        drop_at(&mut rt, vec![wide_image()], Some(cover));
        assert_eq!(track(&rt), Some(playing));
        assert_eq!(rt.state.drop_target, None);
        rt.key(key(Key::Escape));
        rt.frame(0.7);
        rt.settle_all();

        // Elsewhere, it only explains where to drop it, and adds no music folder.
        for at in [None, Some((600.0, 20.0))] {
            rt.state.toast = None;
            drop_at(&mut rt, vec![wide_image()], at);
            assert!(toast(&rt.state).starts_with("To set a cover"));
            assert!(rt.state.cover_dialog.is_none());
            assert!(rt.state.music_folders.is_empty());
        }

        // Songs dropped together with their cover image are a library drop, even on a row.
        let song = fixtures_dir().join("tagged/01-sunrise.flac");
        drop_at(&mut rt, vec![song.clone(), wide_image()], Some(row));
        assert!(rt.state.cover_dialog.is_none());
        assert_eq!(rt.state.music_folders, [song.parent().unwrap()]);
    }

    #[test]
    fn cover_menu_opens_in_every_layout_only_while_a_song_is_loaded() {
        for (w, h, expanded) in [
            (1280.0, 800.0, true),
            (1280.0, 800.0, false),
            (900.0, 600.0, true),
            (900.0, 600.0, false),
            (420.0, 620.0, false),
        ] {
            let mut s = State::demo();
            setup_showcase_playback(&mut s);
            s.settings.player_open = settings::PlayerOpen {
                wide: expanded,
                narrow: expanded,
            };
            let env = Env {
                system_dark: true,
                scale: 1.0,
            };
            let mut rt = App::new(app_spec())
                .with_state(s)
                .headless_runtime((w, h), env);
            rt.frame(0.1);
            rt.settle_all();
            let (x, y) = rt.find("np-cover").unwrap();
            rt.secondary_down(x, y);
            rt.secondary_up(x, y);
            rt.frame(0.2);
            assert!(rt.state.cover_menu.is_some(), "{w}x{h} expanded={expanded}");
            assert!(rt.find("np-set-cover").is_some());
        }
        let rt = headless_rt(State::demo());
        assert!(rt.find("np-cover").is_none());
    }

    #[test]
    fn cli_cover_commands_show_up_in_the_open_window() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut rt, data) = cover_rt(
            tmp.path(),
            &[cover_song("song.opus")],
            AudioBackendMode::Disabled,
            true,
        );
        let id = rt.state.tracks[0].id.0.to_string();
        let image = square_image();
        let args = ["cover", "set", &id, image.to_str().unwrap()];
        let (code, _, err) = drive_cli(&mut rt, &data, &args);
        assert_eq!(code, wrenn_cli::EXIT_OK, "{err}");
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.tracks[0].cover.is_some()
        });
        let (code, _, err) = drive_cli(&mut rt, &data, &["cover", "remove", &id]);
        assert_eq!(code, wrenn_cli::EXIT_OK, "{err}");
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.tracks[0].cover.is_none()
        });
        rt.state.flush_on_quit();
    }

    // ---- Previous covers and Settings ----------------------------------------------------------

    const SOON: Duration = Duration::from_secs(5);

    /// Saves `image` as the cover of the first song and waits for the toast.
    fn save_cover(rt: &mut Runtime<State>, image: PathBuf) {
        let id = rt.state.tracks[0].id;
        rt.state.toast = None;
        rt.state.load_cover_image(id, image);
        wait_until(rt, SOON, |s| s.cover_dialog.is_some());
        rt.state.confirm_cover_dialog();
        wait_until(rt, SOON, |s| toast(s) == "Cover saved");
    }

    /// Opens the app again on the data of an earlier run.
    fn reopen(data: &Path) -> Runtime<State> {
        let mut rt = headless_rt(State::for_backend(BackendConfig {
            paths: DataPaths::from_data_dir(data),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        }));
        wait_until(&mut rt, SOON, |s| !s.loading && s.scan_progress.is_none());
        rt
    }

    fn one_song(name: &str) -> (tempfile::TempDir, Runtime<State>, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let (rt, data) = cover_rt(
            tmp.path(),
            &[cover_song(name)],
            AudioBackendMode::Disabled,
            false,
        );
        (tmp, rt, data)
    }

    fn stored_covers(data: &Path) -> usize {
        fs::read_dir(data.join("previous-covers")).map_or(0, |dir| dir.count())
    }

    fn right_click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        rt.settle_all();
    }

    #[test]
    fn undo_in_the_toast_brings_the_old_cover_back_without_asking() {
        let (_tmp, mut rt, data) = one_song("song.flac");
        save_cover(&mut rt, square_image());
        let first = rt.state.tracks[0].cover.clone();
        save_cover(&mut rt, wide_image());
        assert_ne!(rt.state.tracks[0].cover, first);

        // The toast stays long enough to look at the new cover.
        rt.frame(4.0);
        rt.frame(4.0);
        rt.settle_all();
        rt.click("toast-undo");
        assert!(rt.state.cover_dialog.is_none());
        wait_until(&mut rt, SOON, |s| toast(s) == "Cover restored");
        assert_eq!(rt.state.tracks[0].cover, first);

        // Undoing the undo works too.
        rt.settle_all();
        rt.click("toast-undo");
        wait_until(&mut rt, SOON, |s| {
            s.tracks[0].cover != first && toast(s) == "Cover restored"
        });

        rt.state.request_remove_cover(rt.state.tracks[0].id);
        wait_until(&mut rt, SOON, |s| s.cover_dialog.is_some());
        rt.state.confirm_cover_dialog();
        wait_until(&mut rt, SOON, |s| toast(s) == "Cover removed");
        assert_eq!(rt.state.tracks[0].cover, None);
        rt.settle_all();
        rt.click("toast-undo");
        wait_until(&mut rt, SOON, |s| s.tracks[0].cover.is_some());
        // Only the last cover is kept.
        assert_eq!(rt.state.previous_covers.len(), 1);
        rt.state.flush_on_quit();
        assert!(stored_covers(&data) <= 1);
    }

    #[test]
    fn undo_leaves_a_cover_from_another_app_alone() {
        let (_tmp, mut rt, _) = one_song("song.mp3");
        save_cover(&mut rt, square_image());
        let path = rt.state.tracks[0].path.clone();
        let theirs = CoverSource::from_rgba(9, 9, vec![200; 9 * 9 * 4])
            .unwrap()
            .prepare(wrenn_core::CoverFit::Whole)
            .unwrap();
        wrenn_core::set_embedded_cover(&path, &theirs).unwrap();
        let before = fs::read(&path).unwrap();
        rt.settle_all();
        rt.click("toast-undo");
        wait_until(&mut rt, SOON, |s| {
            s.toast.as_ref().is_some_and(|t| t.is_error)
        });
        assert!(toast(&rt.state).contains("another app changed this song's cover"));
        assert_eq!(fs::read(&path).unwrap(), before);

        // The dialog shows their cover, so restoring from it may replace it.
        let id = rt.state.previous_covers[0].id;
        rt.state.request_restore_cover(id);
        wait_until(&mut rt, SOON, |s| s.cover_dialog.is_some());
        match &rt.state.cover_dialog {
            Some(CoverDialog::Restore { covers, .. }) => {
                assert!(covers.changed_elsewhere);
                assert_eq!(covers.previous, None);
                assert!(covers.current.is_some());
            }
            _ => panic!("the restore dialog should be open"),
        }
        rt.state.confirm_cover_dialog();
        wait_until(&mut rt, SOON, |s| s.tracks[0].cover.is_none());
        rt.state.flush_on_quit();
    }

    #[test]
    fn restore_is_in_the_song_menu_only_while_a_cover_is_saved() {
        let (_tmp, mut rt, _) = one_song("song.m4a");
        let row = rt.state.track_keys[0].clone();
        rt.settle_all();
        right_click(&mut rt, &row);
        assert!(rt.find("ctx-set-cover").is_some());
        assert!(rt.find("ctx-restore-cover").is_none());
        rt.state.close_menu();

        save_cover(&mut rt, square_image());
        let first = rt.state.tracks[0].cover.clone();
        save_cover(&mut rt, wide_image());
        let id = rt.state.tracks[0].id;
        rt.state.replace_queue(vec![id], 0);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        right_click(&mut rt, "np-cover");
        assert!(rt.find("np-set-cover").is_some());
        assert!(rt.find("np-restore-cover").is_none());
        rt.state.close_menu();
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();

        right_click(&mut rt, &row);
        rt.click("ctx-restore-cover");
        wait_until(&mut rt, SOON, |s| s.cover_dialog.is_some());
        assert!(rt.state.menu.is_none());
        rt.settle_all();
        assert!(rt.find("cover-previous").is_some());
        // Cancel changes nothing, and Enter restores.
        rt.click("cover-cancel");
        rt.frame(0.1);
        assert!(rt.state.cover_dialog.is_none() && rt.state.intents.is_empty());
        rt.state
            .request_restore_cover(rt.state.previous_covers[0].id);
        wait_until(&mut rt, SOON, |s| s.cover_dialog.is_some());
        rt.settle_all();
        rt.key(key(Key::Enter));
        wait_until(&mut rt, SOON, |s| toast(s) == "Cover restored");
        assert_eq!(rt.state.tracks[0].cover, first);
        rt.state.flush_on_quit();
    }

    #[test]
    fn settings_open_over_the_view_and_close_back_to_it() {
        for (w, h) in [
            (1280.0, 800.0),
            (900.0, 600.0),
            (700.0, 560.0),
            (420.0, 620.0),
            (380.0, 560.0),
        ] {
            let small = w < 680.0;
            let mut s = State::demo();
            setup_previous_covers(&mut s);
            s.set_view(View::Artists);
            let env = Env {
                system_dark: true,
                scale: 1.0,
            };
            let mut rt = App::new(app_spec())
                .with_state(s)
                .on_key_capture(on_key)
                .headless_runtime((w, h), env);
            let settle = |rt: &mut Runtime<State>| {
                rt.frame(0.1);
                rt.settle_all();
            };
            settle(&mut rt);
            let press = |rt: &mut Runtime<State>, k: &str| {
                assert!(rt.find(k).is_some(), "{w}x{h}: {k} is missing");
                rt.click(k);
                settle(rt);
            };

            press(&mut rt, "settings-btn");
            assert!(rt.find("settings-nav-about").is_some(), "{w}x{h}");
            // Only small windows start at the list alone.
            assert_eq!(rt.find("theme-light").is_none(), small, "{w}x{h}");
            press(&mut rt, "settings-nav-covers");
            press(&mut rt, "show-saved-covers");
            assert_eq!(rt.state.settings_page, Some(SettingsPage::SavedCovers));
            press(&mut rt, "settings-back");
            assert_eq!(rt.state.settings_page, Some(SettingsPage::Covers));
            press(&mut rt, "settings-back");
            assert_eq!(rt.state.settings_page, Some(SettingsPage::Index));
            press(&mut rt, "settings-back");
            assert_eq!(rt.state.settings_page, None, "{w}x{h}");
            assert_eq!(rt.state.view, View::Artists);

            // The button, a tab (also the current one) and a search close it as well.
            press(&mut rt, "settings-btn");
            press(&mut rt, "settings-btn");
            assert_eq!(rt.state.settings_page, None);
            press(&mut rt, "settings-btn");
            press(&mut rt, "tab-artists");
            assert_eq!(rt.state.settings_page, None);
            press(&mut rt, "settings-btn");
            rt.key(key(Key::Text("/".into())));
            rt.key(key(Key::Text("h".into())));
            settle(&mut rt);
            assert_eq!(rt.state.settings_page, None);
            if small {
                press(&mut rt, "settings-btn");
                press(&mut rt, "tab-queue");
                assert_eq!(rt.state.settings_page, None);
            }
        }
    }

    /// How far the queue is scrolled, in songs.
    fn queue_at(rt: &Runtime<State>) -> f32 {
        rt.state.up_next.at.get().offset / up_next::ROW
    }

    #[test]
    fn the_queue_opens_at_the_next_song_and_follows_the_music() {
        for (size, small) in [((1280.0, 800.0), false), ((420.0, 620.0), true)] {
            let mut rt = history_rt(size);
            update(&mut rt, |s| s.small_show_queue = true);
            let ids: Vec<TrackId> = rt.state.tracks.iter().take(60).map(|t| t.id).collect();
            update(&mut rt, |s| s.replace_queue(ids, 4));
            assert_eq!(queue_at(&rt), 5.0);
            update(&mut rt, State::next_track);
            assert_eq!(queue_at(&rt), 6.0);
            // A click on a song further down.
            let row = format!("queue-item-q{}", rt.state.queue_uids[8]);
            click(&mut rt, &row);
            assert_eq!(rt.state.queue.order_pos(), Some(8));
            for _ in 0..90 {
                rt.frame(1.0 / 60.0);
            }
            assert_eq!(queue_at(&rt), 9.0);

            if small {
                // Another view was open meanwhile.
                update(&mut rt, |s| s.set_view(View::Artists));
                update(&mut rt, State::next_track);
                update(&mut rt, |s| s.show_queue());
                assert_eq!(queue_at(&rt), 10.0);
            }
        }
    }

    #[test]
    fn the_queue_stays_where_someone_scrolled_it() {
        let mut rt = history_rt((1280.0, 800.0));
        let ids: Vec<TrackId> = rt.state.tracks.iter().take(60).map(|t| t.id).collect();
        update(&mut rt, |s| s.replace_queue(ids.clone(), 4));
        let row = format!("queue-item-q{}", rt.state.queue_uids[6]);
        let (x, y) = rt.find(&row).unwrap();
        rt.wheel(x, y, -430.0);
        rt.frame(0.1);
        rt.settle_all();
        let at = queue_at(&rt);
        assert!(at > 10.0, "{at}");
        update(&mut rt, State::next_track);
        assert_eq!(queue_at(&rt), at);
        // Other songs start at the next one again.
        update(&mut rt, |s| s.replace_queue(ids, 0));
        assert_eq!(queue_at(&rt), 1.0);
    }

    #[test]
    fn the_button_at_the_end_of_a_queue_row_removes_the_song() {
        for size in [(1280.0, 800.0), (420.0, 620.0)] {
            let mut rt = history_rt(size);
            update(&mut rt, |s| s.small_show_queue = true);
            let ids: Vec<TrackId> = rt.state.tracks.iter().take(20).map(|t| t.id).collect();
            update(&mut rt, |s| s.replace_queue(ids, 0));
            let before = rt.state.queue.len();
            let uid = rt.state.queue_uids[2];
            let current = rt.state.current_track;
            click(&mut rt, &format!("q-remove-q{uid}"));
            assert_eq!(rt.state.queue.len(), before - 1);
            assert!(!rt.state.queue_uids.contains(&uid));
            assert_eq!(rt.state.current_track, current);
        }
    }

    fn history_rt(size: (f32, f32)) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(State::demo())
            .on_key_capture(on_key)
            .headless_runtime(size, env);
        update(&mut rt, |s| s.small_show_queue = false);
        rt
    }

    /// Changes the state and shows the result.
    fn update(rt: &mut Runtime<State>, change: impl FnOnce(&mut State)) {
        change(&mut rt.state);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        assert!(rt.find(key).is_some(), "{key} is missing");
        rt.click(key);
        rt.frame(0.1);
        rt.settle_all();
    }

    const LANTERNS: &str = "The Lanterns";

    fn artist(name: &str) -> View {
        View::Artist(name.to_owned())
    }

    #[test]
    fn back_goes_to_where_the_page_was_opened_from() {
        for size in [(1280.0, 800.0), (420.0, 620.0)] {
            let mut rt = history_rt(size);
            let other = rt.state.artists[0].name.clone();
            assert_ne!(other, LANTERNS);
            update(&mut rt, |s| s.set_view(artist(LANTERNS)));
            update(&mut rt, |s| s.set_view(View::Playlists));
            update(&mut rt, |s| s.set_view(artist(&other)));
            update(&mut rt, |s| s.set_view(artist(LANTERNS)));
            click(&mut rt, "back-artists");
            assert_eq!(rt.state.view, artist(&other));
            click(&mut rt, "back-artists");
            assert_eq!(rt.state.view, View::Playlists);
            update(&mut rt, |s| s.set_view(View::Playlist(PlaylistId(1))));
            click(&mut rt, "back-playlists");
            assert_eq!(rt.state.view, View::Playlists);
        }
    }

    #[test]
    fn back_keeps_the_place_in_every_list() {
        for (size, songs) in [
            ((1280.0, 500.0), "tracks/viewport-scroll-area/viewport"),
            ((420.0, 560.0), "tracks-compact-scroll"),
        ] {
            let mut rt = history_rt(size);
            let longest = (1..=rt.state.playlists.len() as i64)
                .map(PlaylistId)
                .max_by_key(|id| rt.state.playlist_entries.get(id).map_or(0, Vec::len))
                .unwrap();
            for (view, list, by) in [
                (View::Songs, songs, 4000.0),
                (View::Artists, "artists-scroll", 90.0),
                (
                    View::Playlist(longest),
                    "playlist-entries-scroll-scroll-area/playlist-entries-scroll",
                    40.0,
                ),
            ] {
                update(&mut rt, |s| s.set_view(view.clone()));
                let (x, y) = rt.find(list).unwrap_or_else(|| panic!("{list} is missing"));
                rt.wheel(x, y, -by);
                rt.frame(0.1);
                rt.settle_all();
                let place = |rt: &Runtime<State>| rt.scroll_offset_f64(list).unwrap().1;
                let before = place(&rt);
                assert!(before > 10.0, "{list} didn't scroll: {before}");
                update(&mut rt, |s| s.set_view(artist(LANTERNS)));
                assert!(
                    rt.find(list).is_none() || place(&rt) < 1.0,
                    "a new page is at its top"
                );
                rt.click("back-artists");
                // The first frame already shows it there.
                rt.frame(0.016);
                assert!(
                    (place(&rt) - before).abs() < 1.0,
                    "{list}: {} of {before}",
                    place(&rt)
                );
                rt.settle_all();
                assert!((place(&rt) - before).abs() < 1.0);
            }
        }
    }

    #[test]
    fn another_artist_starts_at_the_top() {
        let list = "tracks/viewport-scroll-area/viewport";
        let mut rt = history_rt((1280.0, 500.0));
        let other = rt.state.artists[0].name.clone();
        update(&mut rt, |s| s.set_view(artist(LANTERNS)));
        let (x, y) = rt.find(list).unwrap();
        rt.wheel(x, y, -400.0);
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.scroll_offset_f64(list).unwrap().1 > 10.0);
        update(&mut rt, |s| s.set_view(artist(&other)));
        assert!(rt.scroll_offset_f64(list).unwrap().1 < 1.0);
    }

    /// Goes back or forward with the mouse, `Alt` and an arrow, or the keys made for it.
    fn step_by(rt: &mut Runtime<State>, way: &str, step: Step) {
        let back = step == Step::Back;
        match way {
            "mouse" => {
                let button = if back {
                    PointerButton::Back
                } else {
                    PointerButton::Forward
                };
                rt.button_down(300.0, 400.0, button);
                rt.button_up(300.0, 400.0, button);
            }
            "alt" => {
                let mut ev = key(if back { Key::Left } else { Key::Right });
                ev.mods = Mods::ALT;
                rt.key(ev);
            }
            _ => rt.key(key(if back {
                Key::BrowserBack
            } else {
                Key::BrowserForward
            })),
        }
        rt.frame(0.1);
        rt.settle_all();
    }

    #[test]
    fn mouse_buttons_and_keys_go_back_and_forward() {
        for way in ["mouse", "alt", "keys"] {
            let mut rt = history_rt((1280.0, 800.0));
            update(&mut rt, |s| s.set_view(artist(LANTERNS)));
            step_by(&mut rt, way, Step::Back);
            assert_eq!(rt.state.view, View::Songs, "{way}");
            // Also while typing, as in a browser.
            click(&mut rt, "search");
            step_by(&mut rt, way, Step::Forward);
            assert_eq!(rt.state.view, artist(LANTERNS), "{way}");

            // In the big view, back only closes it.
            let song = rt.state.tracks[0].id;
            update(&mut rt, |s| s.play_from_visible(song));
            click(&mut rt, "np-cover");
            assert!(rt.state.focus.open, "{way}");
            step_by(&mut rt, way, Step::Forward);
            assert!(rt.state.focus.open, "{way}");
            step_by(&mut rt, way, Step::Back);
            assert!(!rt.state.focus.open, "{way}");
            assert_eq!(rt.state.view, artist(LANTERNS), "{way}");

            // A dialog keeps its page.
            update(&mut rt, |s| s.open_rename_song(song, &mut Tx::default()));
            step_by(&mut rt, way, Step::Back);
            assert!(rt.state.rename_dialog.is_some(), "{way}");
            assert_eq!(rt.state.view, artist(LANTERNS), "{way}");
        }
    }

    fn touchpad(dx: f32, dy: f32) -> WheelEvent {
        WheelEvent::new(dx, dy).at(300.0, 300.0).precise(true)
    }

    /// Moves two fingers on a touchpad by each of `moves`, and leaves them there.
    fn hold_fingers(rt: &mut Runtime<State>, moves: &[(f32, f32)]) {
        for (i, &(dx, dy)) in moves.iter().enumerate() {
            let phase = if i == 0 {
                GesturePhase::Began
            } else {
                GesturePhase::Moved
            };
            rt.wheel_event(touchpad(dx, dy).phase(phase));
            rt.frame(0.016);
        }
    }

    /// Moves two fingers on a touchpad by each of `moves`, then lifts them.
    fn two_fingers(rt: &mut Runtime<State>, moves: &[(f32, f32)]) {
        hold_fingers(rt, moves);
        rt.wheel_event(touchpad(0.0, 0.0).phase(GesturePhase::Ended));
        rt.frame(0.1);
        rt.settle_all();
    }

    #[test]
    fn a_sideways_swipe_goes_one_page_back_or_forward() {
        for size in [(1280.0, 500.0), (420.0, 560.0)] {
            let mut rt = history_rt(size);
            update(&mut rt, |s| s.set_view(View::Artists));
            update(&mut rt, |s| s.set_view(View::Songs));
            let right = [(100.0, 10.0); 40];
            // However far it goes.
            two_fingers(&mut rt, &right);
            assert_eq!(rt.state.view, View::Artists, "{size:?}");
            two_fingers(&mut rt, &right.map(|(x, y)| (-x, y)));
            assert_eq!(rt.state.view, View::Songs, "{size:?}");
            // Too short.
            two_fingers(&mut rt, &right[..8]);
            assert_eq!(rt.state.view, View::Songs, "{size:?}");
        }
    }

    #[test]
    fn the_arrow_follows_the_fingers_and_the_page_changes_when_they_lift() {
        let mut rt = history_rt((1280.0, 800.0));
        let right = [(100.0, 0.0); 20];
        let x = |rt: &Runtime<State>| rt.find("swipe-arrow").map(|(x, _)| x);
        // There is nothing to go back to.
        hold_fingers(&mut rt, &right);
        assert_eq!(x(&rt), None);
        two_fingers(&mut rt, &right);
        assert_eq!(rt.state.view, View::Songs);

        update(&mut rt, |s| s.set_view(View::Artists));
        hold_fingers(&mut rt, &right[..4]);
        let near = x(&rt).unwrap();
        hold_fingers(&mut rt, &right);
        let far = x(&rt).unwrap();
        assert!(far > near + 20.0, "{far} after {near}");
        assert_eq!(rt.state.view, View::Artists, "only when they lift");
        // Back to where they came from, which cancels it.
        for _ in 0..8 {
            rt.wheel_event(touchpad(-100.0, 0.0));
            rt.frame(0.016);
        }
        assert!(x(&rt).unwrap() < far);
        rt.wheel_event(touchpad(0.0, 0.0).phase(GesturePhase::Ended));
        rt.frame(0.016);
        assert!(x(&rt).is_some(), "it slides out");
        rt.frame(0.3);
        rt.frame(0.1);
        assert_eq!(x(&rt), None);
        assert_eq!(rt.state.view, View::Artists);

        two_fingers(&mut rt, &right);
        assert_eq!(rt.state.view, View::Songs);
        rt.frame(0.3);
        rt.frame(0.1);
        assert_eq!(x(&rt), None);

        // From the other side.
        hold_fingers(&mut rt, &right.map(|(x, _)| (-x, 0.0)));
        assert!(x(&rt).unwrap() > 1100.0);
        // The window never hears that they left.
        for _ in 0..50 {
            rt.frame(0.1);
        }
        assert_eq!(x(&rt), None);
        assert_eq!(rt.state.view, View::Songs);
    }

    #[test]
    fn scrolling_a_list_is_never_a_swipe() {
        let list = "tracks/viewport-scroll-area/viewport";
        let place = |rt: &Runtime<State>| rt.scroll_offset_f64(list).unwrap().1;
        let mut rt = history_rt((1280.0, 500.0));
        update(&mut rt, |s| s.set_view(View::Artists));
        update(&mut rt, |s| s.set_view(View::Songs));
        // Down, and then also sideways.
        let mut moves = vec![(5.0, -60.0); 10];
        moves.extend([(200.0, -20.0); 20]);
        two_fingers(&mut rt, &moves);
        assert_eq!(rt.state.view, View::Songs);
        let down = place(&rt);
        assert!(down > 500.0, "{down}");
        // It starts a bit sideways, but turns out to be a scroll.
        let mut moves = vec![(12.0, 0.0), (0.0, -24.0)];
        moves.extend([(0.0, -60.0); 10]);
        two_fingers(&mut rt, &moves);
        assert_eq!(rt.state.view, View::Songs);
        assert!(place(&rt) > down + 400.0, "{} after {down}", place(&rt));
        // The wheel of a mouse, also when it tilts.
        rt.wheel_xy(300.0, 300.0, 5000.0, 0.0);
        rt.frame(0.1);
        assert_eq!(rt.state.view, View::Songs);
    }

    #[test]
    fn back_skips_a_deleted_playlist() {
        let mut rt = history_rt((1280.0, 800.0));
        let playlist = PlaylistId(1);
        update(&mut rt, |s| s.set_view(View::Playlist(playlist)));
        update(&mut rt, |s| s.show_settings_page(SettingsPage::About));
        update(&mut rt, |s| s.set_view(View::Artists));
        update(&mut rt, |s| s.playlists.retain(|p| p.id != playlist));
        let mut tx = Tx::default();
        assert!(rt.state.go(Step::Back, &mut tx));
        assert_eq!(rt.state.settings_page, Some(SettingsPage::About));
        assert_eq!(
            rt.state.view,
            View::Playlists,
            "the playlist under it is gone"
        );
        assert!(rt.state.go(Step::Back, &mut tx));
        assert_eq!(
            (&rt.state.view, rt.state.settings_page),
            (&View::Songs, None)
        );
        assert!(!rt.state.go(Step::Back, &mut tx));
        assert_eq!(rt.state.view, View::Songs);
    }

    #[test]
    fn closing_settings_is_going_back() {
        let mut rt = history_rt((1280.0, 800.0));
        let mut tx = Tx::default();
        update(&mut rt, |s| s.set_view(View::Artists));
        update(&mut rt, |s| s.show_settings_page(SettingsPage::Index));
        // What is open already, so it isn't another page.
        update(&mut rt, |s| s.show_settings_page(SettingsPage::Appearance));
        update(&mut rt, |s| s.show_settings_page(SettingsPage::Covers));
        press(&mut rt, Key::Escape);
        assert_eq!(
            (&rt.state.view, rt.state.settings_page),
            (&View::Artists, None)
        );
        for page in [SettingsPage::Appearance, SettingsPage::Covers] {
            assert!(rt.state.go(Step::Forward, &mut tx));
            assert_eq!(rt.state.settings_page, Some(page));
        }
        assert!(!rt.state.go(Step::Forward, &mut tx));
        for _ in 0..3 {
            assert!(rt.state.go(Step::Back, &mut tx));
        }
        assert_eq!(
            (&rt.state.view, rt.state.settings_page),
            (&View::Songs, None)
        );
        // A new page leaves nothing to go forward to.
        rt.state.set_view(View::Playlists);
        assert!(!rt.state.go(Step::Forward, &mut tx));
    }

    #[test]
    fn the_wren_opens_about_and_searching_closes_it() {
        let mut rt = headless_rt(State::demo());
        rt.click("wren");
        rt.frame(0.1);
        rt.settle_all();
        assert_eq!(rt.state.settings_page, Some(SettingsPage::About));
        assert!(
            rt.find("search").is_none(),
            "Settings has nothing to search"
        );

        rt.key(KeyEvent::from(Key::Command('f')));
        rt.frame(0.2);
        assert_eq!(rt.state.settings_page, None);
        assert!(rt.state.search.focused);
    }

    #[test]
    fn the_buttons_and_the_wren_never_cover_the_views_or_leave_the_sheet() {
        for w in [
            380.0, 420.0, 679.0, 680.0, 700.0, 730.0, 900.0, 1080.0, 1280.0,
        ] {
            for open in [false, true] {
                let mut s = State::demo();
                if s.player_open() != open {
                    s.toggle_player();
                }
                let env = Env {
                    system_dark: true,
                    scale: 1.0,
                };
                let mut rt = App::new(app_spec())
                    .with_state(s)
                    .on_key_capture(on_key)
                    .headless_runtime((w, 600.0), env);
                rt.frame(0.0);
                if w >= 680.0 && rt.state.player_open() != open {
                    rt.state.toggle_player();
                }
                rt.frame(0.1);
                rt.settle_all();
                let rect = |key: &str| {
                    rt.elements()
                        .into_iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap_or_else(|| panic!("{key} is missing at {w}"))
                        .rect
                };
                let sheet = rect("library-sheet");
                let views = rect("tab-playlists");
                let search = rect("search");
                for key in ["folders-btn", "settings-btn", "wren"] {
                    let [x, y, width, height] = rect(key);
                    assert!(
                        x + width <= sheet[0] + sheet[2],
                        "{key} sticks out at {w}, player open: {open}"
                    );
                    for other in [views, search] {
                        let apart = x >= other[0] + other[2]
                            || y >= other[1] + other[3]
                            || y + height <= other[1];
                        assert!(apart, "{key} covers something at {w}, player open: {open}");
                    }
                }
                assert!(search[2] >= 120.0, "no room to search at {w}");
            }
        }
    }

    #[test]
    fn settings_open_without_any_songs() {
        let mut rt = headless_rt(State::empty());
        rt.click("settings-btn");
        rt.frame(0.1);
        rt.settle_all();
        rt.click("theme-light");
        rt.frame(0.1);
        assert!(!rt.state.is_dark(true));
        rt.click("settings-nav-covers");
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.find("days-30").is_some());
        assert!(rt.find("show-saved-covers").is_none());
        rt.key(key(Key::Escape));
        rt.frame(0.1);
        assert_eq!(rt.state.settings_page, None);
    }

    #[test]
    fn theme_changes_at_once_and_is_remembered() {
        let (_tmp, mut rt, data) = one_song("song.flac");
        assert!(rt.state.is_dark(true) && !rt.state.is_dark(false));
        rt.click("settings-btn");
        rt.frame(0.1);
        rt.settle_all();
        for (segment, on_dark, on_light) in [
            ("theme-dark", true, true),
            ("theme-system", true, false),
            ("theme-light", false, false),
        ] {
            rt.click(segment);
            rt.frame(0.1);
            assert_eq!(rt.state.is_dark(true), on_dark, "{segment}");
            assert_eq!(rt.state.is_dark(false), on_light, "{segment}");
        }
        rt.state.flush_on_quit();

        // Known before the library is loaded, so the window never flashes in the wrong colors.
        let state = State::for_backend(BackendConfig {
            paths: DataPaths::from_data_dir(&data),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        assert!(state.loading && !state.is_dark(true));
        let mut rt = reopen(&data);
        assert_eq!(rt.state.settings.theme, Theme::Light);
        rt.state.flush_on_quit();
    }

    /// A paused song at the default volume, with a fake player that has loaded it.
    fn playing_two_songs() -> (State, FakePlayer, [PathBuf; 2]) {
        let mut s = State::demo();
        let fake = FakePlayer::default();
        s.set_player(Box::new(fake.clone()));
        let (a, b) = (s.tracks[0].clone(), s.tracks[1].clone());
        s.replace_queue(vec![a.id, b.id], 0);
        s.flush_player_commands();
        fake.take_commands();
        (s, fake, [a.path, b.path])
    }

    fn pump(s: &mut State, now_s: f64) {
        s.poll_background(now_s, &mut Tx::default());
    }

    #[test]
    fn a_song_keeps_its_volume_and_the_next_one_has_its_own() {
        let (mut s, fake, [a, b]) = playing_two_songs();
        s.set_volume(40);
        s.next_track();
        assert_eq!(s.volume, 75);
        s.flush_player_commands();
        let cmds = fake.take_commands();
        assert_eq!(cmds[0], PlayerCommand::SetLevel(a.clone(), 40));
        assert!(matches!(
            &cmds[1],
            PlayerCommand::Load { path, level: 75, .. } if *path == b
        ));
        // Skipping right away still saves it, for the song it was meant for.
        assert_eq!(
            s.drain_intents(),
            vec![AppIntent::SaveSongVolume {
                path: a.clone(),
                volume: Some(40)
            }]
        );
        s.prev_track();
        assert_eq!(s.volume, 40);
        s.flush_player_commands();
        assert!(matches!(
            &fake.take_commands()[0],
            PlayerCommand::Load { path, level: 40, .. } if *path == a
        ));
        // The volume of the other songs is what is stored with the queue.
        assert_eq!(s.persisted_playback().volume, 75);
    }

    #[test]
    fn a_drag_ends_with_the_song() {
        let (mut s, fake, [_, b]) = playing_two_songs();
        s.drag_volume(60, Phase::Down);
        s.drag_volume(30, Phase::Move);
        let generation = s.playback_gen;
        s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation,
            path: b.clone(),
        });
        assert_eq!(s.volume, 75);
        s.drag_volume(10, Phase::Move);
        s.drag_volume(5, Phase::Up);
        assert_eq!(s.volume, 75, "the rest of the drag was for the last song");
        s.flush_player_commands();
        assert!(
            !fake
                .take_commands()
                .contains(&PlayerCommand::SetLevel(b, 10))
        );
        s.drag_volume(50, Phase::Down);
        assert_eq!(s.volume, 50);
    }

    #[test]
    fn a_repeated_song_is_preloaded_again_at_its_new_volume() {
        let (mut s, fake, [a, _]) = playing_two_songs();
        s.queue.set_repeat(Repeat::One);
        pump(&mut s, 0.0);
        s.set_volume(40);
        pump(&mut s, 1.0);
        fake.take_commands();
        pump(&mut s, 1.6);
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some((a.clone(), 40)))]
        );

        // It repeats before a change could be preloaded, so it's corrected as it starts.
        s.set_volume(20);
        s.flush_player_commands();
        fake.take_commands();
        let generation = s.playback_gen;
        s.apply_player_event(PlayerEvent::TrackAdvanced {
            generation,
            path: a.clone(),
        });
        s.flush_player_commands();
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::SetLevel(a.clone(), 20),
                PlayerCommand::SetNext(Some((a, 20)))
            ]
        );
    }

    #[test]
    fn the_volume_of_other_songs_leaves_changed_songs_alone() {
        let (mut s, fake, [a, b]) = playing_two_songs();
        s.set_base_volume(50);
        assert_eq!(s.volume, 50);
        pump(&mut s, 0.0);
        pump(&mut s, 0.6);
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::SetLevel(a, 50),
                PlayerCommand::SetNext(Some((b, 50)))
            ]
        );
        s.set_volume(80);
        s.set_base_volume(30);
        assert_eq!(s.volume, 80);
        assert!(fake.take_commands().is_empty());
    }

    #[test]
    fn turning_song_volumes_off_and_on_never_makes_the_song_louder() {
        let (mut s, fake, [a, b]) = playing_two_songs();
        s.set_volume(40);
        s.flush_player_commands();
        fake.take_commands();

        // Whichever makes it quieter goes first.
        s.set_song_volumes(false);
        assert_eq!(s.volume, 75);
        s.flush_player_commands();
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::SetVolume(75),
                PlayerCommand::SetLevel(a.clone(), 100),
                PlayerCommand::SetNext(Some((b.clone(), 100))),
            ]
        );
        s.set_volume(60);
        s.flush_player_commands();
        assert_eq!(fake.take_commands(), vec![PlayerCommand::SetVolume(60)]);

        s.set_song_volumes(true);
        assert_eq!(s.volume, 40);
        s.flush_player_commands();
        assert_eq!(
            fake.take_commands(),
            vec![
                PlayerCommand::SetLevel(a, 40),
                PlayerCommand::SetVolume(100),
                PlayerCommand::SetNext(Some((b, 60))),
            ]
        );
    }

    #[test]
    fn song_volumes_and_the_setting_survive_a_restart() {
        let (_tmp, mut rt, data) = one_song("song.flac");
        let id = rt.state.tracks[0].id;
        rt.state.replace_queue(vec![id], 0);
        rt.state.set_volume(40);
        rt.state.flush_on_quit();

        let mut rt = reopen(&data);
        assert_eq!((rt.state.volume, rt.state.volumes.base()), (40, 75));
        rt.click("settings-btn");
        rt.frame(0.1);
        rt.click("settings-nav-playback");
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.find("other-songs-volume").is_some());
        rt.click("song-volumes-off");
        rt.frame(0.1);
        rt.settle_all();
        assert_eq!(rt.state.volume, 75);
        assert!(rt.find("other-songs-volume").is_none());
        rt.state.flush_on_quit();

        let mut rt = reopen(&data);
        assert_eq!(rt.state.volume, 75);
        rt.state.set_song_volumes(true);
        assert_eq!(rt.state.volume, 40);
        rt.state.flush_on_quit();
    }

    #[test]
    fn dragging_the_scroll_bar_scrolls_and_stays_clear_of_row_buttons() {
        let mut rt = headless_rt(State::demo());
        let id = rt.state.tracks[0].id;
        rt.state.replace_queue(vec![id; 50], 0);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        let first = rt.state.track_keys[0].clone();
        let last = rt.state.track_keys[rt.state.tracks.len() - 1].clone();
        assert!(rt.find(&first).is_some());

        // The library sheet's right edge, at the top of the list.
        rt.pointer_down(874.0, 142.0);
        rt.pointer_move(874.0, 400.0);
        rt.frame(0.2);
        rt.pointer_move(874.0, 790.0);
        rt.pointer_up(874.0, 790.0);
        rt.frame(0.3);
        rt.settle_all();
        assert!(rt.find(&first).is_none());
        assert!(rt.find(&last).is_some(), "the end of the list is reached");
        assert_eq!(rt.state.table.selected().count(), 0, "no row was pressed");

        let uid = rt.state.queue_uids[1];
        rt.click(&format!("q-remove-q{uid}"));
        assert_eq!(rt.state.queue.len(), 49);
    }

    #[test]
    fn the_window_size_and_maximized_state_are_remembered() {
        fn report(rt: &mut Runtime<State>, size: (u32, u32), maximized: bool) {
            let now = WindowGeometry::from_parts(size, 1.25, true, maximized, false);
            rt.update_if(|s, tx| on_window_geometry(s, now, tx));
        }
        let (_tmp, mut rt, data) = one_song("song.flac");
        let db = DataPaths::from_data_dir(&data).db_path;
        assert_eq!(WindowState::peek(&db), WindowState::default());

        // Saved once the window stops changing, without waiting for Wrenn to quit.
        report(&mut rt, (1251, 916), false);
        let resized = WindowState {
            size: (1001, 733),
            maximized: false,
        };
        wait_until(&mut rt, SOON, |_| WindowState::peek(&db) == resized);

        // Quitting right after a change saves it too.
        report(&mut rt, (3200, 1800), true);
        rt.state.flush_on_quit();
        assert_eq!(
            WindowState::peek(&db),
            WindowState {
                maximized: true,
                ..resized
            }
        );
    }

    #[test]
    fn a_setting_changed_before_the_library_loads_leaves_the_others_alone() {
        let (_tmp, mut rt, data) = one_song("song.flac");
        rt.state.pick_previous_cover_days(Some(90));
        rt.state.flush_on_quit();

        let mut state = State::for_backend(BackendConfig {
            paths: DataPaths::from_data_dir(&data),
            audio: AudioBackendMode::Disabled,
            media_controls: false,
        });
        assert!(state.loading);
        // The stored settings are known already, so picking the default is a change.
        assert_eq!(state.settings.previous_cover_days, 90);
        state.set_theme(Theme::Dark);
        state.show_settings_page(SettingsPage::Covers);
        state.pick_previous_cover_days(None);
        state.days_edit = TextEdit::new("4");
        let mut rt = headless_rt(state);
        wait_until(&mut rt, SOON, |s| !s.loading && s.scan_progress.is_none());
        assert_eq!(rt.state.settings.theme, Theme::Dark);
        assert_eq!(rt.state.settings.previous_cover_days, 90);
        // Loading didn't interrupt the typing.
        assert!(rt.state.custom_days);
        assert_eq!(rt.state.days_edit.text, "4");
        rt.state.days_edit = TextEdit::new("");
        rt.state.flush_on_quit();

        let mut rt = reopen(&data);
        assert_eq!(rt.state.settings.theme, Theme::Dark);
        assert_eq!(rt.state.settings.previous_cover_days, 90);
        rt.state.flush_on_quit();
    }

    #[test]
    fn previous_cover_days_accept_presets_and_whole_numbers() {
        let (_tmp, mut rt, data) = one_song("song.flac");
        rt.state.show_settings_page(SettingsPage::Covers);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.find("custom-days").is_none());
        rt.click("days-90");
        rt.frame(0.1);
        assert_eq!(rt.state.settings.previous_cover_days, 90);

        // Custom starts at the current time, with the field ready to type over it.
        rt.click("days-custom");
        rt.frame(0.1);
        rt.settle_all();
        assert_eq!(rt.state.days_edit.text, "90");
        let type_days = |rt: &mut Runtime<State>, text: &str| {
            for ch in text.chars() {
                rt.key(key(Key::Text(ch.to_string())));
            }
            rt.frame(0.1);
        };
        type_days(&mut rt, "45");
        assert_eq!(rt.state.days_edit.text, "45");
        // Nothing counts until the user is done typing.
        assert_eq!(rt.state.settings.previous_cover_days, 90);
        rt.key(key(Key::Enter));
        rt.frame(0.1);
        assert_eq!(rt.state.settings.previous_cover_days, 45);

        for bad in ["0", "3651", "2.5", "x"] {
            rt.state.days_edit = TextEdit::new(bad);
            rt.state.commit_custom_days();
            assert_eq!(rt.state.settings.previous_cover_days, 45, "{bad}");
            assert_eq!(rt.state.days_edit.text, "45", "{bad}");
        }

        // Quitting in the middle of typing still saves.
        rt.state.days_edit = TextEdit::new("12");
        rt.state.flush_on_quit();
        let mut rt = reopen(&data);
        assert_eq!(rt.state.settings.previous_cover_days, 12);
        rt.state.show_settings_page(SettingsPage::Covers);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.find("custom-days").is_some());
        rt.click("days-7");
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.find("custom-days").is_none());
        rt.state.flush_on_quit();
        assert_eq!(reopen(&data).state.settings.previous_cover_days, 7);
    }

    #[test]
    fn saved_covers_can_be_restored_and_deleted_from_the_list() {
        let tmp = tempfile::tempdir().unwrap();
        let songs = ["song.flac", "song.mp3", "song.ogg"].map(cover_song);
        let (mut rt, data) = cover_rt(tmp.path(), &songs, AudioBackendMode::Disabled, false);
        let ids: Vec<TrackId> = rt.state.tracks.iter().map(|t| t.id).collect();
        for (i, id) in ids.iter().enumerate() {
            for color in [10, 90] {
                let level = color + i as u8 * 20;
                let source = CoverSource::from_rgba(8, 8, vec![level; 8 * 8 * 4]).unwrap();
                rt.state.toast = None;
                rt.state.open_set_cover(*id, Ok(LoadedCover::new(source)));
                rt.state.confirm_cover_dialog();
                wait_until(&mut rt, SOON, |s| toast(s) == "Cover saved");
            }
        }
        assert_eq!(rt.state.saved_covers.len(), 3);
        assert_eq!(stored_covers(&data), 3);

        rt.state.show_settings_page(SettingsPage::Covers);
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        rt.click("show-saved-covers");
        rt.frame(0.1);
        rt.settle_all();
        // The latest change comes first.
        let saved: Vec<_> = rt.state.previous_covers.iter().map(|p| p.id).collect();
        assert_eq!(rt.state.previous_covers[0].track, Some(ids[2]));

        rt.click(&format!("saved-restore-{}", saved[0].0));
        wait_until(&mut rt, SOON, |s| s.cover_dialog.is_some());
        rt.settle_all();
        rt.click("cover-restore");
        wait_until(&mut rt, SOON, |s| toast(s) == "Cover restored");
        assert_eq!(rt.state.settings_page, Some(SettingsPage::SavedCovers));
        assert_eq!(rt.state.saved_covers.len(), 3);

        rt.settle_all();
        rt.click(&format!("saved-delete-{}", saved[1].0));
        assert_eq!(rt.state.saved_covers.len(), 2);
        let deadline = Instant::now() + SOON;
        while stored_covers(&data) != 2 && Instant::now() < deadline {
            rt.frame(0.02);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(stored_covers(&data), 2);

        // Deleting everything asks first, and Escape only closes the question.
        rt.state.toast = None;
        rt.frame(0.1);
        rt.settle_all();
        rt.click("covers-delete-all");
        rt.frame(0.1);
        rt.settle_all();
        rt.key(key(Key::Escape));
        rt.frame(0.1);
        rt.settle_all();
        assert!(!rt.state.delete_covers_confirm);
        assert_eq!(rt.state.settings_page, Some(SettingsPage::SavedCovers));
        rt.click("covers-delete-all");
        rt.frame(0.1);
        rt.settle_all();
        rt.click("covers-delete-confirm");
        assert!(rt.state.saved_covers.is_empty());
        rt.state.flush_on_quit();
        assert_eq!(stored_covers(&data), 0);
        // The songs keep the covers they have.
        assert!(reopen(&data).state.tracks.iter().all(|t| t.cover.is_some()));
    }

    #[test]
    fn covers_that_are_due_are_deleted_when_the_app_starts() {
        let (_tmp, mut rt, data) = one_song("song.wav");
        save_cover(&mut rt, square_image());
        save_cover(&mut rt, wide_image());
        rt.state.pick_previous_cover_days(Some(7));
        rt.frame(0.1);
        // A shorter time doesn't delete anything at once.
        assert_eq!(rt.state.saved_covers.len(), 1);
        rt.state.flush_on_quit();
        assert_eq!(stored_covers(&data), 1);

        // Pretend the change was made 8 days ago, and that the thumbnails were cleared.
        let db = rusqlite::Connection::open(data.join("library.db")).unwrap();
        let age = |days: i64| {
            let at = unix_now() - days * 24 * 60 * 60;
            db.execute("UPDATE previous_covers SET changed_at = ?1", [at])
                .unwrap();
        };
        age(6);
        fs::remove_dir_all(data.join("covers")).unwrap();
        let mut rt = reopen(&data);
        let cover = rt.state.previous_covers[0].cover.clone().unwrap();
        wait_until(&mut rt, SOON, |s| {
            let dir = s.covers_dir.as_ref().unwrap();
            dir.join(format!("{cover}.jpg")).is_file()
        });
        rt.state.flush_on_quit();

        age(8);
        let mut rt = reopen(&data);
        wait_until(&mut rt, SOON, |s| s.previous_covers.is_empty());
        rt.state.flush_on_quit();
        assert_eq!(stored_covers(&data), 0);
    }

    #[test]
    fn about_opens_links_and_copies_the_version() {
        let mut s = State::demo();
        scene_settings_about(&mut s);
        let dir = s.data_dir.clone().unwrap();
        let mut rt = headless_rt(s);
        rt.settle_all();
        for button in ["about-releases", "about-source", "about-issues"] {
            rt.click(button);
        }
        assert_eq!(
            rt.take_url_requests(),
            [
                "https://github.com/0xKa/wrenn/releases",
                "https://github.com/0xKa/wrenn",
                "https://github.com/0xKa/wrenn/issues",
            ]
        );
        rt.click("about-folder");
        assert_eq!(rt.take_path_requests()[0].path, dir);
        rt.click("about-copy");
        assert_eq!(toast(&rt.state), "Version copied");
        let copied = rt.take_copy_request().unwrap();
        assert_eq!(copied.content().text(), version::version_line());
    }

    // ---- Renaming songs ----------------------------------------------------------------------

    fn song_id(s: &State, title: &str) -> TrackId {
        s.tracks.iter().find(|t| t.title == title).unwrap().id
    }

    fn song_files(tmp: &tempfile::TempDir) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(tmp.path().join("music"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Types over the name in the rename dialog, which must be selected and focused.
    fn type_name(rt: &mut Runtime<State>, name: &str) {
        rt.frame(0.1);
        rt.settle_all();
        rt.key(key(Key::Text(name.to_owned())));
        rt.frame(0.1);
        assert_eq!(rt.state.song_name_edit.text, name);
    }

    /// `song.flac` and `song.mp3`, called "one" and "two", queued with a fake player.
    fn two_real_songs() -> (tempfile::TempDir, Runtime<State>, FakePlayer) {
        let tmp = tempfile::tempdir().unwrap();
        let songs = [tmp.path().join("one.flac"), tmp.path().join("two.mp3")];
        for (from, to) in ["song.flac", "song.mp3"].iter().zip(&songs) {
            fs::copy(cover_song(from), to).unwrap();
        }
        let (mut rt, _) = cover_rt(tmp.path(), &songs, AudioBackendMode::Disabled, false);
        let fake = FakePlayer::default();
        rt.state.set_player(Box::new(fake.clone()));
        let queue = ["one", "two"].map(|title| song_id(&rt.state, title));
        rt.state.replace_queue(queue.to_vec(), 0);
        rt.state.flush_player_commands();
        rt.frame(0.1);
        rt.settle_all();
        fake.take_commands();
        (tmp, rt, fake)
    }

    #[test]
    fn renaming_from_the_song_list_renames_the_file_and_undo_brings_it_back() {
        let (tmp, mut rt, data) = one_song("song.flac");
        let row = rt.state.track_keys[0].clone();
        right_click(&mut rt, &row);
        rt.click("ctx-rename");
        assert!(rt.state.menu.is_none());
        type_name(&mut rt, "Hello, Wörld!");
        rt.key(key(Key::Enter));
        wait_until(&mut rt, SOON, |s| toast(s) == "Renamed to Hello, Wörld!");
        assert!(rt.state.rename_dialog.is_none());
        assert_eq!(rt.state.tracks[0].title, "Hello, Wörld!");
        assert_eq!(song_files(&tmp), ["Hello, Wörld!.flac"]);

        rt.settle_all();
        rt.click("toast-undo");
        wait_until(&mut rt, SOON, |s| toast(s) == "Renamed to song");
        assert_eq!(rt.state.tracks[0].title, "song");
        assert_eq!(song_files(&tmp), ["song.flac"]);
        rt.state.flush_on_quit();
        assert_eq!(reopen(&data).state.tracks[0].title, "song");
    }

    #[test]
    fn a_name_that_cannot_be_used_keeps_the_dialog_open_and_says_why() {
        let (tmp, mut rt, _) = one_song("song.flac");
        let id = rt.state.tracks[0].id;
        // Not in the library, so only the disk knows about it.
        fs::write(tmp.path().join("music/Taken.flac"), b"keep me").unwrap();
        let row = rt.state.track_keys[0].clone();
        right_click(&mut rt, &row);
        rt.click("ctx-rename");

        type_name(&mut rt, "AC/DC");
        assert!(rt.state.new_file_name().is_err());
        rt.key(key(Key::Enter));
        rt.frame(0.1);
        assert!(!rt.state.rename_dialog.as_ref().unwrap().saving);

        rt.key(key(Key::Command('a')));
        type_name(&mut rt, "Taken");
        rt.click("song-rename-save");
        wait_until(&mut rt, SOON, |s| {
            s.rename_dialog.as_ref().is_some_and(|d| d.failed.is_some())
        });
        let why = rt.state.new_file_name().unwrap_err();
        assert!(why.contains("already has this name"), "{why}");
        assert_eq!(
            fs::read(tmp.path().join("music/Taken.flac")).unwrap(),
            b"keep me"
        );

        // Another name can be tried right away.
        rt.key(key(Key::Command('a')));
        type_name(&mut rt, "Free");
        assert_eq!(rt.state.new_file_name().unwrap(), "Free.flac");
        rt.key(key(Key::Escape));
        rt.frame(0.1);
        assert!(rt.state.rename_dialog.is_none());
        assert_eq!(rt.state.track(id).unwrap().title, "song");
        assert_eq!(song_files(&tmp), ["Taken.flac", "song.flac"]);
    }

    #[test]
    fn a_long_name_leaves_room_for_undo_in_the_toast() {
        let undo_at = |scene: fn(&mut State)| {
            let mut s = State::demo();
            scene(&mut s);
            let mut rt = headless_rt(s);
            rt.settle_all();
            rt.find("toast-undo").unwrap()
        };
        // "Cover saved" has plenty of room, so that is where the button belongs.
        assert_eq!(undo_at(scene_song_rename_undo), undo_at(scene_cover_undo));
    }

    #[test]
    fn the_playing_song_plays_on_under_its_new_name() {
        let (tmp, mut rt, fake) = two_real_songs();
        let music = tmp.path().join("music");
        let (one, two) = (music.join("one.flac"), music.join("two.mp3"));
        // Chosen just before, so it isn't stored yet.
        rt.state.set_volume(40);
        rt.state.flush_player_commands();
        fake.take_commands();

        right_click(&mut rt, "np-title");
        rt.click("np-rename");
        type_name(&mut rt, "uno");
        rt.click("song-rename-save");
        wait_until(&mut rt, SOON, |s| toast(s) == "Renamed to uno");
        let uno = music.join("uno.flac");
        rt.state.flush_player_commands();
        let commands = fake.take_commands();
        assert!(commands.contains(&PlayerCommand::Renamed(one.clone(), uno.clone())));
        assert!(
            !commands
                .iter()
                .any(|c| matches!(c, PlayerCommand::Load { .. } | PlayerCommand::Stop)),
            "{commands:?}"
        );
        assert!(rt.state.playing);
        assert_eq!(rt.state.volume, 40);
        rt.state.set_volume(30);
        rt.state.flush_player_commands();
        assert!(
            fake.take_commands()
                .contains(&PlayerCommand::SetLevel(uno.clone(), 30))
        );

        // The next song is loaded already, so the player must hear of its new name too.
        let id = song_id(&rt.state, "two");
        rt.state.open_rename_song(id, &mut Tx::default());
        rt.state.song_name_edit = TextEdit::new("dos");
        rt.state.confirm_rename_song();
        wait_until(&mut rt, SOON, |s| toast(s) == "Renamed to dos");
        let dos = music.join("dos.mp3");
        rt.state.flush_player_commands();
        assert!(
            fake.take_commands()
                .contains(&PlayerCommand::SetNext(Some((dos.clone(), 75))))
        );

        // It may still have gotten to that song under the old name.
        let generation = rt.state.playback_gen;
        rt.state.apply_player_event(PlayerEvent::TrackAdvanced {
            generation,
            path: two,
        });
        assert_eq!(rt.state.current_track, Some(id));

        rt.state.flush_on_quit();
        let rt = reopen(&tmp.path().join("data"));
        assert_eq!(rt.state.volumes.of(&uno), 30);
        assert_eq!(rt.state.volumes.of(&one), 75);
    }

    #[test]
    fn a_song_that_starts_just_as_it_is_renamed_is_loaded_again() {
        let (tmp, mut rt, fake) = two_real_songs();
        let id = song_id(&rt.state, "one");
        rt.state.open_rename_song(id, &mut Tx::default());
        rt.state.song_name_edit = TextEdit::new("uno");
        rt.state.confirm_rename_song();
        wait_until(&mut rt, SOON, |s| toast(s) == "Renamed to uno");
        rt.state.flush_player_commands();
        fake.take_commands();

        let generation = rt.state.playback_gen;
        rt.state.apply_player_event(PlayerEvent::Error {
            generation,
            path: tmp.path().join("music/one.flac"),
            message: "no such file".to_owned(),
            next_track: false,
        });
        rt.state.flush_player_commands();
        let uno = tmp.path().join("music/uno.flac");
        assert!(matches!(
            &fake.take_commands()[0],
            PlayerCommand::Load { path, start_paused: false, .. } if *path == uno
        ));
        assert_eq!(toast(&rt.state), "Renamed to uno", "no error is shown");
    }

    #[test]
    fn the_queue_menu_acts_on_the_song_it_was_opened_for() {
        let (_tmp, mut rt, _) = two_real_songs();
        let two = song_id(&rt.state, "two");
        let row = format!("queue-item-q{}", rt.state.queue_uids[1]);
        right_click(&mut rt, &row);
        rt.click("queue-rename");
        rt.frame(0.1);
        assert_eq!(rt.state.rename_dialog.as_ref().unwrap().track, two);
        assert_eq!(rt.state.song_name_edit.text, "two");
        rt.settle_all();
        rt.click("song-rename-cancel");
        rt.frame(0.1);
        rt.settle_all();
        assert!(rt.state.rename_dialog.is_none());

        right_click(&mut rt, &row);
        // The queue may change while the menu is open.
        rt.state.move_queue_item(1, 0);
        rt.click("queue-remove");
        assert!(rt.state.song_menu.is_none());
        assert_eq!(rt.state.queue.items(), [song_id(&rt.state, "one")]);
    }

    #[test]
    fn show_in_file_manager_is_in_every_song_menu() {
        let (_tmp, mut rt, _) = two_real_songs();
        let path = |rt: &Runtime<State>, title: &str| {
            rt.state
                .track(song_id(&rt.state, title))
                .unwrap()
                .path
                .clone()
        };
        let (one, two) = (path(&rt, "one"), path(&rt, "two"));
        let row = format!("t{}", song_id(&rt.state, "two").0);
        let queued = format!("queue-item-q{}", rt.state.queue_uids[1]);
        for (place, item, song) in [
            (row.as_str(), "ctx-show-file", &two),
            (queued.as_str(), "queue-show-file", &two),
            ("np-title", "np-show-file", &one),
        ] {
            right_click(&mut rt, place);
            rt.click(item);
            let requests = rt.take_path_requests();
            assert_eq!(requests.len(), 1, "{item}");
            assert_eq!(&requests[0].path, song, "{item}");
            rt.frame(0.1);
            rt.settle_all();
        }
    }

    /// Whether the next frame is asked for. The position of a playing song only asks every 100 ms.
    fn moving(rt: &Runtime<State>) -> bool {
        rt.next_wake()
            .is_some_and(|wake| wake < Duration::from_millis(16))
    }

    /// Steps frames 16 ms apart until nothing moves, and returns how many were drawn.
    fn frames_until_still(rt: &mut Runtime<State>) -> usize {
        for count in 1..200 {
            rt.frame(0.016);
            if !moving(rt) {
                return count;
            }
        }
        panic!("the window never comes to rest");
    }

    fn open_place(rt: &Runtime<State>) -> (motion::Switcher, Option<motion::Place>) {
        let small = rt.state.layout.get() == ui::LayoutMode::Small;
        (rt.state.switcher(small), rt.state.open_place(small))
    }

    #[test]
    fn switching_views_animates_and_comes_to_rest() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let mut rt = headless_rt(s);
        rt.frame(1.0);
        assert!(!moving(&rt));

        for (tab, view) in [
            ("tab-playlists", View::Playlists),
            ("tab-songs", View::Songs),
        ] {
            rt.click(tab);
            rt.frame(0.016);
            assert_eq!(rt.state.view, view);
            assert!(moving(&rt), "{tab} doesn't move");
            let frames = frames_until_still(&mut rt);
            assert!((30..120).contains(&frames), "{tab} took {frames} frames");
            let (switcher, place) = open_place(&rt);
            assert_eq!(switcher, motion::Switcher::resting(place));
        }

        rt.click("np-play");
        rt.frame(0.016);
        assert!(moving(&rt));
        frames_until_still(&mut rt);
        assert_eq!(rt.state.motion.plane_fold(), 0.0);
    }

    #[test]
    fn nothing_moves_with_reduced_motion() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let mut rt = headless_rt(s);
        rt.set_system_reduced_motion(true);
        rt.invalidate();
        rt.frame(0.1);
        rt.frame(0.1);

        rt.click("tab-artists");
        rt.click("np-play");
        rt.frame(0.016);
        let (switcher, place) = open_place(&rt);
        assert_eq!(switcher, motion::Switcher::resting(place));
        assert_eq!(rt.state.motion.plane_fold(), 0.0);

        let blue = HueChroma {
            hue: 4.5,
            chroma: 0.1,
        };
        let colors = CoverColors {
            main: blue,
            second: None,
        };
        setup_cover_colors(&mut rt.state, 4, colors);
        rt.state.reduced_motion.set(true);
        rt.invalidate();
        rt.frame(0.016);
        let desk = rt.state.tint.look(true).t.desk;
        assert_eq!(desk, theme::tinted(true, full(Some(colors))).desk);
    }

    #[test]
    fn the_playing_print_has_room_in_a_playlist_with_and_without_a_search() {
        let mut s = State::demo();
        scene_playlist(&mut s);
        let pid = PlaylistId(1);
        let uids = s.playlist_entry_uids[&pid].clone();
        let mut rt = headless_rt(s);
        rt.frame(0.1);
        let check = |rt: &Runtime<State>, first: &str, second: &str| {
            let y = |key: &str| rt.find(key).unwrap_or_else(|| panic!("{key} is missing")).1;
            assert_eq!(y("playing-print"), y(first));
            let room = y(second) - y(first) - theme::ROW_HEIGHT / 2.0;
            assert!(room >= ui::cover::PLAYING_PRINT / 2.0, "{room}");
        };
        let item = |i: usize| format!("playlist-entries-item-{}", uids[i]);
        check(&rt, &item(0), &item(1));

        // Every song here has an "a" in its name or its artist's.
        rt.state.search.text = "a".to_owned();
        rt.state.recompute();
        rt.invalidate();
        rt.frame(0.1);
        assert_eq!(rt.state.visible_playlist_entries[..2], [0, 1]);
        check(&rt, "ple1-0", "ple1-1");
    }

    #[test]
    fn the_playing_strip_and_print_follow_the_table() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let id = s.tracks[3].id;
        s.play_from_visible(id);
        let row = s.track_keys[3].clone();
        let mut rt = headless_rt(s);
        rt.set_wheel_glide(false);
        rt.frame(0.1);
        let middles = |rt: &Runtime<State>| {
            let y = |key: &str| rt.find(key).unwrap_or_else(|| panic!("{key} is missing")).1;
            (y(&row), y("playing-strip"), y("playing-print"))
        };
        let (before, strip, print) = middles(&rt);
        assert_eq!(before, strip);
        assert_eq!(before, print);
        rt.wheel(400.0, 400.0, -33.0);
        rt.frame(0.016);
        let (after, strip, print) = middles(&rt);
        assert!(after < before);
        assert_eq!(after, strip);
        assert_eq!(after, print);

        // The print doesn't keep clicks from the row under it.
        rt.state.table.clear_selection();
        rt.click("playing-print");
        assert!(rt.state.table.is_selected(&row));
    }

    fn full(colors: Option<CoverColors>) -> theme::Tints {
        theme::Tints::new(colors, AdaptiveColors::Full)
    }

    #[test]
    fn adaptive_colors_can_be_limited_or_turned_off() {
        let mut s = State::demo();
        scene_cover_colors(&mut s);
        s.settings_page = Some(SettingsPage::Appearance);
        let mut rt = headless_rt(s);
        rt.frame(0.1);
        let colors = |rt: &Runtime<State>| {
            let t = rt.state.tint.look(true).t;
            (t.desk, t.accent)
        };
        let neutral = theme::tokens(true);
        let (desk, accent) = colors(&rt);
        assert_ne!(desk, neutral.desk);
        assert_ne!(accent, neutral.accent);

        for (key, setting, wanted) in [
            (
                "adaptive-colors-accent",
                AdaptiveColors::Accent,
                (neutral.desk, accent),
            ),
            (
                "adaptive-colors-off",
                AdaptiveColors::Off,
                (neutral.desk, neutral.accent),
            ),
            ("adaptive-colors-full", AdaptiveColors::Full, (desk, accent)),
        ] {
            rt.click(key);
            rt.frame(0.016);
            assert_eq!(rt.state.settings.adaptive_colors, setting);
            assert!(moving(&rt), "the colors fade");
            frames_until_still(&mut rt);
            assert_eq!(colors(&rt), wanted, "{key}");
        }
    }

    #[test]
    fn a_playing_song_gets_its_colors_and_loudness_from_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        let music = tmp.path().join("music");
        fs::create_dir_all(&music).unwrap();
        fs::copy(wide_image(), music.join("cover.jpg")).unwrap();
        let tone =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../wrenn-audio/tests/fixtures/tone-3s.ogg");
        let (mut rt, data) = cover_rt(tmp.path(), &[tone], AudioBackendMode::Null, false);
        let id = rt.state.tracks[0].id;
        assert_eq!(rt.state.loudness(), None);
        rt.state.replace_queue(vec![id], 0);
        wait_until(&mut rt, Duration::from_secs(10), |s| s.loudness().is_some());

        let paths = DataPaths::from_data_dir(&data);
        let cover = rt.state.tracks[0]
            .cover
            .clone()
            .expect("cover.jpg is its cover");
        let colors = wrenn_core::cover_colors(&paths.cover_path(&cover));
        assert!(colors.is_some(), "the test image has colors");
        let wanted = theme::tinted(true, full(colors)).accent;
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            s.tint.look(true).t.accent == wanted
        });

        // The next start reads it from the library.
        let measured = rt.state.loudness().unwrap().to_vec();
        assert_eq!(measured.len(), wrenn_audio::LOUDNESS_PARTS);
        rt.state.flush_on_quit();
        let lib = Library::open(&paths.db_path).unwrap();
        assert_eq!(lib.loudness(id).unwrap(), Some(measured));
    }

    #[test]
    fn an_artist_shows_the_cover_of_one_of_their_songs() {
        let mut s = State::demo();
        let name = s.tracks[1].artist.clone();
        let songs: Vec<usize> = (0..s.tracks.len())
            .filter(|&i| s.tracks[i].artist == name)
            .collect();
        let shown = |s: &State| s.cover_song_of_artist(&name).map(|tr| tr.id);
        assert_eq!(shown(&s), Some(s.tracks[songs[0]].id));
        s.tracks[songs[2]].cover = Some(CoverId("abc".to_owned()));
        assert_eq!(shown(&s), Some(s.tracks[songs[2]].id));
        assert!(s.cover_song_of_artist("Nobody").is_none());
    }

    /// A song in the middle of a queue of eight, in a window of this size.
    fn playing_in_queue(size: (f32, f32)) -> Runtime<State> {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let songs = s.tracks[..8].iter().map(|tr| tr.id).collect();
        s.replace_queue(songs, 3);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(s)
            .on_key_capture(on_key)
            .headless_runtime(size, env);
        rt.frame(0.1);
        rt.settle_all();
        rt
    }

    fn press(rt: &mut Runtime<State>, k: Key) {
        rt.key(key(k));
        rt.frame(0.016);
    }

    #[test]
    fn the_cover_opens_the_big_view_and_closes_it() {
        for size in [(1280.0, 800.0), (420.0, 620.0)] {
            let mut rt = playing_in_queue(size);
            let home = rt.find("np-cover").unwrap();
            rt.click("np-cover");
            rt.frame(0.016);
            assert!(rt.state.focus.open && moving(&rt), "{size:?}");
            let frames = frames_until_still(&mut rt);
            assert!((20..60).contains(&frames), "{frames} frames");
            assert!(rt.state.focus.covers_window());
            let (x, y) = rt.find("focus-cover").unwrap();
            assert!((x - size.0 / 2.0).abs() < 1.0, "{x} is not the middle");
            assert!(y < size.1 / 2.0);
            for control in ["np-play", "np-seek", "np-volume"] {
                let path = format!("focus-controls/{control}");
                let found = rt.find(&path).or_else(|| rt.find(control));
                assert!(found.is_some_and(|(_, y)| y < size.1), "{control}");
            }

            rt.click("focus-cover");
            rt.frame(0.016);
            assert!(!rt.state.focus.open);
            frames_until_still(&mut rt);
            rt.settle_all();
            assert!(!rt.state.focus.is_visible());
            assert!(rt.find("focus-cover").is_none());
            assert_eq!(rt.find("np-cover"), Some(home));
        }
    }

    #[test]
    fn the_cover_of_the_tucked_strip_still_expands_it() {
        for size in [(900.0, 600.0), (1280.0, 800.0)] {
            let mut rt = playing_in_queue(size);
            rt.state.settings.player_open = settings::PlayerOpen {
                wide: false,
                narrow: false,
            };
            rt.frame(0.3);
            rt.settle_all();
            rt.frame(0.016);
            rt.click("np-cover");
            rt.frame(0.016);
            assert!(rt.state.player_open(), "{size:?}");
            assert!(!rt.state.focus.open);
            rt.settle_all();
            rt.click("np-cover");
            rt.frame(0.016);
            assert!(rt.state.focus.open);
        }
    }

    #[test]
    fn wide_and_narrow_windows_remember_their_own_player() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        let open = |rt: &Runtime<State>| {
            let settings::PlayerOpen { wide, narrow } = rt.state.settings.player_open;
            (wide, narrow)
        };
        let resize = |rt: &mut Runtime<State>, size| {
            rt.set_viewport(size, 1.0);
            rt.frame(0.016);
            rt.settle_all();
            rt.frame(0.3);
        };
        assert_eq!(open(&rt), (true, false));
        let time = rt.find("header/time").unwrap().0;

        // The corner tucks it away, and the songs take its room.
        rt.click("rail-toggle");
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.3);
        assert_eq!(open(&rt), (false, false));
        assert!(rt.find("rail-tucked").is_some() && rt.find("np-volume-row").is_none());
        let gained = rt.find("header/time").unwrap().0 - time;
        assert!((gained - 284.0).abs() < 1.0, "{gained}");

        resize(&mut rt, (900.0, 600.0));
        press(&mut rt, Key::Command('e'));
        assert_eq!(open(&rt), (false, true));

        // A small window has nothing to tuck away.
        resize(&mut rt, (420.0, 620.0));
        press(&mut rt, Key::Command('e'));
        assert_eq!(open(&rt), (false, true));

        resize(&mut rt, (1280.0, 800.0));
        assert!(rt.find("rail-tucked").is_some());
        press(&mut rt, Key::Command('e'));
        assert_eq!(open(&rt), (true, true));
        rt.settle_all();
        rt.frame(0.3);
        assert!(rt.find("np-volume-row").is_some());
        assert_eq!(rt.find("header/time").unwrap().0, time);
    }

    #[test]
    fn the_player_stays_at_the_edge_while_the_window_is_resized() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        let from_edge = |rt: &Runtime<State>, w: f32| w - rt.find("rail-toggle").unwrap().0;
        for open in [true, false] {
            if !open {
                press(&mut rt, Key::Command('e'));
                rt.settle_all();
                rt.frame(0.3);
            }
            let before = from_edge(&rt, 1280.0);
            for w in [1300.0, 1340.0, 1280.0] {
                rt.set_viewport((w, 800.0), 1.0);
                rt.frame(0.016);
                let now = from_edge(&rt, w);
                assert!(
                    (now - before).abs() < 1.0,
                    "{open} {w}: {now}, not {before}"
                );
            }
        }
    }

    #[test]
    fn the_player_opens_as_it_was_left() {
        let tmp = tempfile::tempdir().unwrap();
        let songs = [cover_song("song.flac")];
        let (mut rt, data) = cover_rt(tmp.path(), &songs, AudioBackendMode::Disabled, false);
        press(&mut rt, Key::Command('e'));
        assert!(!rt.state.player_open());
        let db = DataPaths::from_data_dir(&data).db_path;
        wait_until(&mut rt, Duration::from_secs(5), move |_| {
            !settings::Settings::peek(&db).player_open.wide
        });
    }

    #[test]
    fn keys_work_in_the_big_view_and_escape_closes_it() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        rt.click("np-cover");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        let playing = rt.state.playing;
        press(&mut rt, Key::Text(" ".to_owned()));
        assert_eq!(rt.state.playing, !playing);
        press(&mut rt, Key::Command('f'));
        assert!(rt.state.focus.open);

        // Escape closes the cover's menu first.
        let (x, y) = rt.find("focus-cover").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.cover_menu.is_some());
        rt.settle_all();
        press(&mut rt, Key::Escape);
        assert!(rt.state.cover_menu.is_none() && rt.state.focus.open);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.focus.open);
    }

    #[test]
    fn an_image_can_be_dropped_on_the_big_cover() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        rt.click("np-cover");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        rt.drop_files(vec![wide_image()], rt.find("focus-cover"));
        for _ in 0..3 {
            rt.frame(0.02);
        }
        let dialog = rt.state.cover_dialog.as_ref().map(CoverDialog::track_id);
        assert_eq!(dialog, rt.state.current_track);
    }

    #[test]
    fn full_screen_ends_where_it_started() {
        let window = (1280.0, 800.0);
        // What the desktop does with a request to go full screen or come back.
        let answer = |rt: &mut Runtime<State>, full| {
            rt.set_full_screen(full);
            rt.invalidate();
            rt.frame(0.016);
            rt.frame(0.016);
        };

        // From the list, F11 opens the big view too, and closes it again.
        let mut rt = playing_in_queue(window);
        press(&mut rt, Key::Function(11));
        assert!(rt.state.focus.open);
        answer(&mut rt, true);
        press(&mut rt, Key::Function(11));
        assert!(rt.state.focus.open, "it waits for the window");
        answer(&mut rt, false);
        assert!(!rt.state.focus.open);

        // From the big view, F11 only switches the screen, and Escape closes everything.
        let mut rt = playing_in_queue(window);
        rt.click("np-cover");
        rt.frame(0.016);
        press(&mut rt, Key::Function(11));
        answer(&mut rt, true);
        press(&mut rt, Key::Function(11));
        answer(&mut rt, false);
        assert!(rt.state.focus.open);
        frames_until_still(&mut rt);
        rt.click("focus-full-screen");
        answer(&mut rt, true);
        // The sheets keep the size they come back to.
        assert_eq!(rt.state.focus.desk_size((1920.0, 1080.0)), window);
        press(&mut rt, Key::Escape);
        assert!(rt.state.focus.open);
        answer(&mut rt, false);
        assert!(!rt.state.focus.open);

        // A desktop that never answers can't keep it open.
        let mut rt = playing_in_queue(window);
        press(&mut rt, Key::Function(11));
        answer(&mut rt, true);
        press(&mut rt, Key::Escape);
        rt.frame(1.0);
        rt.frame(0.016);
        assert!(!rt.state.focus.open);
    }

    /// Steps frames 50 ms apart, as the pointer rests.
    fn wait(rt: &mut Runtime<State>, seconds: f64) {
        for _ in 0..(seconds / 0.05).round() as usize {
            rt.frame(0.05);
        }
    }

    /// The big view, just after the pointer moved.
    fn big_view_rt() -> Runtime<State> {
        let mut rt = playing_in_queue((1280.0, 800.0));
        rt.click("np-cover");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        rt.pointer_move(600.0, 300.0);
        rt.frame(0.016);
        rt
    }

    #[test]
    fn only_the_corner_and_the_pointer_fade_while_the_pointer_rests() {
        let mut rt = big_view_rt();
        // Also while the song is paused.
        rt.state.playing = false;
        wait(&mut rt, 2.5);
        assert!(!rt.state.focus.quiet);
        wait(&mut rt, 1.6);
        assert!(rt.state.focus.quiet);
        assert_eq!(rt.state.focus.hush(), 1.0);
        assert_eq!((rt.state.focus.fade(), rt.state.focus.grow()), (0.0, 0.0));
        assert!(rt.find("focus-close").is_none());
        assert!(rt.state.focus.hides_pointer());

        // The controls can still be clicked without moving the pointer first.
        let (x, y) = rt.find("focus-controls/np-controls/np-next").unwrap();
        let song = rt.state.current_track;
        rt.pointer_move(x, y);
        wait(&mut rt, 4.0);
        assert!(rt.state.focus.quiet);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_ne!(rt.state.current_track, song);

        rt.pointer_move(620.0, 320.0);
        rt.frame(0.016);
        assert!(!rt.state.focus.quiet);
        assert!(!rt.state.focus.hides_pointer());
        wait(&mut rt, 0.5);
        assert_eq!(rt.state.focus.hush(), 0.0);

        // Closing it brings the pointer back too.
        wait(&mut rt, 4.0);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.focus.open);
        assert!(!rt.state.focus.hides_pointer());
    }

    #[test]
    fn the_controls_dim_or_hide_when_they_are_set_to() {
        let mut rt = big_view_rt();
        let size = |rt: &Runtime<State>| rt.find("focus-names").unwrap().1;
        let before = size(&rt);
        for (controls, fade) in [(IdleControls::Dim, 0.65), (IdleControls::Hide, 1.0)] {
            rt.state.settings.big_view.idle_controls = controls;
            wait(&mut rt, 4.0);
            assert!(rt.state.focus.quiet);
            assert_eq!(rt.state.focus.fade(), fade);
            let hidden = controls == IdleControls::Hide;
            assert_eq!(rt.find("focus-controls").is_none(), hidden);
            assert_eq!(size(&rt) > before, hidden, "the cover grows");
            if hidden {
                // What can't be seen can't be clicked: the first click only brings it back.
                let (x, y) = rt.find("focus-cover").unwrap();
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.016);
                assert!(rt.state.focus.open);
            } else {
                rt.pointer_move(650.0, 300.0);
            }
            wait(&mut rt, 0.5);
            assert_eq!(rt.state.focus.fade(), 0.0);
        }
    }

    #[test]
    fn the_list_of_options_shows_what_it_changes_at_once() {
        let mut rt = big_view_rt();
        rt.click("focus-options");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        rt.settle_all();
        let click = |rt: &mut Runtime<State>, key: &str| {
            rt.click(key);
            rt.frame(0.016);
            frames_until_still(rt);
        };
        click(&mut rt, "focus-idle-controls-2");
        assert_eq!(rt.state.settings.big_view.idle_controls, IdleControls::Hide);
        assert_eq!(rt.state.focus.fade(), 1.0);
        click(&mut rt, "focus-idle-controls-1");
        assert_eq!(rt.state.focus.fade(), 0.65);

        // Neither the pointer nor the time changes that while the list is open.
        rt.pointer_move(1100.0, 200.0);
        wait(&mut rt, 4.0);
        assert!(!rt.state.focus.quiet);
        assert_eq!(rt.state.focus.fade(), 0.65);

        click(&mut rt, "focus-show-pile-1");
        assert_eq!(rt.state.focus.bare(), 1.0);
        assert!(rt.find("focus-cover-4").is_none());
        click(&mut rt, "focus-idle-wait-1");
        assert_eq!(rt.state.settings.big_view.idle_wait, 5);

        // Escape closes only the list. Then the controls come back, and the wait starts.
        press(&mut rt, Key::Escape);
        assert!(rt.state.focus.open && !rt.state.focus.options_open);
        wait(&mut rt, 4.5);
        assert_eq!(rt.state.focus.fade(), 0.0);
        wait(&mut rt, 1.5);
        assert_eq!(rt.state.focus.fade(), 0.65);

        // Without a pile, the covers can still be spread out.
        rt.pointer_move(620.0, 320.0);
        rt.frame(0.016);
        wait(&mut rt, 0.5);
        click(&mut rt, "focus-fan");
        assert!(rt.find("focus-cover-4").is_some());
    }

    #[test]
    fn a_click_beside_the_list_of_options_only_closes_it() {
        let mut rt = big_view_rt();
        rt.click("focus-options");
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        assert!(rt.find("focus-options-list").is_some());
        let (x, y) = rt.find("focus-cover").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert!(!rt.state.focus.options_open);
        assert!(rt.state.focus.open);
    }

    /// The choices in an open Settings page, and how wide each one's label is.
    fn settings_labels(rt: &mut Runtime<State>, width: f32) -> Vec<(String, f32)> {
        rt.set_viewport((width, 800.0), 1.0);
        rt.frame(0.1);
        rt.settle_all();
        // The layout follows the new width a frame later.
        rt.invalidate();
        rt.frame(0.1);
        rt.settle_all();
        let elements = rt.elements();
        elements
            .iter()
            .filter(|e| e.role == "radio")
            .map(|radio| {
                let inside = format!("{}/", radio.path);
                let label = elements
                    .iter()
                    .find(|e| e.text.is_some() && e.path.starts_with(&inside))
                    .expect("a choice has a label");
                (radio.key.clone().unwrap_or_default(), label.rect[2])
            })
            .collect()
    }

    #[test]
    fn settings_choices_read_whole_at_every_width() {
        let mut rt = playing_in_queue((1600.0, 800.0));
        rt.state.settings.player_open.narrow = true;
        for page in [
            SettingsPage::Appearance,
            SettingsPage::Playback,
            SettingsPage::BigView,
            SettingsPage::Covers,
        ] {
            rt.state.show_settings_page(page);
            rt.invalidate();
            let whole = settings_labels(&mut rt, 1600.0);
            assert!(!whole.is_empty());
            // The smallest window, both ends of the narrow layout, and both sides of where the
            // section list loses its names and where the controls go beside their text.
            for width in [
                380, 420, 560, 679, 680, 700, 740, 760, 780, 800, 820, 860, 900, 1000, 1079,
            ] {
                let labels = settings_labels(&mut rt, width as f32);
                assert_eq!(labels.len(), whole.len());
                for ((key, w), (_, whole_w)) in labels.iter().zip(&whole) {
                    assert!(
                        w + 0.5 >= *whole_w,
                        "{key} is cut at {width}: {w} of {whole_w}"
                    );
                }
            }
        }
    }

    #[test]
    fn settings_has_the_options_of_the_big_view() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        rt.state.show_settings_page(SettingsPage::BigView);
        rt.invalidate();
        rt.frame(0.016);
        rt.settle_all();
        rt.click("settings-open-in-1");
        rt.frame(0.016);
        rt.click("settings-keep-awake-0");
        rt.frame(0.016);
        rt.click("settings-show-pile-1");
        rt.frame(0.016);
        let set = rt.state.settings.big_view;
        assert!(set.open_full_screen && set.keep_awake && !set.show_pile);
        assert!(!rt.state.focus.keeps_awake(), "the big view isn't open");

        // A click on the cover asks for the whole screen, and the screen stays on while it plays.
        rt.state.playing = true;
        rt.click("np-cover");
        rt.frame(0.016);
        rt.set_full_screen(true);
        rt.invalidate();
        rt.frame(0.016);
        rt.frame(0.016);
        assert!(rt.state.focus.keeps_awake());
        assert_eq!(rt.state.focus.desk_size((1920.0, 1080.0)), (1280.0, 800.0));
        rt.state.playing = false;
        rt.frame(0.1);
        assert!(!rt.state.focus.keeps_awake());
        press(&mut rt, Key::Escape);
        assert!(rt.state.focus.open, "it waits for the window");
        rt.set_full_screen(false);
        rt.invalidate();
        rt.frame(0.016);
        rt.frame(0.016);
        assert!(!rt.state.focus.open);
    }

    #[test]
    fn a_cover_of_the_fan_plays_its_song() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        let queue = rt.state.queue.items().to_vec();
        rt.click("np-cover");
        rt.frame(0.016);
        frames_until_still(&mut rt);

        // On the pile, a click on the covers under the playing one spreads them out.
        rt.click("focus-fan");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        assert!(rt.state.focus.fanned);
        let middle = rt.find("focus-cover").unwrap().0;
        assert!(rt.find("focus-cover-2").unwrap().0 < middle);
        assert!(rt.find("focus-cover-4").unwrap().0 > middle);

        rt.click("focus-cover-5");
        rt.frame(0.016);
        assert_eq!(rt.state.current_track, Some(queue[5]));
        assert_eq!(rt.state.queue.items(), queue, "the queue stays as it was");
        frames_until_still(&mut rt);
        assert_eq!(rt.find("focus-cover").unwrap().0, middle);
        assert!(rt.find("focus-cover-4").unwrap().0 < middle);
    }

    #[test]
    fn the_big_view_opens_at_once_with_reduced_motion() {
        let mut rt = playing_in_queue((1280.0, 800.0));
        rt.set_system_reduced_motion(true);
        rt.invalidate();
        rt.frame(0.016);
        rt.frame(0.016);
        rt.click("np-cover");
        rt.frame(0.016);
        assert!(rt.state.focus.covers_window() && !moving(&rt));
    }

    #[test]
    fn the_list_is_where_it_was_after_the_big_view() {
        let mut rt = playing_in_queue((1280.0, 420.0));
        rt.set_wheel_glide(false);
        rt.wheel(400.0, 300.0, -99.0);
        rt.frame(0.016);
        rt.settle_all();
        let row = rt.state.track_keys[5].clone();
        let before = rt.find(&row).unwrap();
        rt.click("np-cover");
        rt.frame(0.016);
        frames_until_still(&mut rt);
        rt.frame(0.016);
        press(&mut rt, Key::Escape);
        frames_until_still(&mut rt);
        rt.settle_all();
        assert_eq!(rt.find(&row), Some(before));
    }

    #[test]
    fn the_title_finds_the_playing_song() {
        for size in [(1280.0, 420.0), (420.0, 620.0)] {
            let mut rt = playing_in_queue(size);
            let last = rt.state.visible_tracks[rt.state.visible_tracks.len() - 1];
            let (id, row) = (rt.state.tracks[last].id, rt.state.track_keys[last].clone());
            rt.state.replace_queue(vec![id], 0);
            rt.state.search.text = "zzzz".to_owned();
            rt.state.recompute();
            rt.invalidate();
            rt.frame(0.1);
            rt.settle_all();
            assert!(rt.find(&row).is_none());
            rt.click("np-title");
            rt.frame(0.016);
            rt.settle_all();
            rt.frame(0.016);
            assert!(rt.state.search.text.is_empty(), "the search hid it");
            assert!(rt.find(&row).is_some(), "{size:?}");
        }
    }

    #[test]
    fn the_title_finds_the_song_in_the_open_playlist() {
        let mut s = State::demo();
        scene_playlist(&mut s);
        let entries = &s.playlist_entries[&PlaylistId(1)];
        let id = entries.last().unwrap().track_id.unwrap();
        let first = entries.iter().position(|e| e.track_id == Some(id)).unwrap();
        let uid = s.playlist_entry_uids[&PlaylistId(1)][first].clone();
        s.replace_queue(vec![id], 0);
        let mut rt = headless_rt(s);
        rt.settle_all();
        rt.click("np-title");
        rt.frame(0.016);
        rt.settle_all();
        assert_eq!(rt.state.view, View::Playlist(PlaylistId(1)));
        assert!(rt.find(&format!("playlist-entries-item-{uid}")).is_some());
    }

    #[test]
    fn the_big_view_shows_the_picture_in_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let music = tmp.path().join("music");
        fs::create_dir_all(&music).unwrap();
        fs::copy(wide_image(), music.join("cover.jpg")).unwrap();
        let songs = [cover_song("song.flac")];
        let (mut rt, _) = cover_rt(tmp.path(), &songs, AudioBackendMode::Disabled, false);
        let song = rt.state.tracks[0].clone();
        let cover = song.cover.expect("cover.jpg is its cover");
        rt.state.replace_queue(vec![song.id], 0);
        rt.frame(0.1);
        rt.settle_all();
        rt.click("np-cover");
        let shown = cover.clone();
        wait_until(&mut rt, Duration::from_secs(5), move |s| {
            s.focus.picture(&shown).is_some()
        });

        // Its shadow keeps the picture's shape, although a window that rests drops the thumbnail.
        let shadows = |rt: &Runtime<State>| -> Vec<[f32; 4]> {
            let shadow = Some(rune::render::Kind::Shadow);
            let drawn = rt.instances.iter().filter(|i| i.kind() == shadow);
            drawn.map(|i| i.rect).collect()
        };
        frames_until_still(&mut rt);
        rt.settle_all();
        let before = shadows(&rt);
        assert!(before.iter().any(|[_, _, w, h]| *w > 300.0 && w > h));
        rt.state.trim_cover_cache();
        rt.frame(0.016);
        assert_eq!(shadows(&rt), before);

        // It is large, so it isn't kept longer than needed.
        rt.key(key(Key::Escape));
        wait_until(&mut rt, Duration::from_secs(5), |s| !s.focus.is_visible());
        rt.frame(0.016);
        assert!(rt.state.focus.picture(&cover).is_none());
    }

    #[test]
    fn the_folded_corner_lifts_under_the_pointer_and_toggles_the_rail() {
        let mut rt = playing_in_queue((900.0, 600.0));
        for expanded in [true, false] {
            let (x, y) = rt.find("rail-toggle").unwrap();
            rt.pointer_move(x, y);
            rt.frame(0.016);
            assert!(rt.state.corner_hovered && moving(&rt));
            let frames = frames_until_still(&mut rt);
            assert!(frames < 20, "{frames} frames");
            assert_eq!(rt.state.motion.corner_lift(), 1.0);

            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.016);
            assert_eq!(rt.state.settings.player_open.narrow, expanded);
            assert_eq!(rt.state.motion.corner_lift(), 0.0);
            rt.settle_all();
            rt.frame(0.016);
            // The corner is on the other side now, away from the pointer.
            assert!(!rt.state.corner_hovered);
            assert!((rt.find("rail-toggle").unwrap().0 - x).abs() > 30.0);
        }

        // It doesn't stay lifted when it goes away under the pointer.
        let (x, y) = rt.find("rail-toggle").unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.016);
        assert!(rt.state.corner_hovered);
        rt.set_viewport((1280.0, 800.0), 1.0);
        rt.settle_all();
        rt.frame(0.016);
        rt.frame(0.016);
        assert!(!rt.state.corner_hovered);
    }
}
