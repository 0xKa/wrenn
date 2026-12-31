//! Minimal CLI player example that plays files back-to-back gaplessly and prints events.
//!
//! Usage:
//!   cargo run -p wrenn-audio --example play -- track1.flac track2.mp3

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;

use wrenn_audio::{MpvConfig, MpvPlayer, Player, PlayerEvent};

fn main() -> ExitCode {
    let files: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("usage: cargo run -p wrenn-audio --example play -- <file1> [file2 ...]");
        return ExitCode::from(2);
    }

    let (tx, rx) = mpsc::channel();
    let player = match MpvPlayer::new(
        MpvConfig::default(),
        Box::new(move |event| {
            let _ = tx.send(event);
        }),
    ) {
        Ok(player) => player,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut current_idx: usize = 0;
    let mut generation: u64 = 1;
    player.load(&files[0], false, generation, 100);
    if let Some(next) = files.get(1) {
        player.set_next(Some((next, 100)));
    }

    while let Ok(event) = rx.recv() {
        if event.generation().is_some_and(|g| g != generation) {
            continue;
        }
        println!("{event:?}");
        match event {
            PlayerEvent::TrackAdvanced { .. } => {
                current_idx += 1;
                let next = files.get(current_idx + 1).map(PathBuf::as_path);
                player.set_next(next.map(|f| (f, 100)));
            }
            PlayerEvent::Ended { .. } => break,
            PlayerEvent::Error { next_track, .. } => {
                current_idx += if next_track { 2 } else { 1 };
                if let Some(next_start) = files.get(current_idx) {
                    generation += 1;
                    player.load(next_start, false, generation, 100);
                    player.set_next(files.get(current_idx + 1).map(|f| (f.as_path(), 100)));
                } else {
                    return ExitCode::FAILURE;
                }
            }
            _ => {}
        }
    }

    ExitCode::SUCCESS
}
