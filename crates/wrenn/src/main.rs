#![forbid(unsafe_code)]

mod demo;
mod icons;
mod paths;
mod persistence;
mod state;
mod theme;
mod ui;
mod worker;

use std::path::PathBuf;

use rune::{App, AppSpec, ImageCache, Key, KeyEvent, PointerPress, TextEdit, Tx};
use wrenn_core::{AlbumId, PlaylistId, Repeat};

use paths::{DataPaths, parse_data_dir_arg};
use state::{ScanStatus, State, View};
use worker::{AudioBackendMode, BackendConfig};

/// Provisional application ID reported to Wayland/X11 so KDE Plasma groups Wrenn's window and
/// matches its `.desktop` entry.
pub const APP_ID: &str = "dev.wrenn.Wrenn";

/// A named starting state for headless snapshots, scripts and tests. See docs/ui-verification.md.
pub type Scene = (&'static str, fn(&mut State));

/// Named scenes rendered by `scripts/snaps` and targeted by `--scene`.
pub const SCENES: &[Scene] = &[
    ("library", scene_library),
    ("light", scene_light),
    ("search", scene_search),
    ("artists", scene_artists),
    ("artist", scene_artist),
    ("albums", scene_albums),
    ("album", scene_album),
    ("playlists", scene_playlists),
    ("playlist", scene_playlist),
    ("menu", scene_menu),
    ("empty", scene_empty),
    ("paused", scene_paused),
    ("folders", scene_folders),
    ("scanning", scene_scanning),
];

fn app_spec() -> AppSpec<State> {
    AppSpec::<State> {
        scenes: SCENES,
        min_size: Some((900.0, 600.0)),
        fonts: theme::BUNDLED_FONTS,
        families: theme::FONT_FAMILIES,
        setup: Some(|s, waker| {
            s.cache = Some(ImageCache::new(waker.clone()));
            s.start_backend(waker);
        }),
        poll: Some(poll),
        ..AppSpec::new("Wrenn", (1280.0, 800.0), State::demo, ui::view)
    }
}

fn main() {
    rune::set_app_id(APP_ID);

    let extra = rune::extra_args();
    let explicit_data_dir = parse_data_dir_arg(extra);
    let headless = rune::is_headless();

    App::new_with(app_spec(), move || {
        if let Some(dir) = explicit_data_dir {
            let audio = if headless {
                AudioBackendMode::Null
            } else {
                AudioBackendMode::System
            };
            State::for_backend(BackendConfig {
                paths: DataPaths::from_data_dir(dir),
                audio,
            })
        } else if headless {
            // Headless runs without `--data-dir` stay on deterministic demo data and never touch
            // the user's real data directory or audio device.
            State::demo()
        } else {
            State::for_backend(BackendConfig {
                paths: DataPaths::xdg_default(),
                audio: AudioBackendMode::System,
            })
        }
    })
    .on_key_capture(on_key)
    .on_quit(|s, _| s.flush_on_quit())
    .run();
}

/// Window-wide keyboard shortcuts. Runs before focused controls, so typing keys stay untouched
/// while the search field has focus.
fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let typing = tx.text_focused();
    match &ev.key {
        Key::Command('f') => {
            tx.focus("search", true);
            true
        }
        Key::Text(t) if t == "/" && !typing => {
            tx.focus("search", true);
            true
        }
        Key::Text(t) if t == " " && !typing && !ev.mods.cmd => {
            s.toggle_play();
            true
        }
        _ => false,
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
    }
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

fn scene_albums(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Albums);
}

fn scene_album(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Album(AlbumId(2)));
}

fn scene_playlists(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Playlists);
}

