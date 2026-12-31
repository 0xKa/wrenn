//! Checks what is heard when tracks have different levels, by recording mpv's output.
//!
//! mpv records faster than real time and ignores pause, so a track could end before the commands
//! that follow `load` arrive. It therefore records into a pipe, which is emptied at a steady pace.
#![cfg(unix)]

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent};

const TIMEOUT: Duration = Duration::from_secs(15);
const RATE: u32 = 48_000;
const AMPLITUDE: f32 = 0.5;

/// Writes a square wave, so every single sample shows the level it was played at.
fn square_wave(dir: &Path, name: &str, seconds: usize) -> PathBuf {
    let samples: Vec<u8> = (0..seconds * RATE as usize)
        .map(|i| if i / 24 % 2 == 0 { 1.0 } else { -1.0 })
        .flat_map(|sign: f32| ((sign * AMPLITUDE * 32_768.0) as i16).to_le_bytes())
        .collect();
    let len = samples.len() as u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(len.to_le_bytes());
    wav.extend(samples);
    let path = dir.join(name);
    std::fs::write(&path, wav).unwrap();
    path
}

/// Empties the pipe until mpv closes it. A second of sound takes about 60 ms.
fn read_slowly(pipe: PathBuf) -> Vec<u8> {
    let mut pipe = File::open(pipe).unwrap();
    let mut wav = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let len = pipe.read(&mut chunk).unwrap();
        if len == 0 {
            return wav;
        }
        wav.extend(&chunk[..len]);
        thread::sleep(Duration::from_millis(20));
    }
}

/// The loudness of every recorded sample, relative to the file's.
fn loudness(wav: &[u8]) -> Vec<f32> {
    let u16_at = |at: usize| u16::from_le_bytes([wav[at], wav[at + 1]]);
    assert_eq!(&wav[12..16], b"fmt ");
    let (channels, bits) = (u16_at(22), u16_at(34));
    assert_eq!((channels, bits), (1, 32), "the output is mono 32-bit float");
    let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    wav[data..]
        .as_chunks()
        .0
        .iter()
        .map(|sample| f32::from_le_bytes(*sample).abs() / AMPLITUDE)
        .collect()
}

struct Recorder {
    player: MpvPlayer,
    events: Receiver<PlayerEvent>,
    recording: JoinHandle<Vec<u8>>,
}

fn recorder(pipe: PathBuf) -> Recorder {
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let (tx, events) = mpsc::channel();
    let config = MpvConfig {
        record_to: Some(pipe.clone()),
        ..MpvConfig::default()
    };
    let player = MpvPlayer::new(
        config,
        Box::new(move |event| {
            let _ = tx.send(event);
        }),
    )
    .unwrap();
    Recorder {
        player,
        events,
        recording: thread::spawn(move || read_slowly(pipe)),
    }
}

impl Recorder {
    /// What was heard until the end. Checks that nobody but the player's levels changed the output's
    /// own volume.
    ///
    /// The output changes what is already waiting to be heard, so a level set there also reaches
    /// the last moments of the track before. A recording doesn't show that, because nothing waits
    /// in it.
    fn finish(self) -> Vec<f32> {
        loop {
            match self.events.recv_timeout(TIMEOUT).expect("expected event") {
                PlayerEvent::Ended { .. } => break,
                PlayerEvent::Volume(volume) => {
                    assert_eq!(volume, 100, "the output's volume changed");
                }
                _ => {}
            }
        }
        drop(self.player);
        loudness(&self.recording.join().unwrap())
    }
}

/// mpv's volume curve.
fn gain(level: u8) -> f32 {
    (f32::from(level) / 100.0).powi(3)
}

fn assert_level(samples: &[f32], level: u8, what: &str) {
    let wrong = samples
        .iter()
        .filter(|heard| (**heard - gain(level)).abs() > 0.001)
        .count();
    assert_eq!(wrong, 0, "{what}: samples not at level {level}");
}

const SECOND: usize = RATE as usize;
/// The seconds the first track lasts. Long enough for the commands after `load` to arrive.
const LONG: usize = 20;
/// The seconds of the track after a late change. mpv is heard from about every 80 ms, which is more
/// than a second of a recording.
const NEXT: usize = 6;

#[test]
fn each_track_has_its_own_level_from_its_first_to_its_last_sample() {
    let dir = tempfile::tempdir().unwrap();
    let a = square_wave(dir.path(), "a.wav", LONG);
    let b = square_wave(dir.path(), "b.wav", 1);
    thread::scope(|scope| {
        for (from, to) in [(100, 40), (40, 100), (75, 75), (60, 0)] {
            let (a, b, pipe) = (&a, &b, dir.path().join(format!("{from}-{to}")));
            scope.spawn(move || {
                let recorder = recorder(pipe);
                recorder.player.load(a, false, 1, from);
                recorder.player.set_next(Some((b, to)));

                let heard = recorder.finish();
                assert_eq!(heard.len(), (LONG + 1) * SECOND, "no gap and nothing lost");
                let (first, second) = heard.split_at(LONG * SECOND);
                assert_level(first, from, "first track");
                assert_level(second, to, "second track");
            });
        }
    });
}

