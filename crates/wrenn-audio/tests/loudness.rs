//! Measures the loudness of generated and corrupt files with a real libmpv.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use wrenn_audio::{LOUDNESS_PARTS, measure_loudness};

/// A stereo WAV file of a 200 Hz tone, 2 seconds quiet and then 2 seconds loud.
fn quiet_then_loud(dir: &Path) -> PathBuf {
    const RATE: u32 = 44_100;
    let samples: Vec<u8> = (0..RATE * 4)
        .flat_map(|i| {
            let amplitude = if i < RATE * 2 { 2000.0 } else { 20_000.0 };
            let phase = f64::from(i) / f64::from(RATE) * 200.0 * std::f64::consts::TAU;
            let sample = ((phase.sin() * amplitude) as i16).to_le_bytes();
            [sample, sample].concat()
        })
        .collect();
    let size = samples.len() as u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 4).to_le_bytes());
    wav.extend(4_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(samples);
    let path = dir.join("quiet then loud.wav");
    fs::write(&path, wav).unwrap();
    path
}

#[test]
fn a_quiet_start_measures_quieter() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");
    let song = quiet_then_loud(dir.path());
    let parts = measure_loudness(&song, &scratch, &AtomicBool::new(false)).unwrap();
    assert_eq!(parts.len(), LOUDNESS_PARTS);
    for (i, &part) in parts.iter().enumerate() {
        match i {
            2..95 => assert!((15..40).contains(&part), "part {i} is {part}"),
            105..198 => assert!(part > 240, "part {i} is {part}"),
            _ => {}
        }
    }
    assert!(!scratch.exists());
}

#[test]
fn what_cannot_be_decoded_or_is_cancelled_has_no_loudness() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");
    let broken = dir.path().join("broken.flac");
    fs::write(&broken, b"not audio").unwrap();
    let go = AtomicBool::new(false);
    assert_eq!(measure_loudness(&broken, &scratch, &go), None);
    let missing = dir.path().join("missing.flac");
    assert_eq!(measure_loudness(&missing, &scratch, &go), None);
    let song = quiet_then_loud(dir.path());
    let cancelled = AtomicBool::new(true);
    assert_eq!(measure_loudness(&song, &scratch, &cancelled), None);
    assert!(!scratch.exists());
}
