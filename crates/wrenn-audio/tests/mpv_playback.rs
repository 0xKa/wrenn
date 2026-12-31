use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent};

const TIMEOUT: Duration = Duration::from_secs(15);

fn core_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../wrenn-core/tests/fixtures")
        .join(rel)
}

fn audio_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

fn headless_player() -> (MpvPlayer, Receiver<PlayerEvent>) {
    let (tx, rx) = mpsc::channel();
    let config = MpvConfig {
        audio_output: Some("null".to_owned()),
        ..MpvConfig::default()
    };
    let player = MpvPlayer::new(
        config,
        Box::new(move |event| {
            let _ = tx.send(event);
        }),
    )
    .expect("create headless MpvPlayer");
    (player, rx)
}

fn wait_for<F>(rx: &Receiver<PlayerEvent>, timeout: Duration, mut pred: F) -> Vec<PlayerEvent>
where
    F: FnMut(&PlayerEvent) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for expected event; received so far: {seen:#?}"
        );
        match rx.recv_timeout(remaining) {
            Ok(ev) => {
                let matched = pred(&ev);
                seen.push(ev);
                if matched {
                    return seen;
                }
            }
            Err(err) => {
                panic!("channel error ({err}) while waiting for event; received so far: {seen:#?}");
            }
        }
    }
}

#[test]
fn player_trait_is_object_safe_and_send() {
    let (player, _rx) = headless_player();
    let boxed: Box<dyn Player> = Box::new(player);
    fn assert_send<T: Send>(_: &T) {}
    assert_send(&boxed);
}

#[test]
fn load_plays_to_ended_with_sane_duration() {
    let (player, rx) = headless_player();
    // 1. FLAC fixture with embedded cover PNG exercises `vid=no` + `audio-display=no`. Start
    //    paused so a 300 ms file cannot race to EOF before `duration` is read under heavy CPU
    //    load (`nice -n 19`), then resume and verify playback reaches `Ended`.
    let flac = core_fixture("tagged/01-sunrise.flac");
    assert!(flac.exists(), "fixture missing: {}", flac.display());

    player.load(&flac, true, 1, 100);
    let loaded_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Paused { generation: 1 })
    });
    let flac_loaded_idx = loaded_events
        .iter()
        .position(|ev| match ev {
            PlayerEvent::Loaded {
                generation: 1,
                path,
                duration_ms,
            } => path == &flac && (200..=500).contains(duration_ms),
            _ => false,
        })
        .unwrap_or_else(|| {
            panic!("expected Loaded(gen 1) with ~300 ms duration, got: {loaded_events:#?}")
        });
    let paused_idx = loaded_events
        .iter()
        .position(|ev| matches!(ev, PlayerEvent::Paused { generation: 1 }))
        .unwrap();
    assert!(
        flac_loaded_idx < paused_idx,
        "Loaded should precede Paused; events: {loaded_events:#?}"
    );

    player.play();
    let flac_tail = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 1 })
    });
    assert!(
        flac_tail
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Playing { generation: 1 })),
        "expected Playing(gen 1) after play(), got: {flac_tail:#?}"
    );
    assert!(
        !loaded_events
            .iter()
            .chain(flac_tail.iter())
            .any(|ev| matches!(ev, PlayerEvent::Error { .. })),
        "unexpected Error event"
    );

    // 2. Direct unpaused load on a 3 s fixture (ample headroom against scheduling stalls),
    //    seeking near the end once Playing arrives so the test stays fast.
    let tone = audio_fixture("tone-3s.ogg");
    player.load(&tone, false, 2, 100);
    let start_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 2 })
    });
    let loaded_idx = start_events
        .iter()
        .position(|ev| match ev {
            PlayerEvent::Loaded {
                generation: 2,
                path,
                duration_ms,
            } => path == &tone && (2_800..=3_200).contains(duration_ms),
            _ => false,
        })
        .unwrap_or_else(|| {
            panic!("expected Loaded(gen 2) with ~3000 ms duration, got: {start_events:#?}")
        });
    let playing_idx = start_events
        .iter()
        .position(|ev| matches!(ev, PlayerEvent::Playing { generation: 2 }))
        .unwrap();
    assert!(
        loaded_idx < playing_idx,
        "Loaded should precede Playing; events: {start_events:#?}"
    );

    player.seek(2_800);
    let end_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        !start_events
            .iter()
            .chain(end_events.iter())
            .any(|ev| matches!(ev, PlayerEvent::Error { .. })),
        "unexpected Error event"
    );
}