fn scene_playlist(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.set_view(View::Playlist(PlaylistId(1)));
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

fn scene_empty(s: &mut State) {
    *s = State::empty();
}

fn scene_paused(s: &mut State) {
    setup_showcase_playback(s);
    s.dark_override = Some(true);
    s.playing = false;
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

// ---- Headless Runtime Tests ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use rune::{Env, FileDialogKind, Key, KeyEvent, Runtime};
    use wrenn_audio::{Player, PlayerEvent};
    use wrenn_core::{Library, TrackId, scan};

    use super::*;
    use state::PlayerCommand;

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
        fn load(&self, path: &Path, start_paused: bool) {
            self.cmds.lock().unwrap().push(PlayerCommand::Load {
                path: path.to_path_buf(),
                start_paused,
            });
        }
        fn set_next(&self, path: Option<&Path>) {
            self.cmds
                .lock()
                .unwrap()
                .push(PlayerCommand::SetNext(path.map(Path::to_path_buf)));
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
            PlayerCommand::Load { path, start_paused: false } if *path == expected_path
        )));
    }

    #[test]
    fn sort_header_toggles_ascending_and_descending() {
        let mut rt = headless_rt(State::demo());

        let (x, y) = rt
            .find("tracks-col-title")
            .or_else(|| rt.find("title"))
            .expect("table title header should exist");
        let header_pos = if y > 60.0 { (x, y) } else { (220.0, 108.0) };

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
        assert_eq!(
            init_cmds,
            vec![
                PlayerCommand::Load {
                    path: paths[0].clone(),
                    start_paused: false,
                },
                PlayerCommand::SetNext(Some(paths[1].clone())),
            ]
        );

        // Gapless advance from track 0 -> track 1 must advance queue and preload track 2.
        assert!(s.apply_player_event(PlayerEvent::TrackAdvanced {
            path: paths[1].clone(),
        }));
        s.flush_player_commands();
        assert_eq!(s.current_track, Some(ids[1]));
        assert_eq!(s.queue.current_index(), Some(1));
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some(paths[2].clone()))]
        );

        // Gapless advance to last track under Repeat::Off preloads None.
        s.apply_player_event(PlayerEvent::TrackAdvanced {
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
            vec![PlayerCommand::SetNext(Some(paths[0].clone()))]
        );

        // Switching to Repeat::One preloads the current track (track 2) for gapless repeat.
        s.cycle_repeat();
        s.flush_player_commands();
        assert_eq!(s.queue.repeat(), Repeat::One);
        assert_eq!(
            fake.take_commands(),
            vec![PlayerCommand::SetNext(Some(paths[2].clone()))]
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
        s.apply_player_event(PlayerEvent::Error {
            path: t0.path.clone(),
            message: "corrupt".to_owned(),
        });
        s.flush_player_commands();

        assert_eq!(
            s.toast.as_ref().map(|n| n.message.as_str()),
            Some(format!("Couldn't play {}", t0.title).as_str())
        );
        assert_eq!(s.current_track, Some(t1.id));
        let cmds = fake.take_commands();
        assert!(cmds.contains(&PlayerCommand::Load {
            path: t1.path.clone(),
            start_paused: false,
        }));

        // If track 1 also fails, playback stops instead of looping forever.
        s.apply_player_event(PlayerEvent::Error {
            path: t1.path.clone(),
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
            }));
            wait_until(&mut rt, Duration::from_secs(5), |s| {
                !s.loading && s.tracks.len() == 2 && s.scan_progress.is_none()
            });

            let ids: Vec<TrackId> = rt.state.tracks.iter().map(|t| t.id).collect();
            rt.state.replace_queue(ids.clone(), 1);
            rt.state.position_ms = 120;
            rt.state.set_volume(62);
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
        let mut rt2 = headless_rt(State::for_backend(BackendConfig {
            paths,
            audio: AudioBackendMode::Disabled,
        }));
        rt2.state.set_player(Box::new(fake.clone()));
        wait_until(&mut rt2, Duration::from_secs(5), |s| {
            !s.loading && s.tracks.len() == 2 && s.scan_progress.is_none()
        });

        assert_eq!(rt2.state.queue.items(), saved_queue.as_slice());
        assert_eq!(rt2.state.current_track, Some(saved_current));
        assert!(!rt2.state.playing, "restored session must start paused");
        assert_eq!(rt2.state.position_ms, 120);
        assert_eq!(rt2.state.volume, 62);
        assert!(rt2.state.muted);
        assert!(rt2.state.queue.is_shuffled());
        assert_eq!(rt2.state.queue.repeat(), Repeat::All);

        let boot_cmds = fake.take_commands();
        assert!(boot_cmds.contains(&PlayerCommand::SetVolume(62)));
        assert!(boot_cmds.contains(&PlayerCommand::SetMuted(true)));
        assert!(boot_cmds.contains(&PlayerCommand::Load {
            path: saved_path.clone(),
            start_paused: true,
        }));

        // Once libmpv reports Loaded, the deferred Seek to the saved position is issued.
        rt2.state.apply_player_event(PlayerEvent::Loaded {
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
        }));

        // Wait for library load, initial scan, and lazy MpvPlayer initialization.
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.loading && s.tracks.len() == 2 && s.player.is_some() && s.scan_progress.is_none()
        });

        let wav = rt
            .state
            .tracks
            .iter()
            .find(|t| t.path.extension().and_then(|e| e.to_str()) == Some("wav"))
            .expect("plain-tone.wav fixture should be indexed")
            .id;

        rt.state.replace_queue(vec![wav], 0);
        rt.frame(0.1);

        // Wait for real libmpv (ao=null) to play the ~300 ms WAV fixture and emit Ended.
        wait_until(&mut rt, Duration::from_secs(5), |s| {
            !s.playing && s.duration_ms > 0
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
            tracks: s.tracks.clone(),
            albums: s.albums.clone(),
            artists: s.artists.clone(),
            playlists: s.playlists.clone(),
            playlist_entries: s.playlist_entries.clone(),
            folders: vec![PathBuf::from("/music/main")],
        };
        s.refresh_library(snapshot);

        assert_eq!(s.current_track, Some(playing_id));
        assert_eq!(s.queue.items(), queue_before.as_slice());
        assert_eq!(s.queue.current_index(), current_idx_before);
        assert!(s.table.is_selected(&selected_key));
    }
}