/// Like `assert_level`, for a level that two gains make up. They take turns, and one is heard later.
fn assert_about(samples: &[f32], level: u8, what: &str) {
    for (i, heard) in samples.iter().enumerate() {
        let off = heard / gain(level);
        assert!((0.9..1.1).contains(&off), "{what}: {off} at sample {i}");
    }
}

#[test]
fn a_changed_level_survives_seeking_and_stays_with_its_track() {
    let dir = tempfile::tempdir().unwrap();
    let a = square_wave(dir.path(), "a.wav", LONG);
    let b = square_wave(dir.path(), "b.wav", NEXT);
    let recorder = recorder(dir.path().join("out"));
    let player = &recorder.player;
    player.load(&a, false, 1, 60);
    player.set_next(Some((&b, 80)));
    // A quick drag. Only the last level counts.
    for level in [90, 20, 70, 50] {
        player.set_level(&a, level);
    }
    // Too late for a song that isn't playing.
    player.set_level(&b, 10);
    let left = LONG / 2;
    player.seek(((LONG - left) * 1000) as u64);

    // What was heard before the seek comes first.
    let heard = recorder.finish();
    let after_seek = &heard[heard.len() - (left + NEXT) * SECOND..];
    let (first, second) = after_seek.split_at(left * SECOND);
    assert_about(first, 50, "changed track");
    // The change may not have moved into the first track's audio by its end. The second track then
    // starts quieter, never louder.
    let loudest = second.iter().copied().fold(0.0, f32::max);
    assert!(loudest <= gain(80) + 0.001, "next track: {loudest}");
    assert_level(&second[(NEXT - 1) * SECOND..], 80, "next track");
}

#[test]
fn a_level_changed_in_the_last_moments_is_never_too_loud() {
    let dir = tempfile::tempdir().unwrap();
    let a = square_wave(dir.path(), "a.wav", LONG);
    let b = square_wave(dir.path(), "b.wav", NEXT);
    thread::scope(|scope| {
        for (from, to, next) in [(80, 30, 100), (30, 90, 40), (100, 0, 60)] {
            let (a, b, pipe) = (&a, &b, dir.path().join(format!("{from}-{to}-{next}")));
            scope.spawn(move || {
                let recorder = recorder(pipe);
                recorder.player.load(a, false, 1, from);
                recorder.player.set_next(Some((b, next)));
                recorder.player.seek((LONG as u64 - 2) * 1000);
                recorder.player.set_level(a, to);

                let heard = recorder.finish();
                let (first, second) = heard[heard.len() - (1 + NEXT) * SECOND..].split_at(SECOND);
                let loudest = |samples: &[f32]| samples.iter().copied().fold(0.0, f32::max);
                assert!(loudest(first) <= gain(from.max(to)) + 0.001);
                assert!(loudest(second) <= gain(next) + 0.001);
                assert_level(&second[(NEXT - 1) * SECOND..], next, "next track");
            });
        }
    });
}

#[test]
fn renamed_files_play_on_without_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let a = square_wave(dir.path(), "a.wav", LONG);
    let b = square_wave(dir.path(), "b.wav", NEXT);
    let recorder = recorder(dir.path().join("out"));
    let player = &recorder.player;
    player.load(&a, false, 1, 60);
    player.set_next(Some((&b, 80)));
    // Renamed while it plays.
    loop {
        match recorder.events.recv_timeout(TIMEOUT).unwrap() {
            PlayerEvent::Loaded { .. } => break,
            event => assert!(!matches!(event, PlayerEvent::Error { .. }), "{event:?}"),
        }
    }
    let (new_a, new_b) = (dir.path().join("new a.wav"), dir.path().join("new b.wav"));
    std::fs::rename(&a, &new_a).unwrap();
    player.renamed(&a, &new_a);
    std::fs::rename(&b, &new_b).unwrap();
    player.renamed(&b, &new_b);
    player.set_next(Some((&new_b, 80)));
    // The song only answers to its new name.
    player.set_level(&a, 10);
    player.set_level(&new_a, 50);

    let heard = recorder.finish();
    assert_eq!(
        heard.len(),
        (LONG + NEXT) * SECOND,
        "no gap and nothing lost"
    );
    let (first, second) = heard.split_at(LONG * SECOND);
    assert_about(&first[(LONG - 1) * SECOND..], 50, "renamed track");
    assert_level(&second[(NEXT - 1) * SECOND..], 80, "renamed next track");
}