#[test]
fn set_next_advances_gaplessly_then_ends() {
    let (player, rx) = headless_player();
    let track_a = core_fixture("tagged/01-sunrise.flac");
    // Track B must be long enough for the test to queue track C after `TrackAdvanced` arrives.
    // With a 300 ms fixture, the null audio output's buffer and gapless decode-ahead can finish B
    // before `set_next(C)` reaches the player on a busy machine, which correctly ends playback.
    let track_b = audio_fixture("tone-3s.ogg");
    let track_c = core_fixture("untagged/plain-tone.wav");

    player.load(&track_a, false, 1, 100);
    player.set_next(Some((&track_b, 100)));

    let first_leg = wait_for(&rx, TIMEOUT, |ev| {
        matches!(
            ev,
            PlayerEvent::TrackAdvanced { generation: 1, path } if path == &track_b
        )
    });
    assert!(
        !first_leg
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Ended { .. })),
        "Ended must not fire before gapless advance: {first_leg:#?}"
    );

    // Queue a third track once mpv advances to track B.
    player.set_next(Some((&track_c, 100)));

    let rest = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 1 })
    });
    assert!(
        rest.iter().any(|ev| matches!(
            ev,
            PlayerEvent::TrackAdvanced { generation: 1, path } if path == &track_c
        )),
        "expected TrackAdvanced to track C, got: {rest:#?}"
    );
    assert!(
        rest.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 1, path, .. } if path == &track_b
        )),
        "expected Loaded for track B, got: {rest:#?}"
    );
    assert!(
        rest.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 1, path, .. } if path == &track_c
        )),
        "expected Loaded for track C, got: {rest:#?}"
    );
}

#[test]
fn set_next_can_repeat_same_file_gaplessly() {
    let (player, rx) = headless_player();
    let track = core_fixture("untagged/plain-tone.wav");

    player.load(&track, false, 1, 100);
    player.set_next(Some((&track, 100)));

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 1 })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::TrackAdvanced { generation: 1, path } if path == &track
        )),
        "expected TrackAdvanced for repeated track, got: {events:#?}"
    );
    let loaded_count = events
        .iter()
        .filter(
            |ev| matches!(ev, PlayerEvent::Loaded { generation: 1, path, .. } if path == &track),
        )
        .count();
    assert_eq!(
        loaded_count, 2,
        "expected Loaded twice for repeated track, got: {events:#?}"
    );
}

#[test]
fn set_next_none_clears_preloaded_track() {
    let (player, rx) = headless_player();
    let track_a = audio_fixture("tone-3s.ogg");
    let track_b = core_fixture("untagged/plain-tone.wav");

    player.load(&track_a, false, 1, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.set_next(Some((&track_b, 100)));
    player.set_next(None);
    // Seek near the end so the test finishes quickly.
    player.seek(2_750);

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 1 })
    });
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::TrackAdvanced { .. })),
        "cleared next track must not play: {events:#?}"
    );
}

#[test]
fn set_next_replaces_previous_next_track() {
    let (player, rx) = headless_player();
    let track_a = audio_fixture("tone-3s.ogg");
    let track_b = core_fixture("tagged/02-cafe.mp3");
    let track_c = core_fixture("untagged/plain-tone.wav");

    player.load(&track_a, false, 1, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.set_next(Some((&track_b, 100)));
    player.set_next(Some((&track_c, 100)));
    player.seek(2_750);

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 1 })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::TrackAdvanced { generation: 1, path } if path == &track_c
        )),
        "expected TrackAdvanced to replacement track C, got: {events:#?}"
    );
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::TrackAdvanced { path, .. } if path == &track_b
        )),
        "replaced track B must not play: {events:#?}"
    );
}

#[test]
fn load_replaces_active_track_and_preloaded_next() {
    let (player, rx) = headless_player();
    let track_a = audio_fixture("tone-3s.ogg");
    let track_b = core_fixture("untagged/plain-tone.wav");
    let track_c = core_fixture("tagged/02-cafe.mp3");

    player.load(&track_a, false, 1, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });
    player.set_next(Some((&track_c, 100)));

    // Loading track B must interrupt A and discard preloaded C without emitting Ended for A.
    player.load(&track_b, false, 2, 100);
    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 2, path, .. } if path == &track_b
        )),
        "expected Loaded(gen 2) for track B, got: {events:#?}"
    );
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::TrackAdvanced { .. })),
        "discarded track C must not play: {events:#?}"
    );
}

