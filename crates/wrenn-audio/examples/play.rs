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
    player.load(&files[0], false);
    if let Some(next) = files.get(1) {
        player.set_next(Some(next));
    }

    while let Ok(event) = rx.recv() {
        println!("{event:?}");
        match event {
            PlayerEvent::TrackAdvanced { .. } => {
                current_idx += 1;
                let next = files.get(current_idx + 1).map(PathBuf::as_path);
                player.set_next(next);
            }
            PlayerEvent::Ended => break,
            PlayerEvent::Error { path, .. } => {
                // If the preloaded next track failed to open, mpv enters idle; skip past it.
                if files.get(current_idx + 1) == Some(&path) {
                    current_idx += 2;
                    if let Some(next_start) = files.get(current_idx) {
                        player.load(next_start, false);
                        player.set_next(files.get(current_idx + 1).map(PathBuf::as_path));
                    } else {
                        return ExitCode::FAILURE;
                    }
                } else if current_idx + 1 >= files.len() {
                    return ExitCode::FAILURE;
                }
            }
            _ => {}
        }
    }

    ExitCode::SUCCESS
}