#[test]
fn corrupt_preloaded_next_emits_error_without_track_advanced() {
    let (player, rx) = headless_player();
    let valid = core_fixture("untagged/plain-tone.wav");
    let corrupt = core_fixture("broken/corrupt.mp3");

    player.load(&valid, false, 1, 100);
    player.set_next(Some((&corrupt, 100)));

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Error { generation: 1, .. })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Error {
                generation: 1,
                path,
                next_track: true,
                ..
            } if path == &corrupt
        )),
        "expected Error(next_track: true) for corrupt next track, got: {events:#?}"
    );
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::TrackAdvanced { .. })),
        "corrupt next track must not emit TrackAdvanced: {events:#?}"
    );

    // Player stays usable after a preloaded next track fails.
    player.load(&valid, false, 2, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
}

#[test]
fn failing_load_with_set_next_does_not_auto_advance() {
    let (player, rx) = headless_player();
    let corrupt = core_fixture("broken/corrupt.mp3");
    let valid = core_fixture("untagged/plain-tone.wav");

    player.load(&corrupt, false, 1, 100);
    player.set_next(Some((&valid, 100)));

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Error { generation: 1, .. })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Error {
                generation: 1,
                path,
                next_track: false,
                ..
            } if path == &corrupt
        )),
        "expected Error(next_track: false) for corrupt load, got: {events:#?}"
    );

    // Wait briefly to confirm mpv did NOT auto-advance to `valid` behind the caller's back.
    let deadline = Instant::now() + Duration::from_millis(350);
    let mut stray = Vec::new();
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(rem) {
            Ok(ev) => stray.push(ev),
            Err(_) => break,
        }
    }
    assert!(
        stray.is_empty(),
        "failing load with set_next must not auto-advance or emit stray events: {stray:#?}"
    );

    // Caller explicitly loads `valid` under a new generation and it plays cleanly.
    player.load(&valid, false, 2, 100);
    let recovery = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        recovery.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 2, path, .. } if path == &valid
        )),
        "expected clean recovery on gen 2, got: {recovery:#?}"
    );
}

#[test]
fn seek_before_file_loaded_is_applied_without_error() {
    let (player, rx) = headless_player();
    let tone = audio_fixture("tone-3s.ogg");

    // Issue Load + Seek back-to-back before FileLoaded can arrive (paused).
    player.load(&tone, true, 1, 100);
    player.seek(1_500);

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(
            ev,
            PlayerEvent::Position {
                generation: 1,
                position_ms,
            } if (1_300..=1_750).contains(position_ms)
        )
    });
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Error { .. })),
        "seek before FileLoaded must not emit Error: {events:#?}"
    );
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Loaded { generation: 1, .. })),
        "expected Loaded(gen 1) before deferred seek completed: {events:#?}"
    );

    // Also test unpaused Load + immediate Seek near end -> finishes quickly without Error.
    player.load(&tone, false, 2, 100);
    player.seek(2_600);
    let play_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        !play_events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Error { .. })),
        "unpaused seek before FileLoaded must not emit Error: {play_events:#?}"
    );
}

#[test]
fn back_to_back_loads_fence_events_to_latest_generation() {
    let (player, rx) = headless_player();
    let corrupt = core_fixture("broken/corrupt.mp3");
    let valid = core_fixture("untagged/plain-tone.wav");

    // Load a corrupt file (gen 1) and immediately supersede it with a valid file (gen 2).
    player.load(&corrupt, false, 1, 100);
    player.load(&valid, false, 2, 100);

    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 2, path, .. } if path == &valid
        )),
        "expected Loaded(gen 2) for valid track, got: {events:#?}"
    );
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Error { generation: 2, .. })),
        "gen 1 corrupt error must not leak into gen 2: {events:#?}"
    );
}

#[test]
fn seek_emits_position_near_target_playing_and_paused() {
    let (player, rx) = headless_player();
    let tone = audio_fixture("tone-3s.ogg");
    assert!(tone.exists(), "fixture missing: {}", tone.display());

    // Start paused so we can test paused seek first.
    player.load(&tone, true, 1, 100);
    let loaded_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Paused { generation: 1 })
    });
    assert!(
        loaded_events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 1, duration_ms, .. }
                if (2_800..=3_200).contains(duration_ms)
        )),
        "expected ~3000 ms duration, got: {loaded_events:#?}"
    );

    // Seek while paused.
    player.seek(1_500);
    let paused_seek = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Position { generation: 1, .. })
    });
    let pos_ms = paused_seek
        .iter()
        .rev()
        .find_map(|ev| match ev {
            PlayerEvent::Position {
                generation: 1,
                position_ms,
            } => Some(*position_ms),
            _ => None,
        })
        .unwrap();
    assert!(
        (1_300..=1_750).contains(&pos_ms),
        "expected paused seek Position near 1500 ms, got {pos_ms} ms"
    );

    // Resume and seek while playing.
    player.play();
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.seek(2_200);
    let playing_seek = wait_for(&rx, TIMEOUT, |ev| {
        matches!(
            ev,
            PlayerEvent::Position {
                generation: 1,
                position_ms,
            } if (2_000..=2_550).contains(position_ms)
        )
    });
    assert!(!playing_seek.is_empty());
}

#[test]
fn pause_resume_toggle_and_stop() {
    let (player, rx) = headless_player();
    let tone = audio_fixture("tone-3s.ogg");

    player.load(&tone, false, 1, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.pause();
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Paused { generation: 1 })
    });

    // While paused, playback must not advance to Ended.
    let quiet = rx.recv_timeout(Duration::from_millis(350));
    assert!(
        !matches!(quiet, Ok(PlayerEvent::Ended { .. })),
        "paused track should not end"
    );

    player.toggle();
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.toggle();
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Paused { generation: 1 })
    });

    player.play();
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    player.stop();
    // Stop must not emit Ended; verify player stays usable afterwards.
    let short = core_fixture("untagged/plain-tone.wav");
    player.load(&short, false, 2, 100);
    let events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 2 })
    });
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 2, path, .. } if path == &short
        )),
        "expected Loaded after stop + load, got: {events:#?}"
    );
}

#[test]
fn volume_and_mute_echo_changes() {
    let (player, rx) = headless_player();

    player.set_volume(65);
    wait_for(&rx, TIMEOUT, |ev| matches!(ev, PlayerEvent::Volume(65)));

    // Values above 100 are clamped to 100.
    player.set_volume(150);
    wait_for(&rx, TIMEOUT, |ev| matches!(ev, PlayerEvent::Volume(100)));

    player.set_muted(true);
    wait_for(&rx, TIMEOUT, |ev| matches!(ev, PlayerEvent::Muted(true)));

    player.set_muted(false);
    wait_for(&rx, TIMEOUT, |ev| matches!(ev, PlayerEvent::Muted(false)));
}

#[test]
fn position_updates_are_throttled_while_playing() {
    let (player, rx) = headless_player();
    let tone = audio_fixture("tone-3s.ogg");

    player.load(&tone, false, 1, 100);
    wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Playing { generation: 1 })
    });

    let window = Duration::from_millis(900);
    let start = Instant::now();
    let mut positions = Vec::new();
    while start.elapsed() < window {
        let rem = window.saturating_sub(start.elapsed());
        if rem.is_zero() {
            break;
        }
        match rx.recv_timeout(rem) {
            Ok(PlayerEvent::Position {
                generation: 1,
                position_ms,
            }) => positions.push(position_ms),
            Ok(_) => {}
            Err(_) => break,
        }
    }

    assert!(
        !positions.is_empty(),
        "expected at least one Position event while playing"
    );
    // At ~5/sec max over 0.9 s, we expect at most ~6 events (generous bound for timing jitter).
    assert!(
        positions.len() <= 7,
        "Position events were not throttled (got {} in 900 ms): {positions:?}",
        positions.len()
    );
}

#[test]
fn missing_and_corrupt_files_emit_error_and_player_recovers() {
    let (player, rx) = headless_player();
    let missing = Path::new("/nonexistent/wrenn-audio-test-missing-file.flac");
    let corrupt = core_fixture("broken/corrupt.mp3");
    let valid = core_fixture("untagged/plain-tone.wav");

    player.load(missing, false, 1, 100);
    let missing_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Error { generation: 1, .. })
    });
    assert!(
        missing_events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Error {
                generation: 1,
                path,
                next_track: false,
                message,
            } if path == missing && !message.is_empty()
        )),
        "expected Error for missing file, got: {missing_events:#?}"
    );
    assert!(
        !missing_events
            .iter()
            .any(|ev| matches!(ev, PlayerEvent::Ended { .. })),
        "missing file must not emit Ended: {missing_events:#?}"
    );

    player.load(&corrupt, false, 2, 100);
    let corrupt_events = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Error { generation: 2, .. })
    });
    assert!(
        corrupt_events.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Error {
                generation: 2,
                path,
                next_track: false,
                message,
            } if path == &corrupt && !message.is_empty()
        )),
        "expected Error for corrupt file, got: {corrupt_events:#?}"
    );

    // Player must not get stuck; loading a valid file afterwards must play to Ended.
    player.load(&valid, false, 3, 100);
    let recovery = wait_for(&rx, TIMEOUT, |ev| {
        matches!(ev, PlayerEvent::Ended { generation: 3 })
    });
    assert!(
        recovery.iter().any(|ev| matches!(
            ev,
            PlayerEvent::Loaded { generation: 3, path, .. } if path == &valid
        )),
        "player did not recover after errors: {recovery:#?}"
    );
}

#[test]
fn drop_shuts_down_cleanly_while_playing_and_idle() {
    // Drop while idle.
    {
        let (player, _rx) = headless_player();
        let start = Instant::now();
        drop(player);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "dropping idle player took too long"
        );
    }

    // Drop mid-playback.
    {
        let (player, rx) = headless_player();
        let tone = audio_fixture("tone-3s.ogg");
        player.load(&tone, false, 1, 100);
        wait_for(&rx, TIMEOUT, |ev| {
            matches!(ev, PlayerEvent::Playing { generation: 1 })
        });

        let start = Instant::now();
        drop(player);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "dropping playing player took too long"
        );
    }
}

#[test]
fn shutdown_wakes_blocked_idle_loop_promptly() {
    let (player, _rx) = headless_player();
    // Wait long enough for the event loop to settle into `wait_event(-1.0)`.
    std::thread::sleep(Duration::from_millis(200));

    let start = Instant::now();
    drop(player);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "dropping blocked idle player took too long: {elapsed:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn idle_player_does_not_busy_poll() {
    use std::collections::HashMap;
    use std::fs;

    fn read_wrenn_mpv_switches_by_tid() -> HashMap<String, u64> {
        let mut out = HashMap::new();
        let Ok(tasks) = fs::read_dir("/proc/self/task") else {
            return out;
        };
        for entry in tasks.flatten() {
            let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
                continue;
            };
            if comm.trim() != "wrenn-mpv" {
                continue;
            }
            let Ok(status) = fs::read_to_string(entry.path().join("status")) else {
                continue;
            };
            for line in status.lines() {
                if let Some(val) = line.strip_prefix("voluntary_ctxt_switches:")
                    && let Ok(n) = val.trim().parse::<u64>()
                {
                    let tid = entry.file_name().to_string_lossy().into_owned();
                    out.insert(tid, n);
                    break;
                }
            }
        }
        out
    }

    let (player, _rx) = headless_player();
    // Let initial property-observation events drain so the loop blocks in `wait_event(-1.0)`.
    std::thread::sleep(Duration::from_millis(200));

    let before = read_wrenn_mpv_switches_by_tid();
    assert!(
        !before.is_empty(),
        "expected at least one wrenn-mpv thread in /proc/self/task"
    );
    std::thread::sleep(Duration::from_secs(1));
    let after = read_wrenn_mpv_switches_by_tid();
    drop(player);

    // Parallel tests may run other `wrenn-mpv` threads; our idle thread stays alive across the
    // full 1 s sleep and should show ~0 voluntary context switches.
    let min_delta = before
        .iter()
        .filter_map(|(tid, &b)| after.get(tid).map(|&a| a.saturating_sub(b)))
        .min()
        .expect("idle wrenn-mpv thread should still exist after 1 s sleep");

    assert!(
        min_delta <= 2,
        "idle wrenn-mpv thread woke up {min_delta} times in 1 s (expected ~0 without busy polling)"
    );
}
